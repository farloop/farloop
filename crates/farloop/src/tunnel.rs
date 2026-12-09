//! The computer as its own relay, reached through a tunnel.
//!
//! In this mode nothing is hosted anywhere. The daemon runs the relay itself on a loopback
//! port and keeps a tunnel program running that gives that port a public `https` address.
//! The pairing code carries that address, and the phone connects to it like to any relay.
//!
//! Three things keep this as tight as a relay somewhere else:
//!
//! - The relay here serves only the mailboxes of this computer's own pairing. A stranger
//!   who finds the address can leave nothing and wait for nothing.
//! - An address is used only after it is proven to lead back to this very relay: a random
//!   value posted on the loopback side has to come out of the public side.
//! - The tunnel's operator stands where a relay's operator would stand. It carries sealed
//!   envelopes and sees mailbox IDs, sizes and timing. It never sees a URL or a code.

use std::collections::HashSet;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use farloop_core::{hex, mailbox_id_for};
use farloop_relay::{Allowed, serve_private};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command};
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, client_async_tls, connect_async};

use crate::dns::{AtTheSource, at_the_source};

/// What opens the tunnel when nothing else is chosen: a Cloudflare quick tunnel. It needs
/// no account. Its address is new each time the program starts.
pub const DEFAULT_COMMAND: &str = "cloudflared tunnel --no-autoupdate --url http://127.0.0.1:{port}";

/// How the tunnel is set up. Kept in the daemon's settings file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelConfig {
    /// New pairings go through a tunnel to this computer instead of a relay elsewhere.
    #[serde(default)]
    pub on: bool,
    /// The program that opens the tunnel, with its arguments. `{port}` stands for the
    /// relay's local port. `none` when something else keeps the tunnel open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The tunnel's public address when it is always the same. Without it, the address is
    /// read from what the program prints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// The relay's local port when it has to be a known one. Any free port otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

impl TunnelConfig {
    fn command(&self) -> &str {
        self.command.as_deref().unwrap_or(DEFAULT_COMMAND)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunnelState {
    Starting,
    /// The phone reaches this computer at `address`, a `wss://` URL.
    Up {
        address: String,
    },
    /// It is not up, and why. The daemon keeps trying.
    Failed {
        reason: String,
    },
}

/// Where the daemon writes a line about the tunnel.
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

const PROOF_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
/// How often the zone's owners are asked whether a new name exists yet.
const BETWEEN_LOOKUPS: Duration = Duration::from_millis(700);
const BETWEEN_PROOFS: Duration = Duration::from_millis(2500);
const BETWEEN_LATE_PROOFS: Duration = Duration::from_secs(15);
const QUICK_PROOFS: u32 = 24;
/// Lookups that could not be made before the system's resolver is used after all. By then
/// a new name has had time to appear, so asking for it does little harm.
const LOOKUPS_BEFORE_THE_SYSTEM: u32 = 25;
const FIRST_RESTART: Duration = Duration::from_secs(2);
const LONGEST_RESTART: Duration = Duration::from_secs(60);
/// Addresses taken from one run of the program's output. The first is nearly always it.
const MAX_CANDIDATES: usize = 6;

// MARK: Addresses

fn is_host(host: &str) -> bool {
    let label = |label: &str| {
        !label.is_empty()
            && label.len() <= 63
            && label.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    host.len() <= 253
        && host.split('.').count() >= 2
        && host.split('.').all(label)
        && host.rsplit('.').next().is_some_and(|top| !top.bytes().all(|b| b.is_ascii_digit()))
}

/// `host` or `host:port`, with the host a domain name, or a loopback address when allowed.
fn is_authority(authority: &str, loopback: bool) -> bool {
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, Some(port)),
        _ => (authority, None),
    };
    let port_ok = port.is_none_or(|port| !port.is_empty() && port.len() <= 5 && port.parse::<u16>().is_ok_and(|n| n != 0));
    if loopback {
        return port.is_some() && port_ok && matches!(host, "127.0.0.1" | "localhost" | "[::1]");
    }
    port_ok && is_host(host)
}

/// Turns an address a person or a tunnel program gave into the one a phone connects to.
///
/// `https://name` becomes `wss://name/v1`, and a `wss://` address is taken as it is. Plain
/// `http://` and `ws://` are accepted for this machine's loopback only, which is what the
/// phone accepts too: that is for trying things on one machine, never for a real phone.
pub fn relay_address(text: &str) -> Option<String> {
    let plain = |path: &str| path.len() <= 64 && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-._".contains(&b));
    let schemes = [("https://", "wss", false), ("wss://", "wss", false), ("http://", "ws", true), ("ws://", "ws", true)];
    let (scheme, rest, loopback) = schemes.into_iter().find_map(|(prefix, scheme, loopback)| Some((scheme, text.strip_prefix(prefix)?, loopback)))?;
    let (authority, path) = match rest.find('/') {
        Some(slash) => (&rest[..slash], &rest[slash..]),
        None => (rest, ""),
    };
    if !is_authority(authority, loopback) || !plain(path) {
        return None;
    }
    let path = if path.is_empty() || path == "/" { "/v1" } else { path };
    Some(format!("{scheme}://{authority}{path}"))
}

/// The public address in a line a tunnel program printed, if the line holds one: a bare
/// `https://name`, with no path. Links to documentation have paths and are passed over.
/// Whatever is found here is only a candidate: it is used once it is proven.
pub fn address_in(line: &str) -> Option<String> {
    line.split(|c: char| c.is_whitespace() || "|\"'<>()".contains(c))
        .map(|token| token.trim_end_matches(['.', ',', ';']))
        .filter_map(|token| token.strip_prefix("https://"))
        .map(|rest| rest.strip_suffix('/').unwrap_or(rest))
        .filter(|rest| !rest.contains('/'))
        .find_map(|rest| relay_address(&format!("https://{rest}")))
}

/// The host a phone connects to, for showing to a person.
pub fn host_of(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest)
}

// MARK: The mailboxes this relay serves

#[derive(Clone, Default)]
struct Served {
    allowed: Allowed,
    lists: Arc<Mutex<(HashSet<String>, HashSet<String>)>>,
}

impl Served {
    fn publish(&self, lists: &(HashSet<String>, HashSet<String>)) {
        self.allowed.set(lists.0.iter().chain(lists.1.iter()).cloned());
    }

    /// The mailboxes of the pairing and of a pairing code on screen.
    fn set(&self, mailboxes: Vec<String>) {
        let mut lists = self.lists.lock().unwrap();
        lists.0 = mailboxes.into_iter().collect();
        self.publish(&lists);
    }

    /// A throwaway mailbox used to prove an address, for as long as the proof takes.
    fn probe(&self, mailbox: &str, open: bool) {
        let mut lists = self.lists.lock().unwrap();
        if open {
            lists.1.insert(mailbox.to_owned());
        } else {
            lists.1.remove(mailbox);
        }
        self.publish(&lists);
    }
}

fn random_hex<const N: usize>() -> String {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the system provides random bytes");
    hex(&bytes)
}

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// How to get to a public address.
enum Way {
    /// At these addresses, found without the system's resolver. The name still goes into
    /// the TLS handshake, and the certificate is checked against it.
    At(Vec<IpAddr>),
    /// However the system resolves it.
    BySystem,
}

async fn connect(address: &str, way: &Way) -> Option<Socket> {
    let Way::At(addresses) = way else {
        return timeout(PROOF_TIMEOUT, connect_async(address)).await.ok()?.ok().map(|(socket, _)| socket);
    };
    let request = address.into_client_request().ok()?;
    let port = request.uri().port_u16().unwrap_or(443);
    for ip in addresses {
        let Ok(Ok(stream)) = timeout(CONNECT_TIMEOUT, TcpStream::connect((*ip, port))).await else { continue };
        if let Ok(Ok((socket, _))) = timeout(CONNECT_TIMEOUT, client_async_tls(request.clone(), stream)).await {
            return Some(socket);
        }
    }
    None
}

/// True when `public` leads to the relay at `local`. A random value goes in on the
/// loopback side and has to come out of the public side; nothing else could know it.
async fn reaches_us(local: &str, public: &str, way: &Way, served: &Served) -> bool {
    let token = random_hex::<32>();
    let Some(mailbox) = mailbox_id_for(&token) else { return false };
    let value = random_hex::<16>();
    served.probe(&mailbox, true);
    let proven = timeout(PROOF_TIMEOUT, async {
        let mut far = connect(public, way).await?;
        far.send(Message::Text(json!({"op": "subscribe", "token": token}).to_string().into())).await.ok()?;
        let (mut near, _) = connect_async(local).await.ok()?;
        near.send(Message::Text(json!({"op": "post", "mailbox": mailbox, "data": value}).to_string().into())).await.ok()?;
        while let Some(Ok(frame)) = far.next().await {
            let Message::Text(text) = frame else { continue };
            let Ok(event) = serde_json::from_str::<Value>(&text) else { continue };
            if event["event"] == "message" && event["data"] == value.as_str() {
                return Some(());
            }
        }
        None
    })
    .await;
    served.probe(&mailbox, false);
    matches!(proven, Ok(Some(())))
}

/// Finds a way to a public address that does not make any resolver remember that a
/// brand-new name is missing: the zone's owners are asked until the name exists.
async fn way_to(address: &str) -> Way {
    let host = host_of(address);
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    if address.starts_with("ws://") || !is_host(name) {
        return Way::BySystem;
    }
    for _ in 0..LOOKUPS_BEFORE_THE_SYSTEM {
        match at_the_source(name).await {
            AtTheSource::Found(addresses) => return Way::At(addresses),
            // It exists, so asking the system for it is safe.
            AtTheSource::Exists => return Way::BySystem,
            AtTheSource::NotYet | AtTheSource::Unknown => sleep(BETWEEN_LOOKUPS).await,
        }
    }
    Way::BySystem
}

/// Keeps trying until the address is proven, quickly at first and then now and then.
async fn prove(local: String, address: String, served: Served) -> String {
    let mut tries = 0u32;
    loop {
        let way = way_to(&address).await;
        if reaches_us(&local, &address, &way, &served).await {
            return address;
        }
        tries += 1;
        sleep(if tries < QUICK_PROOFS { BETWEEN_PROOFS } else { BETWEEN_LATE_PROOFS }).await;
    }
}

// MARK: The tunnel program

/// Finds a program the way a shell would, and also where package managers put things: a
/// daemon started from the menu bar does not get the shell's search path.
#[cfg(unix)]
pub fn find_program(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let runnable = |path: &Path| path.metadata().is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0);
    if name.contains('/') {
        return Some(PathBuf::from(name)).filter(|path| runnable(path));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut places: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
    places.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin", "/home/linuxbrew/.linuxbrew/bin"].map(PathBuf::from));
    places.extend(home.iter().flat_map(|home| [home.join(".local/bin"), home.join("bin")]));
    places.into_iter().map(|place| place.join(name)).find(|path| runnable(path))
}

#[cfg(windows)]
pub use crate::platform::find_program;

/// The tunnel program while it runs. It gets a process group of its own, and the whole
/// group is stopped with it, helpers included.
#[cfg(unix)]
struct Running {
    child: Child,
    group: Option<i32>,
}

#[cfg(unix)]
impl Drop for Running {
    fn drop(&mut self) {
        if let Some(group) = self.group {
            unsafe { libc::killpg(group, libc::SIGKILL) };
        }
    }
}

#[cfg(unix)]
fn spawn(arguments: &[String], guard: Option<&Path>) -> io::Result<Running> {
    let program = find_program(&arguments[0]).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let mut command = match guard {
        // The guard is this same program. It stops the tunnel if the daemon dies without
        // a chance to do it itself.
        Some(guard) => {
            let mut command = Command::new(guard);
            command.arg("tunnel-guard").arg("--").arg(&program);
            command
        }
        None => Command::new(&program),
    };
    command.args(&arguments[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).kill_on_drop(true);
    let child = command.spawn()?;
    let group = child.id().map(|pid| pid as i32);
    Ok(Running { child, group })
}

/// The tunnel program while it runs, on Windows. It is put in a job that Windows ends
/// when the job's last handle closes. The daemon holds the only one, so the program and
/// whatever it started stop when this is dropped, and also when the daemon ends in any
/// way at all, killed outright included. No guard process is needed for that here.
#[cfg(windows)]
struct Running {
    // Dropped first: the program itself is stopped, then the job takes the rest.
    child: Child,
    _job: crate::platform::Job,
}

#[cfg(windows)]
fn spawn(arguments: &[String], _guard: Option<&Path>) -> io::Result<Running> {
    let program = find_program(&arguments[0]).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let job = crate::platform::Job::ending_with_this_process()?;
    let mut command = Command::new(&program);
    command.args(&arguments[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    // The daemon has no window, and the tunnel program must not open one.
    command.creation_flags(crate::platform::NO_WINDOW);
    let child = command.spawn()?;
    // A program that cannot be tied to the daemon is not left running: `child` is stopped
    // as it is dropped here.
    let process = child.raw_handle().ok_or_else(|| io::Error::other("the tunnel program ended at once"))?;
    // SAFETY: the handle is the child's own, open for as long as `child` lives.
    job.add(&unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(process) })?;
    Ok(Running { child, _job: job })
}

fn forward(output: Option<impl AsyncRead + Unpin + Send + 'static>, lines: mpsc::UnboundedSender<String>) {
    let Some(output) = output else { return };
    tokio::spawn(async move {
        let mut reader = BufReader::new(output).lines();
        while let Ok(Some(line)) = reader.next_line().await {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
}

/// The end of a line of the program's output, for saying why it stopped.
fn last_words(line: &str) -> String {
    let clean: String = line.chars().filter(|c| !c.is_control()).collect();
    let clean = clean.trim();
    match clean.char_indices().rev().nth(159) {
        Some((start, _)) => format!("…{}", &clean[start..]),
        None => clean.to_owned(),
    }
}

struct Setup {
    /// The program and its arguments. Empty when something else keeps the tunnel open.
    arguments: Vec<String>,
    fixed: Option<String>,
    local: String,
    guard: Option<PathBuf>,
    served: Served,
    log: Log,
}

/// One run of the tunnel program, from start to its end. Returns why it ended.
async fn run_once(setup: &Setup, state: &watch::Sender<TunnelState>) -> String {
    let mut running = match setup.arguments.first() {
        None => None,
        Some(program) => match spawn(&setup.arguments, setup.guard.as_deref()) {
            Ok(running) => Some(running),
            Err(error) if error.kind() == io::ErrorKind::NotFound && program == "cloudflared" => {
                let how = if cfg!(target_os = "macos") {
                    "with `brew install cloudflared`"
                } else {
                    "from Cloudflare's downloads page or your package manager"
                };
                return format!("cloudflared is not installed. Install it {how} and pair again");
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return format!("the tunnel program {program} was not found"),
            Err(error) => return format!("the tunnel program {program} did not start: {error}"),
        },
    };
    let (sender, mut lines) = mpsc::unbounded_channel();
    if let Some(running) = &mut running {
        forward(running.child.stdout.take(), sender.clone());
        forward(running.child.stderr.take(), sender.clone());
    }
    drop(sender);

    let mut provers = JoinSet::new();
    let mut candidates: Vec<String> = Vec::new();
    if let Some(fixed) = &setup.fixed {
        provers.spawn(prove(setup.local.clone(), fixed.clone(), setup.served.clone()));
    }
    let mut last_line = String::new();
    let mut output_open = running.is_some();
    loop {
        tokio::select! {
            line = lines.recv(), if output_open => match line {
                Some(line) => {
                    if setup.fixed.is_none()
                        && candidates.len() < MAX_CANDIDATES
                        && let Some(address) = address_in(&line)
                        && !candidates.contains(&address)
                    {
                        candidates.push(address.clone());
                        provers.spawn(prove(setup.local.clone(), address, setup.served.clone()));
                    }
                    if !line.trim().is_empty() {
                        last_line = last_words(&line);
                    }
                }
                None => output_open = false,
            },
            Some(proven) = provers.join_next() => {
                if let Ok(address) = proven {
                    (setup.log)(&format!("the tunnel is up at {}", host_of(&address)));
                    state.send_replace(TunnelState::Up { address });
                }
            }
            _ = async { running.as_mut().expect("checked by the guard").child.wait().await }, if running.is_some() => {
                return if last_line.is_empty() { "the tunnel program stopped".to_owned() } else { format!("the tunnel program stopped: {last_line}") };
            }
            // Nothing runs and nothing is left to prove: the tunnel is somebody else's
            // to keep open, and it stays as it is.
            else => std::future::pending::<()>().await,
        }
    }
}

async fn supervise(setup: Setup, state: watch::Sender<TunnelState>, again: Arc<Notify>) {
    let mut wait = FIRST_RESTART;
    loop {
        let started = tokio::time::Instant::now();
        let reason = run_once(&setup, &state).await;
        (setup.log)(&format!("the tunnel is down: {reason}"));
        state.send_replace(TunnelState::Failed { reason });
        // A run that lasted is not a failing start: begin the waits over.
        if started.elapsed() > LONGEST_RESTART {
            wait = FIRST_RESTART;
        }
        tokio::select! {
            _ = sleep(wait) => {}
            _ = again.notified() => {}
        }
        wait = (wait * 2).min(LONGEST_RESTART);
        state.send_replace(TunnelState::Starting);
    }
}

// MARK: The tunnel

/// The relay on this computer and the tunnel in front of it. Both stop when this is dropped.
pub struct Tunnel {
    local: String,
    state: watch::Receiver<TunnelState>,
    served: Served,
    again: Arc<Notify>,
    tasks: Vec<JoinHandle<()>>,
}

impl Tunnel {
    /// Starts the relay and the tunnel. `guard` is the `farloop` program itself, used to
    /// stop the tunnel program if the daemon dies; tests pass none.
    pub fn start(config: &TunnelConfig, guard: Option<PathBuf>, log: Log) -> Self {
        // The TLS library needs its crypto backend chosen once per process.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let served = Served::default();
        let again = Arc::new(Notify::new());
        let failed = |local: String, reason: String| {
            let (_, state) = watch::channel(TunnelState::Failed { reason });
            Self { local, state, served: served.clone(), again: again.clone(), tasks: Vec::new() }
        };

        let port = config.port.unwrap_or(0);
        let bound = std::net::TcpListener::bind(("127.0.0.1", port)).and_then(|listener| {
            listener.set_nonblocking(true)?;
            let port = listener.local_addr()?.port();
            Ok((TcpListener::from_std(listener)?, port))
        });
        let (listener, port) = match bound {
            Ok(bound) => bound,
            Err(error) => return failed(format!("ws://127.0.0.1:{port}/v1"), format!("the relay could not listen on local port {port}: {error}")),
        };
        let local = format!("ws://127.0.0.1:{port}/v1");
        let relay = tokio::spawn({
            let allowed = served.allowed.clone();
            async move {
                let _ = serve_private(listener, allowed).await;
            }
        });

        let in_place = |text: &str| text.replace("{port}", &port.to_string());
        let command = in_place(config.command());
        let arguments: Vec<String> = if command.trim() == "none" { Vec::new() } else { command.split_whitespace().map(str::to_owned).collect() };
        let fixed = match config.address.as_deref().map(in_place) {
            None => None,
            Some(address) => match relay_address(&address) {
                Some(address) => Some(address),
                None => return failed(local, format!("the tunnel address {address} is not an https:// or wss:// address")),
            },
        };
        if arguments.is_empty() && fixed.is_none() {
            return failed(local, "with no tunnel program, the tunnel's address has to be set".to_owned());
        }

        let (sender, state) = watch::channel(TunnelState::Starting);
        let setup = Setup { arguments, fixed, local: local.clone(), guard, served: served.clone(), log };
        let supervisor = tokio::spawn(supervise(setup, sender, again.clone()));
        Self { local, state, served, again, tasks: vec![relay, supervisor] }
    }

    /// Where the daemon itself reaches the relay: straight, without the tunnel.
    pub fn local(&self) -> &str {
        &self.local
    }

    pub fn state(&self) -> TunnelState {
        self.state.borrow().clone()
    }

    pub fn watch(&self) -> watch::Receiver<TunnelState> {
        self.state.clone()
    }

    /// Starts the tunnel program again now, if it is waiting to after a failure.
    pub fn try_again(&self) {
        self.again.notify_one();
    }

    /// The mailboxes the relay serves: those of the pairing, and of a pairing code on screen.
    pub fn serve(&self, mailboxes: Vec<String>) {
        self.served.set(mailboxes);
    }

    /// Checks once, now, that the address still leads here. For use before a pairing
    /// code is shown: a code that points nowhere helps nobody.
    pub fn answers(&self) -> impl Future<Output = bool> + Send + 'static {
        let (local, state, served) = (self.local.clone(), self.state(), self.served.clone());
        async move {
            match state {
                TunnelState::Up { address } => reaches_us(&local, &address, &way_to(&address).await, &served).await,
                _ => false,
            }
        }
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// `farloop tunnel-guard -- program arguments…`: runs the tunnel program and stops it when
/// the daemon that started the guard is gone. Without it, a daemon that is killed outright
/// would leave the tunnel program running with nothing behind it.
#[cfg(unix)]
pub fn guard(command: &[String]) -> u8 {
    let Some((program, arguments)) = command.split_first() else { return 2 };
    let parent = unsafe { libc::getppid() };
    let Ok(mut child) = std::process::Command::new(program).args(arguments).spawn() else { return 127 };
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return status.code().unwrap_or(1).clamp(0, 255) as u8;
        }
        if unsafe { libc::getppid() } != parent {
            let _ = child.kill();
            let _ = child.wait();
            return 1;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// On Windows the daemon ties the tunnel program to itself with a job (see `Running`), so
/// there is nothing for a guard to do.
#[cfg(windows)]
pub fn guard(_command: &[String]) -> u8 {
    eprintln!("farloop: tunnel-guard is not used on Windows");
    2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_read_strictly() {
        assert_eq!(relay_address("https://quiet-river.trycloudflare.com").as_deref(), Some("wss://quiet-river.trycloudflare.com/v1"));
        assert_eq!(relay_address("https://quiet-river.trycloudflare.com/").as_deref(), Some("wss://quiet-river.trycloudflare.com/v1"));
        assert_eq!(relay_address("https://mac.tail1234.ts.net:8443").as_deref(), Some("wss://mac.tail1234.ts.net:8443/v1"));
        assert_eq!(relay_address("wss://relay.example.com/farloop/v1").as_deref(), Some("wss://relay.example.com/farloop/v1"));
        // Plain connections are for this machine only, as on the phone.
        assert_eq!(relay_address("http://127.0.0.1:8787").as_deref(), Some("ws://127.0.0.1:8787/v1"));
        assert_eq!(relay_address("ws://localhost:8787/v1").as_deref(), Some("ws://localhost:8787/v1"));
        assert_eq!(relay_address("ws://[::1]:8787/v1").as_deref(), Some("ws://[::1]:8787/v1"));

        for bad in [
            "http://relay.example.com",
            "ws://192.168.1.20:8787/v1",
            "ws://127.0.0.1/v1",
            "https://user@relay.example.com",
            "https://relay.example.com/v1?x=1",
            "https://relay.example.com/a b",
            "https://RELAY.example.com",
            "https://localhost",
            "https://10.0.0.1",
            "https://relay..example.com",
            "https://-relay.example.com",
            "https://relay.example.com:0",
            "https://relay.example.com:99999",
            "ftp://relay.example.com",
            "relay.example.com",
            "",
        ] {
            assert_eq!(relay_address(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_address_is_found_in_what_cloudflared_prints() {
        let printed = [
            "2026-11-28T21:04:11Z INF Thank you for trying Cloudflare Tunnel. Doing so, without a Cloudflare account, is a quick way to experiment and try it out. However, be aware that these account-less Tunnels have no uptime guarantee, are subject to the Cloudflare Online Services Terms of Use (https://www.cloudflare.com/website-terms/), and Cloudflare reserves the right to investigate your use of Tunnels for violations of such terms. If you intend to use Tunnels in production you should use a pre-created named tunnel by following: https://developers.cloudflare.com/cloudflare-one/connections/connect-apps",
            "2026-11-28T21:04:11Z INF Requesting new quick Tunnel on trycloudflare.com...",
            "2026-11-28T21:04:14Z INF +--------------------------------------------------------------------------------------------+",
            "2026-11-28T21:04:14Z INF |  Your quick Tunnel has been created! Visit it at (it may take some time to be reachable):  |",
            "2026-11-28T21:04:14Z INF |  https://seasonal-deck-organisms-sf.trycloudflare.com                                      |",
            "2026-11-28T21:04:14Z INF Settings: map[ha-connections:1 no-autoupdate:true protocol:quic url:http://127.0.0.1:53111]",
            "2026-11-28T21:04:14Z INF Starting metrics server on 127.0.0.1:20241/metrics",
        ];
        let found: Vec<String> = printed.iter().filter_map(|line| address_in(line)).collect();
        assert_eq!(found, ["wss://seasonal-deck-organisms-sf.trycloudflare.com/v1"]);
    }

    #[test]
    fn other_programs_addresses_are_found_and_local_ones_never_are() {
        assert_eq!(address_in("Available on the internet:\n\nhttps://mac.tail1234.ts.net/").as_deref(), Some("wss://mac.tail1234.ts.net/v1"));
        assert_eq!(address_in("t=2026 lvl=info msg=\"started tunnel\" url=https://x.ngrok-free.app"), None, "not a bare address: set it explicitly");
        assert_eq!(
            address_in("Forwarding https://calm-fox.ngrok-free.app -> http://localhost:8080").as_deref(),
            Some("wss://calm-fox.ngrok-free.app/v1")
        );
        // The program echoing the local side must never become the address a phone is given.
        assert_eq!(address_in("proxying to http://127.0.0.1:53111"), None);
        assert_eq!(address_in("see https://example.com/docs/tunnels for help"), None);
        assert_eq!(address_in(""), None);
    }

    #[test]
    fn the_host_is_shown_without_the_rest() {
        assert_eq!(host_of("wss://quiet-river.trycloudflare.com/v1"), "quiet-river.trycloudflare.com");
        assert_eq!(host_of("ws://127.0.0.1:8787/v1"), "127.0.0.1:8787");
    }

    #[test]
    fn a_long_last_line_is_cut_from_the_front() {
        assert_eq!(last_words("  failed to connect\u{7}  "), "failed to connect");
        let long = last_words(&"x".repeat(500));
        assert_eq!(long.chars().count(), 161);
        assert!(long.starts_with('…'));
    }
}
