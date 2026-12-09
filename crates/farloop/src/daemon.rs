//! The daemon: sees logins start, decides who signs in, and replays the callback.
//!
//! The rules themselves are in `farloop-core`. This file feeds them what the machine
//! says and carries out what they allow.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use farloop_core::{
    AttemptId, Attempts, ComputerSession, DeviceCode, Identity, Introduction, ListenerIdentity, LoginRequest, LoopbackHost, Mailbox, Outcome,
    Pairing, PairingOffer, Policy, Refusal, Route, SessionId, SetupKey, ToComputer, ToPhone, peek, route,
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::sync::{Notify, mpsc, watch};
use zeroize::Zeroize;

use crate::ipc::{Event, PolicyName, Recent, Remote, Request, ResultName, TunnelStatus, Waiting};
use crate::journal::{Journal, utc_now};
use crate::local::{self, OwnedReadHalf, OwnedWriteHalf};
use crate::machine::Machine;
use crate::paths::Paths;
use crate::relay_link::{Incoming, RelayLink};
use crate::replay::replay;
use crate::tunnel::{Log, Tunnel, TunnelConfig, TunnelState, relay_address};

/// How long a login stays open for the phone.
pub const ATTEMPT_LIFETIME: Duration = Duration::from_secs(600);
/// How long a pairing code works. It is on screen for as long.
pub const PAIRING_LIFETIME: Duration = Duration::from_secs(120);
/// How long pairing waits for the tunnel to come up before giving up.
const TUNNEL_WAIT: Duration = Duration::from_secs(90);
/// Farloop's own relay: what pairing goes through unless the person chose a relay of
/// their own or a tunnel. Like every relay it holds sealed envelopes for a few minutes
/// and can read none of them.
pub const FARLOOP_RELAY: &str = "wss://relay.farloop.dev/v1";
/// A build can name another default with `FARLOOP_DEFAULT_RELAY`, for a fork or a test.
const BUILT_IN_RELAY: Option<&str> = option_env!("FARLOOP_DEFAULT_RELAY");

/// The relay used when the person has set none: the one named when Farloop was built, if
/// that reads as an address, else Farloop's own.
fn default_relay(built_in: Option<&str>) -> String {
    built_in.and_then(relay_address).unwrap_or_else(|| FARLOOP_RELAY.to_owned())
}

/// The relay a new pairing goes through: the one that was set, else the default.
fn relay_in_use(set: Option<&str>, built_in: Option<&str>) -> String {
    set.map(str::to_owned).unwrap_or_else(|| default_relay(built_in))
}

/// How long pairing waits for the relay to answer before it says so and shows no code.
const RELAY_PATIENCE: Duration = Duration::from_secs(8);
const RECENT_KEPT: usize = 20;
/// How long the phone has to answer when asked to add a remote machine.
pub const INTRODUCTION_LIFETIME: Duration = Duration::from_secs(300);
const REMOTE_NEEDS_RELAY: &str = "remote machines need a relay, and this computer reaches the phone through its own tunnel, which stops when this computer does. Switch to Farloop's relay or one of your own, pair the phone again, then add the machines";

/// The settings file. A setting it does not mention keeps its default.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    policy: PolicyName,
    /// The app that opens ordinary links while Farloop is the default browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    browser: Option<String>,
    /// The relay new pairings go through. An existing pairing keeps its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relay: Option<String>,
    /// This computer as its own relay, behind a tunnel. When on, `relay` is not used.
    #[serde(default)]
    tunnel: TunnelConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self { policy: PolicyName::Auto, browser: None, relay: None, tunnel: TunnelConfig::default() }
    }
}

/// What the daemon keeps about an attempt beside the rules' own record.
struct Details {
    sign_in_host: String,
    cli: String,
    port: u16,
    address: IpAddr,
    listener: ListenerIdentity,
    opened: Instant,
    authorize_url: String,
    outcome: watch::Sender<Option<Event>>,
    /// The sealed session with the phone for this attempt.
    session: ComputerSession,
}

/// A device-code login that went to the phone, and the way to hear how it ends.
type Following = (AttemptId, watch::Receiver<Option<Event>>);

/// How pairing ended, once it has: the phone's name, or why it did not happen.
type PairingEnd = watch::Receiver<Option<Result<String, String>>>;

/// A pairing code to show, and how the phone will connect once it has read it.
struct Offered {
    code: String,
    relay: String,
    hosted: bool,
    ended: PairingEnd,
}

/// A pairing code that is on screen.
struct Offer {
    offer: PairingOffer,
    relay: String,
    /// The relay is this computer, behind the tunnel.
    hosted: bool,
    /// Tells whoever shows the code how pairing ended: the phone's name, or why not.
    ended: watch::Sender<Option<Result<String, String>>>,
}

/// A device-code login shown on the phone. There is no callback and so nothing to replay:
/// the CLI finishes by itself, and the command that runs it says how.
struct CodeLogin {
    code: DeviceCode,
    cli: String,
    opened: Instant,
    outcome: watch::Sender<Option<Event>>,
    session: ComputerSession,
}

/// The phone is being asked to add a remote machine.
struct Introducing {
    introduction: Introduction,
    opened: Instant,
    session: ComputerSession,
    /// Tells whoever asked how it ended: the setup key, or why there is none.
    ended: watch::Sender<Option<Result<String, String>>>,
}

/// A question put to the phone about a remote machine, and how to hear its answer.
struct Asked {
    id: AttemptId,
    phone: String,
    name: String,
    ended: watch::Receiver<Option<Result<String, String>>>,
}

struct State {
    attempts: Attempts,
    details: HashMap<AttemptId, Details>,
    codes: HashMap<AttemptId, CodeLogin>,
    introductions: HashMap<AttemptId, Introducing>,
    /// The machines this computer introduced: names and public keys, never a setup key.
    remotes: Vec<Remote>,
    config: Config,
    recent: VecDeque<Recent>,
    identity: Identity,
    pairing: Option<Pairing>,
    offer: Option<Offer>,
    /// The relay address the link is connected to, and the link.
    link: Option<(String, RelayLink)>,
    /// The relay on this computer and the tunnel in front of it, while one is needed.
    tunnel: Option<Tunnel>,
    /// Where the last welcome was left. The phone still has to collect it after the
    /// pairing code is used up, so the relay here goes on serving it.
    welcomed: Option<String>,
}

struct Shared {
    machine: Arc<dyn Machine>,
    paths: Paths,
    journal: Arc<Journal>,
    /// The `farloop` program, which watches over the tunnel program. Unset in tests.
    guard: OnceLock<PathBuf>,
    started: Instant,
    /// How often an open attempt checks that its CLI is still listening.
    watch_interval: Duration,
    state: Mutex<State>,
    stop: Notify,
}

pub struct Daemon {
    shared: Arc<Shared>,
    socket: local::Listener,
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

/// Writes a file only this user can read. Keys and the pairing are stored this way.
fn write_private<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let mut json = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let written = crate::paths::create_private(path).and_then(|mut file| file.write_all(&json));
    json.zeroize();
    written
}

impl Daemon {
    /// Takes the socket. Fails with `AddrInUse` when another daemon already answers on it.
    pub async fn bind(paths: Paths, machine: Arc<dyn Machine>) -> io::Result<Self> {
        Self::bind_with(paths, machine, Duration::from_secs(2)).await
    }

    pub async fn bind_with(paths: Paths, machine: Arc<dyn Machine>, watch_interval: Duration) -> io::Result<Self> {
        let socket = local::Listener::bind(&paths).await?;

        let identity = match read_json::<Identity>(&paths.identity) {
            Some(identity) => identity,
            None => {
                let identity = Identity::generate();
                write_private(&paths.identity, &identity)?;
                identity
            }
        };
        let journal = Arc::new(Journal::open(&paths.log));
        journal.line(&format!("daemon started, version {}", env!("CARGO_PKG_VERSION")));
        let state = State {
            attempts: Attempts::new(ATTEMPT_LIFETIME.as_millis() as u64),
            details: HashMap::new(),
            codes: HashMap::new(),
            introductions: HashMap::new(),
            remotes: read_json(&paths.remotes).unwrap_or_default(),
            config: read_json(&paths.config).unwrap_or_default(),
            recent: VecDeque::new(),
            identity,
            pairing: read_json(&paths.pairing),
            offer: None,
            link: None,
            tunnel: None,
            welcomed: None,
        };
        let shared = Arc::new(Shared {
            machine,
            journal,
            guard: OnceLock::new(),
            started: Instant::now(),
            watch_interval,
            state: Mutex::new(state),
            stop: Notify::new(),
            paths,
        });
        Ok(Self { shared, socket })
    }

    /// Sets this machine up from a setup key, unless it is paired already. This is how a
    /// machine that was handed its key in `FARLOOP_SETUP_KEY` comes up configured. Returns
    /// the phone's name, or `None` when a pairing was already there.
    pub fn join_unless_paired(&self, key: &str) -> Result<Option<String>, String> {
        if self.shared.state.lock().unwrap().pairing.is_some() {
            return Ok(None);
        }
        self.shared.join(key, false).map(Some)
    }

    /// Names the `farloop` program, so that it can watch over the tunnel program and stop
    /// it if the daemon dies. Call before `run`.
    pub fn watch_tunnel_with(&self, program: PathBuf) {
        let _ = self.shared.guard.set(program);
    }

    /// Serves until asked to stop.
    pub async fn run(mut self) {
        {
            // A phone paired through the tunnel can only find this computer while the
            // tunnel is up, so it starts with the daemon.
            let mut state = self.shared.state.lock().unwrap();
            if state.pairing.as_ref().is_some_and(|pairing| pairing.hosted) {
                state.tunnel(&self.shared);
            }
        }
        loop {
            tokio::select! {
                accepted = self.socket.accept() => {
                    if let Ok(stream) = accepted {
                        tokio::spawn(serve(self.shared.clone(), stream));
                    }
                }
                _ = self.shared.stop.notified() => break,
            }
        }
        local::Listener::forget(&self.shared.paths);
        // The relay on this computer and the tunnel program stop with the daemon.
        self.shared.state.lock().unwrap().tunnel = None;
        self.shared.journal.line("daemon stopped");
    }
}

async fn send(writer: &mut OwnedWriteHalf, event: &Event) -> io::Result<()> {
    let mut line = serde_json::to_string(event).map_err(io::Error::other)?;
    line.push('\n');
    let sent = writer.write_all(line.as_bytes()).await;
    line.zeroize();
    sent
}

async fn serve(shared: Arc<Shared>, stream: local::Stream) {
    // Only the user the daemon runs as may talk to it.
    if !local::same_user(&stream) {
        return;
    }
    let (reader, mut writer) = local::split(stream);
    let mut lines = BufReader::new(reader).lines();
    let Ok(Some(mut line)) = lines.next_line().await else { return };
    let request = serde_json::from_str::<Request>(&line);
    line.zeroize();
    let error = |message: String| Event::Error { message };
    let _ = match request {
        Err(problem) => send(&mut writer, &error(format!("not a request: {problem}"))).await,
        Ok(Request::Open { mut url, route, wait }) => {
            let (decision, outcome) = shared.open(&url, route.map(Policy::from));
            url.zeroize();
            let sent = send(&mut writer, &decision).await;
            match outcome {
                Some(outcome) if wait && sent.is_ok() => match wait_for(outcome).await {
                    Some(event) => send(&mut writer, &event).await,
                    None => Ok(()),
                },
                _ => sent,
            }
        }
        Ok(Request::Status) => send(&mut writer, &shared.status()).await,
        Ok(Request::Set { policy, browser, relay, tunnel_command, tunnel_address, tunnel_port }) => {
            let event = match shared.set(policy, browser, relay, tunnel_command, tunnel_address, tunnel_port) {
                Ok(()) => Event::Done,
                Err(problem) => error(problem),
            };
            send(&mut writer, &event).await
        }
        Ok(Request::Pair { tunnel }) => {
            let mut ready = if tunnel { shared.set(None, None, Some("tunnel".to_owned()), None, None, None) } else { Ok(()) };
            if ready.is_ok()
                && let Some(state) = shared.tunnel_for_pairing()
            {
                let _ = send(&mut writer, &Event::Preparing { message: "Opening a tunnel to this computer…".to_owned() }).await;
                ready = shared.tunnel_ready(state).await;
            }
            // A code is shown only for a relay that answers now: a phone sent to one that
            // does not would wait for nothing.
            if ready.is_ok()
                && let Some(relay) = shared.relay_for_pairing()
            {
                ready = relay_answers(&relay).await;
            }
            match ready.and_then(|()| shared.pair()) {
                Err(problem) => send(&mut writer, &error(problem)).await,
                Ok(Offered { code, relay, hosted, ended }) => {
                    let code = Event::PairingCode { code, expires_in_seconds: PAIRING_LIFETIME.as_secs(), relay, hosted };
                    let shown = send(&mut writer, &code).await;
                    match wait_for(ended).await {
                        Some(Ok(phone)) if shown.is_ok() => send(&mut writer, &Event::Paired { phone }).await,
                        Some(Err(problem)) if shown.is_ok() => send(&mut writer, &error(problem)).await,
                        _ => shown,
                    }
                }
            }
        }
        Ok(Request::Unpair) => {
            shared.unpair();
            send(&mut writer, &Event::Done).await
        }
        Ok(Request::Remote { name }) => match shared.introduce(&name) {
            Err(problem) => send(&mut writer, &error(problem)).await,
            Ok(Asked { id, phone, name, ended }) => {
                let asked = send(&mut writer, &Event::Asking { phone, expires_in_seconds: INTRODUCTION_LIFETIME.as_secs() }).await;
                tokio::select! {
                    answer = wait_for(ended) => match answer {
                        Some(Ok(key)) if asked.is_ok() => {
                            let mut event = Event::SetupKey { key, name };
                            let sent = send(&mut writer, &event).await;
                            if let Event::SetupKey { key, .. } = &mut event {
                                key.zeroize();
                            }
                            sent
                        }
                        Some(Err(problem)) if asked.is_ok() => send(&mut writer, &error(problem)).await,
                        _ => asked,
                    },
                    // Whoever asked went away: the question is taken back from the phone.
                    _ = lines.next_line() => {
                        shared.end_introduction(&id, ResultName::ListenerGone, "it was cancelled on the computer");
                        Ok(())
                    }
                }
            }
        },
        Ok(Request::ForgetRemote { id }) => {
            shared.forget_remote(&id);
            send(&mut writer, &Event::Done).await
        }
        Ok(Request::Join { mut key, replace }) => {
            let joined = shared.join(&key, replace);
            key.zeroize();
            match joined {
                Ok(phone) => send(&mut writer, &Event::Paired { phone }).await,
                Err(problem) => send(&mut writer, &error(problem)).await,
            }
        }
        Ok(Request::Code { url, code, command, route }) => {
            let (decision, shown) = shared.offer_code(&url, &code, &command, route.map(Policy::from));
            let sent = send(&mut writer, &decision).await;
            match shown {
                Some((id, outcome)) if sent.is_ok() => follow_code(&shared, id, outcome, &mut lines, &mut writer).await,
                _ => sent,
            }
        }
        Ok(Request::Ended { .. }) => send(&mut writer, &error("there is no login on this connection to end".to_owned())).await,
        Ok(Request::Stop) => {
            let sent = send(&mut writer, &Event::Done).await;
            shared.stop.notify_one();
            sent
        }
    };
}

async fn wait_for<T: Clone>(mut value: watch::Receiver<Option<T>>) -> Option<T> {
    loop {
        if let Some(value) = value.borrow_and_update().clone() {
            return Some(value);
        }
        if value.changed().await.is_err() {
            return value.borrow().clone();
        }
    }
}

/// Stays with the command that printed a device code. Whichever comes first ends it: the
/// command reporting how it finished, or the phone denying, or time running out.
async fn follow_code(
    shared: &Arc<Shared>,
    id: AttemptId,
    outcome: watch::Receiver<Option<Event>>,
    lines: &mut Lines<BufReader<OwnedReadHalf>>,
    writer: &mut OwnedWriteHalf,
) -> io::Result<()> {
    tokio::select! {
        line = lines.next_line() => {
            let (result, detail) = match line.ok().flatten().and_then(|line| serde_json::from_str::<Request>(&line).ok()) {
                Some(Request::Ended { success: true }) => (ResultName::Accepted, "the command finished"),
                Some(Request::Ended { success: false }) => (ResultName::Failed, "the command ended with an error"),
                _ => (ResultName::ListenerGone, "the command went away"),
            };
            shared.finish_code(&id, result, detail);
            Ok(())
        }
        // The phone said no, or nobody answered in time: the command is told, so it can stop.
        event = wait_for(outcome) => match event {
            Some(event) => send(writer, &event).await,
            None => Ok(()),
        },
    }
}

/// Hands what the relay link collects to the daemon, for as long as the link lives.
async fn collect(shared: Arc<Shared>, mut incoming: mpsc::UnboundedReceiver<Incoming>) {
    while let Some(incoming) = incoming.recv().await {
        shared.received(incoming);
    }
}

impl State {
    /// The link to a relay, started on first use. Changing relay replaces the link. When
    /// the relay is this computer (`hosted`), the daemon reaches it directly on loopback
    /// and never through the tunnel.
    fn link(&mut self, shared: &Arc<Shared>, relay: &str, hosted: bool) -> RelayLink {
        let relay = if hosted { self.tunnel(shared).local().to_owned() } else { relay.to_owned() };
        match &self.link {
            Some((connected, link)) if *connected == relay => link.clone(),
            _ => {
                let (link, incoming) = RelayLink::start(relay.clone());
                tokio::spawn(collect(shared.clone(), incoming));
                self.link = Some((relay, link.clone()));
                link
            }
        }
    }

    /// The relay on this computer and its tunnel, started on first use.
    fn tunnel(&mut self, shared: &Arc<Shared>) -> &Tunnel {
        if self.tunnel.is_none() {
            let journal = shared.journal.clone();
            let log: Log = Arc::new(move |line| journal.line(line));
            self.tunnel = Some(Tunnel::start(&self.config.tunnel, shared.guard.get().cloned(), log));
            self.serve_mailboxes();
        }
        self.tunnel.as_ref().expect("just started")
    }

    /// Tells the relay on this computer which mailboxes are its own. It serves no others.
    fn serve_mailboxes(&self) {
        let Some(tunnel) = &self.tunnel else { return };
        let mut mailboxes: Vec<String> = self.welcomed.iter().cloned().collect();
        if let Some(pairing) = self.pairing.as_ref().filter(|pairing| pairing.hosted) {
            mailboxes.push(pairing.to_phone().id);
            // The phone answers each session in a mailbox of that session.
            let sessions = self.details.keys().chain(self.codes.keys()).chain(self.introductions.keys());
            mailboxes.extend(sessions.filter_map(|id| reply_mailbox(pairing, id)).map(|mailbox| mailbox.id));
        }
        if let Some(offer) = self.offer.as_ref().filter(|offer| offer.hosted) {
            mailboxes.extend([offer.offer.inbox().id, offer.offer.outbox().id]);
        }
        tunnel.serve(mailboxes);
    }

    /// Stops the tunnel once nothing needs it: tunnel pairing is off and no phone is
    /// paired through it.
    fn settle_tunnel(&mut self) {
        let needed = self.config.tunnel.on
            || self.pairing.as_ref().is_some_and(|pairing| pairing.hosted)
            || self.offer.as_ref().is_some_and(|offer| offer.hosted);
        if !needed && let Some(tunnel) = self.tunnel.take() {
            if self.link.as_ref().is_some_and(|(connected, _)| connected == tunnel.local()) {
                self.link = None;
            }
            self.welcomed = None;
        }
    }

    /// Why the paired phone cannot reach this computer right now, when it cannot. Only a
    /// phone paired through the tunnel can be cut off this way.
    fn phone_problem(&self) -> Option<String> {
        let pairing = self.pairing.as_ref().filter(|pairing| pairing.hosted)?;
        match self.tunnel.as_ref().map(Tunnel::state) {
            Some(TunnelState::Up { address }) if address == pairing.relay => None,
            Some(TunnelState::Up { .. }) => Some("the tunnel has a new address since the phone was paired. Pair again: farloop pair".to_owned()),
            Some(TunnelState::Failed { reason }) => Some(format!("the tunnel is down: {reason}")),
            Some(TunnelState::Starting) | None => Some("the tunnel is still starting".to_owned()),
        }
    }

    /// Starts listening for the phone's answers in a session that is about to open.
    fn listen(&mut self, shared: &Arc<Shared>, pairing: &Pairing, session: &SessionId) -> RelayLink {
        let link = self.link(shared, &pairing.relay, pairing.hosted);
        link.subscribe(&pairing.to_computer(session));
        self.serve_mailboxes();
        link
    }

    /// A session has ended: its mailbox is let go. With no session left, the link has
    /// nothing to wait for and stays away from the relay.
    fn done_with(&mut self, shared: &Arc<Shared>, id: &AttemptId) {
        if let Some(pairing) = self.pairing.clone()
            && let Some(mailbox) = reply_mailbox(&pairing, id)
        {
            self.link(shared, &pairing.relay, pairing.hosted).unsubscribe(&mailbox);
        }
        self.serve_mailboxes();
    }

    /// Seals a message for the phone in an attempt's session and leaves it in the phone's
    /// mailbox. Does nothing while the phone has not answered the session's hello.
    fn tell_phone(&mut self, shared: &Arc<Shared>, id: &AttemptId, message: &ToPhone) {
        let Some(pairing) = self.pairing.clone() else { return };
        let Some(details) = self.details.get_mut(id) else { return };
        if let Ok(envelope) = details.session.send(message) {
            self.link(shared, &pairing.relay, pairing.hosted).post(&pairing.to_phone(), envelope, false);
        }
    }
}

impl Shared {
    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Rule one, with the machine's answers filled in. Returns the decision and, when the
    /// login went to the phone, a way to wait for how it ends.
    fn open(self: &Arc<Self>, url: &str, forced: Option<Policy>) -> (Event, Option<watch::Receiver<Option<Event>>>) {
        let browser = self.state.lock().unwrap().config.browser.clone();
        let local = |reason: String| {
            let decision = Event::Decision { route: Route::Local.into(), attempt: None, sign_in_host: None, reason, browser: browser.clone() };
            (decision, None)
        };

        let request = match LoginRequest::parse(url) {
            Ok(request) => request,
            Err(why) => return local(format!("not a login Farloop carries: {why}")),
        };
        // Read from the OS, never by connecting: some CLIs serve exactly one connection.
        let port = request.redirect.port;
        let Some(listener) = self.machine.listener_on(port) else {
            return local(format!("no single program of yours is listening on port {port}"));
        };
        let presence = self.machine.presence();

        let mut state = self.state.lock().unwrap();
        let policy = forced.unwrap_or(state.config.policy.into());
        let Some(pairing) = state.pairing.clone() else {
            return local("no phone is paired".to_owned());
        };
        if let Some(problem) = state.phone_problem() {
            self.journal.line(&format!("login at {} stays on this computer: {problem}", request.sign_in_host));
            drop(state);
            return local(format!("the phone cannot reach this computer: {problem}"));
        }
        let chosen = route(policy, presence, true);
        let reason = match (chosen, policy) {
            (Route::Local, Policy::Local) => "set to always sign in on this computer",
            (Route::Local, _) => "you are at the computer",
            (Route::Phone, Policy::Phone) => "set to always sign in on the phone",
            (Route::Phone, _) => "the screen is locked or off",
            (Route::Both, _) => "you may be away, so both are offered",
        };
        self.journal.line(&format!("login at {} from {}: {reason}", request.sign_in_host, program(&listener.command)));
        if chosen == Route::Local {
            drop(state);
            return local(reason.to_owned());
        }

        // The session's ID doubles as the attempt's: one session carries one login.
        let session_id = SessionId::random();
        let new_id = AttemptId(session_id.to_string());
        let id = state.attempts.open(new_id.clone(), request.clone(), listener.identity, self.now());
        if id == new_id {
            let Ok((session, hello)) = ComputerSession::start(&state.identity, &pairing.peer_public(), session_id) else {
                state.attempts.close(&id);
                drop(state);
                return local("the session with the phone could not be started".to_owned());
            };
            let address = match request.redirect.host {
                LoopbackHost::V6 if listener.on_ipv6 => IpAddr::V6(Ipv6Addr::LOCALHOST),
                _ if listener.on_ipv4 => IpAddr::V4(Ipv4Addr::LOCALHOST),
                _ => IpAddr::V6(Ipv6Addr::LOCALHOST),
            };
            let details = Details {
                sign_in_host: request.sign_in_host.clone(),
                cli: listener.command.clone(),
                port,
                address,
                listener: listener.identity,
                opened: Instant::now(),
                authorize_url: request.authorize_url.clone(),
                outcome: watch::channel(None).0,
                session,
            };
            state.details.insert(id.clone(), details);
            // The hello says nothing about the login. It asks the relay to wake the phone;
            // the URL follows only once the phone has answered.
            let link = state.listen(self, &pairing, &session_id);
            link.post(&pairing.to_phone(), hello, true);
            tokio::spawn(self.clone().watch(id.clone()));
        }
        let outcome = state.details.get(&id).map(|details| details.outcome.subscribe());
        let decision = Event::Decision {
            route: chosen.into(),
            attempt: Some(id.0),
            sign_in_host: Some(request.sign_in_host),
            reason: reason.to_owned(),
            browser,
        };
        (decision, outcome)
    }

    /// An envelope arrived from the relay: a phone answering a pairing code, or the paired
    /// phone speaking inside a session.
    fn received(self: &Arc<Self>, incoming: Incoming) {
        let mut state = self.state.lock().unwrap();
        if state.offer.as_ref().is_some_and(|offer| offer.offer.inbox().id == incoming.mailbox) {
            return self.pairing_hello(&mut state, &incoming.envelope);
        }
        let Some(pairing) = state.pairing.clone() else { return };
        let Some((session_id, _)) = peek(&incoming.envelope) else { return };
        // An envelope counts only in the mailbox of the session it names.
        if pairing.to_computer(&session_id).id != incoming.mailbox {
            return;
        }
        let id = AttemptId(session_id.to_string());
        if let Some(asking) = state.introductions.get_mut(&id) {
            match asking.session.receive(&incoming.envelope) {
                // The phone answered the hello: now it is asked about the machine.
                Ok(None) => {
                    let message = asking.introduction.message(INTRODUCTION_LIFETIME.saturating_sub(asking.opened.elapsed()).as_secs());
                    if let Ok(envelope) = asking.session.send(&message) {
                        state.link(self, &pairing.relay, pairing.hosted).post(&pairing.to_phone(), envelope, false);
                    }
                }
                Ok(Some(ToComputer::Introduced)) => {
                    drop(state);
                    self.introduced(&id);
                }
                Ok(Some(ToComputer::Deny)) => {
                    drop(state);
                    self.end_introduction(&id, ResultName::Denied, "it was declined on the phone");
                }
                // There is no callback to take here.
                Ok(Some(ToComputer::Callback { .. })) | Err(_) => {}
            }
            return;
        }
        if let Some(login) = state.codes.get_mut(&id) {
            match login.session.receive(&incoming.envelope) {
                // The phone answered the hello: now the code is sent to it.
                Ok(None) => {
                    let message = ToPhone::Code {
                        verification_url: login.code.verification_url.clone(),
                        user_code: login.code.user_code.clone(),
                        cli: login.cli.clone(),
                        expires_in_seconds: ATTEMPT_LIFETIME.saturating_sub(login.opened.elapsed()).as_secs(),
                        from: pairing.from_key.then(computer_name),
                    };
                    if let Ok(envelope) = login.session.send(&message) {
                        state.link(self, &pairing.relay, pairing.hosted).post(&pairing.to_phone(), envelope, false);
                    }
                }
                Ok(Some(ToComputer::Deny)) => {
                    drop(state);
                    self.finish_code(&id, ResultName::Denied, "denied on the phone");
                }
                // A device-code login has no callback to take, and asked about no machine.
                Ok(Some(ToComputer::Callback { .. } | ToComputer::Introduced)) | Err(_) => {}
            }
            return;
        }
        let Some(details) = state.details.get_mut(&id) else { return };
        match details.session.receive(&incoming.envelope) {
            // The phone answered the hello. Now, and only now, the login is sent to it.
            Ok(None) => {
                let request = ToPhone::Request {
                    authorize_url: details.authorize_url.clone(),
                    cli: details.cli.clone(),
                    expires_in_seconds: ATTEMPT_LIFETIME.saturating_sub(details.opened.elapsed()).as_secs(),
                    // A machine set up with a key may be one of many under one name.
                    from: pairing.from_key.then(computer_name),
                };
                if let Ok(envelope) = details.session.send(&request) {
                    state.link(self, &pairing.relay, pairing.hosted).post(&pairing.to_phone(), envelope, false);
                }
            }
            // The replay may wait on the CLI for a while; it must not hold up the link.
            Ok(Some(ToComputer::Callback { url })) => {
                drop(state);
                tokio::spawn(self.clone().callback(id, url));
            }
            Ok(Some(ToComputer::Deny)) => {
                let open = state.attempts.close(&id);
                drop(state);
                if open {
                    self.finish(&id, Outcome::Denied);
                }
            }
            // Not from the paired phone, altered, a repeat, or a yes to a machine that a
            // login never asked about: dropped.
            Ok(Some(ToComputer::Introduced)) | Err(_) => {}
        }
    }

    /// Ends the attempt when its CLI stops listening or its time runs out.
    async fn watch(self: Arc<Self>, id: AttemptId) {
        loop {
            tokio::time::sleep(self.watch_interval).await;
            let Some((port, listener)) = self.state.lock().unwrap().details.get(&id).map(|details| (details.port, details.listener)) else {
                return;
            };
            let listener_now = self.machine.listener_on(port).map(|listener| listener.identity);

            let (expired, gone) = {
                let mut state = self.state.lock().unwrap();
                let expired = state.attempts.expire(self.now());
                (expired, listener_now != Some(listener) && state.attempts.close(&id))
            };
            for expired_id in &expired {
                self.finish(expired_id, Outcome::Expired);
            }
            if gone {
                self.finish(&id, Outcome::ListenerGone);
            }
        }
    }

    /// Rule two, with the machine's answers filled in, and then the replay itself.
    async fn callback(self: Arc<Self>, id: AttemptId, mut url: String) {
        let target = self.state.lock().unwrap().details.get(&id).map(|details| (details.port, details.address));
        // Who listens right now, as the OS says at this moment.
        let listener_now = target.and_then(|(port, _)| self.machine.listener_on(port)).map(|listener| listener.identity);
        let claimed = self.state.lock().unwrap().attempts.claim_replay(&id, &url, listener_now, self.now());
        url.zeroize();

        match (claimed, target) {
            (Ok(mut request), Some((port, address))) => {
                let outcome = match replay(address, port, &request).await {
                    Ok(answer) if answer.status < 400 => Outcome::Accepted { status: answer.status },
                    Ok(answer) => Outcome::Rejected { status: answer.status },
                    Err(reason) => Outcome::Failed { reason },
                };
                request.target.zeroize();
                self.finish(&id, outcome);
            }
            (Ok(mut request), None) => {
                request.target.zeroize();
                self.finish(&id, Outcome::ListenerGone);
            }
            (Err(refusal), _) => {
                let refused = ToPhone::Refused { reason: refusal.to_string(), is_final: refusal.is_final() };
                self.state.lock().unwrap().tell_phone(&self, &id, &refused);
                match refusal {
                    Refusal::Expired => self.finish(&id, Outcome::Expired),
                    Refusal::ListenerGone | Refusal::ListenerChanged => self.finish(&id, Outcome::ListenerGone),
                    Refusal::UnknownAttempt | Refusal::AlreadyUsed | Refusal::Callback(_) => {}
                }
            }
        }
    }

    /// Reports how an attempt ended to whoever waits for it. Does nothing the second time.
    fn finish(self: &Arc<Self>, id: &AttemptId, outcome: Outcome) {
        let (result, detail) = match &outcome {
            Outcome::Accepted { status } => (ResultName::Accepted, format!("the CLI's listener answered {status}")),
            Outcome::Rejected { status } => (ResultName::Rejected, format!("the CLI's listener answered {status}")),
            Outcome::Failed { reason } => (ResultName::Failed, reason.clone()),
            Outcome::Denied => (ResultName::Denied, "denied on the phone".to_owned()),
            Outcome::Expired => (ResultName::Expired, format!("nobody signed in within {} minutes", ATTEMPT_LIFETIME.as_secs() / 60)),
            Outcome::ListenerGone => (ResultName::ListenerGone, "the CLI stopped waiting: it finished in the local browser, or gave up".to_owned()),
        };
        let mut state = self.state.lock().unwrap();
        if !state.details.contains_key(id) {
            return;
        }
        state.tell_phone(self, id, &ToPhone::Outcome { result, detail: detail.clone() });
        let Some(details) = state.details.remove(id) else { return };
        details.outcome.send_replace(Some(Event::Outcome { attempt: id.0.clone(), result, detail: detail.clone() }));
        self.journal.line(&format!("login at {} from {}: {result:?}, {detail}", details.sign_in_host, program(&details.cli)));
        state.recent.push_front(Recent { at: utc_now(), sign_in_host: details.sign_in_host, cli: details.cli, result, detail });
        state.recent.truncate(RECENT_KEPT);
        state.done_with(self, id);
    }

    /// A command printed a device code. Shows it on the phone when the person is away.
    /// Returns the decision and, when it went to the phone, a way to follow how it ends.
    fn offer_code(self: &Arc<Self>, url: &str, user_code: &str, command: &str, forced: Option<Policy>) -> (Event, Option<Following>) {
        let local = |reason: String| (Event::Decision { route: Route::Local.into(), attempt: None, sign_in_host: None, reason, browser: None }, None);
        let code = match DeviceCode::read(url, user_code) {
            Ok(code) => code,
            Err(why) => return local(format!("not a device code Farloop carries: {why}")),
        };
        let presence = self.machine.presence();
        let mut state = self.state.lock().unwrap();
        let Some(pairing) = state.pairing.clone() else {
            return local("no phone is paired".to_owned());
        };
        if let Some(problem) = state.phone_problem() {
            return local(format!("the phone cannot reach this computer: {problem}"));
        }
        let policy = forced.unwrap_or(state.config.policy.into());
        let chosen = route(policy, presence, true);
        let cli = crate::machine::display_local_command(&command.split(' ').map(str::to_owned).collect::<Vec<_>>());
        self.journal.line(&format!("device code for {} from {}: {chosen:?}", code.host, program(&cli)));
        if chosen == Route::Local {
            return local("you are at the computer; the code is in the terminal".to_owned());
        }
        let session_id = SessionId::random();
        let id = AttemptId(session_id.to_string());
        let Ok((session, hello)) = ComputerSession::start(&state.identity, &pairing.peer_public(), session_id) else {
            return local("the session with the phone could not be started".to_owned());
        };
        let host = code.host.clone();
        let outcome = watch::channel(None).0;
        let following = outcome.subscribe();
        state.codes.insert(id.clone(), CodeLogin { code, cli, opened: Instant::now(), outcome, session });
        let link = state.listen(self, &pairing, &session_id);
        link.post(&pairing.to_phone(), hello, true);
        drop(state);

        let (shared, expiring) = (self.clone(), id.clone());
        tokio::spawn(async move {
            tokio::time::sleep(ATTEMPT_LIFETIME).await;
            shared.finish_code(&expiring, ResultName::Expired, "nobody entered the code in time");
        });
        let decision = Event::Decision {
            route: chosen.into(),
            attempt: Some(id.0.clone()),
            sign_in_host: Some(host),
            reason: "the code was sent to the phone".to_owned(),
            browser: None,
        };
        (decision, Some((id, following)))
    }

    /// Ends a device-code login and tells the phone. Does nothing the second time.
    fn finish_code(self: &Arc<Self>, id: &AttemptId, result: ResultName, detail: &str) {
        let mut state = self.state.lock().unwrap();
        let Some(mut login) = state.codes.remove(id) else { return };
        if let Some(pairing) = state.pairing.clone()
            && let Ok(envelope) = login.session.send(&ToPhone::Outcome { result, detail: detail.to_owned() })
        {
            state.link(self, &pairing.relay, pairing.hosted).post(&pairing.to_phone(), envelope, false);
        }
        login.outcome.send_replace(Some(Event::Outcome { attempt: id.0.clone(), result, detail: detail.to_owned() }));
        self.journal.line(&format!("device code for {} from {}: {result:?}, {detail}", login.code.host, program(&login.cli)));
        state.recent.push_front(Recent { at: utc_now(), sign_in_host: login.code.host, cli: login.cli, result, detail: detail.to_owned() });
        state.recent.truncate(RECENT_KEPT);
        state.done_with(self, id);
    }

    /// When pairing goes through the tunnel: makes sure the tunnel is started, and returns
    /// the way to follow it coming up.
    fn tunnel_for_pairing(self: &Arc<Self>) -> Option<watch::Receiver<TunnelState>> {
        let mut state = self.state.lock().unwrap();
        if !state.config.tunnel.on {
            return None;
        }
        let tunnel = state.tunnel(self);
        if matches!(tunnel.state(), TunnelState::Failed { .. }) {
            tunnel.try_again();
        }
        Some(tunnel.watch())
    }

    /// Waits until the tunnel is up and answers, or says why it is not.
    async fn tunnel_ready(self: &Arc<Self>, mut tunnel: watch::Receiver<TunnelState>) -> Result<(), String> {
        let up = async {
            // A tunnel that had failed was just asked to try again: let that show first.
            if matches!(*tunnel.borrow(), TunnelState::Failed { .. }) {
                let _ = tokio::time::timeout(Duration::from_secs(3), tunnel.changed()).await;
            }
            loop {
                match tunnel.borrow_and_update().clone() {
                    TunnelState::Up { .. } => return Ok(()),
                    TunnelState::Failed { reason } => return Err(reason),
                    TunnelState::Starting => {}
                }
                if tunnel.changed().await.is_err() {
                    return Err("the tunnel was stopped".to_owned());
                }
            }
        };
        match tokio::time::timeout(TUNNEL_WAIT, up).await {
            Ok(came_up) => came_up?,
            Err(_) => return Err("the tunnel did not come up in time. Check that this computer is online and try again".to_owned()),
        }
        // It may have come up long ago. A code is shown only for an address that answers now.
        for _ in 0..2 {
            let answers = self.state.lock().unwrap().tunnel.as_ref().map(Tunnel::answers);
            let Some(answers) = answers else { break };
            if answers.await {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        Err("the tunnel is open but nothing comes through it. Check that this computer is online and try again".to_owned())
    }

    /// The relay the next pairing goes through, when that is a relay elsewhere and not
    /// this computer behind a tunnel.
    fn relay_for_pairing(&self) -> Option<String> {
        let state = self.state.lock().unwrap();
        (!state.config.tunnel.on).then(|| relay_in_use(state.config.relay.as_deref(), BUILT_IN_RELAY))
    }

    /// Puts a pairing code on offer. Returns its text and a way to wait for how it ends.
    fn pair(self: &Arc<Self>) -> Result<Offered, String> {
        let mut state = self.state.lock().unwrap();
        let (relay, hosted) = if state.config.tunnel.on {
            match state.tunnel.as_ref().map(Tunnel::state) {
                Some(TunnelState::Up { address }) => (address, true),
                Some(TunnelState::Failed { reason }) => return Err(reason),
                _ => return Err("the tunnel is not up yet".to_owned()),
            }
        } else {
            (relay_in_use(state.config.relay.as_deref(), BUILT_IN_RELAY), false)
        };
        if let Some(previous) = state.offer.take() {
            state.link(self, &previous.relay, previous.hosted).unsubscribe(&previous.offer.inbox());
            previous.ended.send_replace(Some(Err("a newer pairing code replaced this one".to_owned())));
        }
        let offer = if hosted { PairingOffer::generate().hosted() } else { PairingOffer::generate() };
        let code = offer.code(&relay, &state.identity, &computer_name());
        let inbox = offer.inbox();
        state.link(self, &relay, hosted).subscribe(&inbox);
        let (ended, waiting) = watch::channel(None);
        state.offer = Some(Offer { offer, relay: relay.clone(), hosted, ended });
        state.serve_mailboxes();
        drop(state);

        let shared = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(PAIRING_LIFETIME).await;
            let mut state = shared.state.lock().unwrap();
            if state.offer.as_ref().is_some_and(|current| current.offer.inbox() == inbox)
                && let Some(expired) = state.offer.take()
            {
                state.link(&shared, &expired.relay, expired.hosted).unsubscribe(&inbox);
                expired.ended.send_replace(Some(Err("the pairing code expired".to_owned())));
                state.serve_mailboxes();
                state.settle_tunnel();
            }
        });
        Ok(Offered { code, relay, hosted, ended: waiting })
    }

    /// A phone answered the pairing code. It is accepted only if it proves it knows the
    /// code's secret; anything else is dropped and the code stays good for the real phone.
    fn pairing_hello(self: &Arc<Self>, state: &mut State, hello: &[u8]) {
        let Some(offer) = &state.offer else { return };
        let Ok((pairing, welcome)) = offer.offer.accept(&state.identity, &offer.relay, hello) else { return };
        // The code is used up: a second phone showing the same code gets no answer.
        let Some(offer) = state.offer.take() else { return };
        state.welcomed = offer.hosted.then(|| offer.offer.outbox().id);
        let link = state.link(self, &offer.relay, offer.hosted);
        link.post(&offer.offer.outbox(), welcome, false);
        link.unsubscribe(&offer.offer.inbox());
        if let Err(problem) = write_private(&self.paths.pairing, &pairing) {
            offer.ended.send_replace(Some(Err(format!("the pairing could not be saved: {problem}"))));
            state.serve_mailboxes();
            return;
        }
        self.journal.line(if pairing.hosted { "paired with a phone, through the tunnel" } else { "paired with a phone" });
        let phone = pairing.peer_name.clone();
        state.pairing = Some(pairing);
        state.serve_mailboxes();
        state.settle_tunnel();
        offer.ended.send_replace(Some(Ok(phone)));
    }

    /// Asks the phone to take on a machine that has no screen to show a code on. The
    /// machine's keys are made here and travel to the phone only inside a sealed session,
    /// after the phone has proved who it is.
    fn introduce(self: &Arc<Self>, name: &str) -> Result<Asked, String> {
        let mut state = self.state.lock().unwrap();
        let Some(pairing) = state.pairing.clone() else {
            return Err("no phone is paired. Pair a phone first, then add the machines".to_owned());
        };
        if pairing.hosted {
            return Err(REMOTE_NEEDS_RELAY.to_owned());
        }
        let introduction = Introduction::generate(name).ok_or("give the machines a name")?;
        let name = introduction.name().to_owned();
        if state.remotes.iter().any(|remote| remote.name == name) {
            return Err(format!("the name {name} is already in the list. Choose another, or remove that one first"));
        }
        let session_id = SessionId::random();
        let id = AttemptId(session_id.to_string());
        let Ok((session, hello)) = ComputerSession::start(&state.identity, &pairing.peer_public(), session_id) else {
            return Err("the session with the phone could not be started".to_owned());
        };
        let (ended, waiting) = watch::channel(None);
        state.introductions.insert(id.clone(), Introducing { introduction, opened: Instant::now(), session, ended });
        let link = state.listen(self, &pairing, &session_id);
        link.post(&pairing.to_phone(), hello, true);
        drop(state);
        self.journal.line("asked the phone to add a remote machine");

        let (shared, expiring) = (self.clone(), id.clone());
        tokio::spawn(async move {
            tokio::time::sleep(INTRODUCTION_LIFETIME).await;
            shared.end_introduction(&expiring, ResultName::Expired, "the phone did not answer in time. Open Farloop on the phone and try again");
        });
        Ok(Asked { id, phone: pairing.peer_name, name, ended: waiting })
    }

    /// The person agreed on the phone. The setup key is made and handed to whoever asked.
    /// It is kept nowhere: the list holds the machine's name and public key only.
    fn introduced(self: &Arc<Self>, id: &AttemptId) {
        let mut state = self.state.lock().unwrap();
        let Some(mut asking) = state.introductions.remove(id) else { return };
        let key = match state.pairing.clone() {
            Some(pairing) => {
                let key = asking.introduction.key(&pairing).map_err(|error| error.to_string());
                let (result, detail) =
                    if key.is_ok() { (ResultName::Accepted, "the machine was added") } else { (ResultName::Failed, "no key could be made") };
                if let Ok(envelope) = asking.session.send(&ToPhone::Outcome { result, detail: detail.to_owned() }) {
                    state.link(self, &pairing.relay, pairing.hosted).post(&pairing.to_phone(), envelope, false);
                }
                key
            }
            None => Err("the phone was unpaired meanwhile".to_owned()),
        };
        if key.is_ok() {
            state.remotes.push(Remote { id: asking.introduction.id(), name: asking.introduction.name().to_owned(), added: utc_now() });
            let _ = write_private(&self.paths.remotes, &state.remotes);
            self.journal.line("a remote machine was added");
        }
        asking.ended.send_replace(Some(key));
        state.done_with(self, id);
    }

    /// Ends a question about a remote machine that got no yes: the phone is told, and so
    /// is whoever waits for the key. Does nothing once the question is answered.
    fn end_introduction(self: &Arc<Self>, id: &AttemptId, result: ResultName, why: &str) {
        let mut state = self.state.lock().unwrap();
        let Some(mut asking) = state.introductions.remove(id) else { return };
        if let Some(pairing) = state.pairing.clone()
            && let Ok(envelope) = asking.session.send(&ToPhone::Outcome { result, detail: why.to_owned() })
        {
            state.link(self, &pairing.relay, pairing.hosted).post(&pairing.to_phone(), envelope, false);
        }
        asking.ended.send_replace(Some(Err(why.to_owned())));
        self.journal.line(&format!("a remote machine was not added: {result:?}"));
        state.done_with(self, id);
    }

    fn forget_remote(self: &Arc<Self>, id: &str) {
        let mut state = self.state.lock().unwrap();
        state.remotes.retain(|remote| remote.id != id);
        let _ = write_private(&self.paths.remotes, &state.remotes);
    }

    /// Takes the place a setup key was made for: this machine becomes the computer the
    /// phone was told about, with the keys from the key. Returns the phone's name.
    fn join(self: &Arc<Self>, key: &str, replace: bool) -> Result<String, String> {
        let key = SetupKey::parse(key.trim()).map_err(|error| error.to_string())?;
        let mut state = self.state.lock().unwrap();
        // The same key again changes nothing and is not an error: a daemon that found its
        // key in the environment has already used it when `farloop join` comes with it.
        if let Some(pairing) = state.pairing.as_ref()
            && pairing.peer_public() == key.pairing.peer_public()
            && state.identity.public() == key.identity.public()
        {
            return Ok(pairing.peer_name.clone());
        }
        if let Some(pairing) = state.pairing.as_ref().filter(|_| !replace) {
            return Err(format!(
                "this machine is already paired with {}. Run `farloop unpair` first, or `farloop join --replace`",
                pairing.peer_name
            ));
        }
        if !(state.details.is_empty() && state.codes.is_empty() && state.introductions.is_empty()) {
            return Err("a sign-in is under way. Try again when it has ended".to_owned());
        }
        // Both files or neither: a key pair without its pairing would answer to nobody.
        write_private(&self.paths.identity, &key.identity).map_err(|problem| format!("the key could not be saved: {problem}"))?;
        if let Err(problem) = write_private(&self.paths.pairing, &key.pairing) {
            let _ = write_private(&self.paths.identity, &state.identity);
            return Err(format!("the pairing could not be saved: {problem}"));
        }
        // A machine set up with a key reaches the phone through the key's relay, not a tunnel of its own.
        if state.config.tunnel.on {
            state.config.tunnel.on = false;
            let _ = write_private(&self.paths.config, &state.config);
        }
        if let Some(offer) = state.offer.take() {
            offer.ended.send_replace(Some(Err("this machine was set up with a key instead".to_owned())));
        }
        let phone = key.pairing.peer_name.clone();
        state.identity = key.identity;
        state.pairing = Some(key.pairing);
        state.link = None;
        state.welcomed = None;
        state.serve_mailboxes();
        state.settle_tunnel();
        self.journal.line("set up with a key: paired with a phone");
        Ok(phone)
    }

    fn unpair(self: &Arc<Self>) {
        let mut state = self.state.lock().unwrap();
        if let Some(pairing) = state.pairing.take() {
            let open: Vec<AttemptId> = state.details.keys().chain(state.codes.keys()).chain(state.introductions.keys()).cloned().collect();
            let link = state.link(self, &pairing.relay, pairing.hosted);
            for mailbox in open.iter().filter_map(|id| reply_mailbox(&pairing, id)) {
                link.unsubscribe(&mailbox);
            }
            self.journal.line("unpaired");
        }
        let _ = std::fs::remove_file(&self.paths.pairing);
        state.welcomed = None;
        state.serve_mailboxes();
        state.settle_tunnel();
    }

    fn status(&self) -> Event {
        let state = self.state.lock().unwrap();
        let mut waiting: Vec<&Details> = state.details.values().collect();
        waiting.sort_by_key(|details| details.opened);
        // A paired phone is reached through its pairing's relay, whatever new pairings would use.
        let paired_through = state.pairing.as_ref().filter(|pairing| !pairing.hosted).map(|pairing| pairing.relay.clone());
        Event::Status {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            policy: state.config.policy,
            browser: state.config.browser.clone(),
            relay: paired_through.or_else(|| (!state.config.tunnel.on).then(|| relay_in_use(state.config.relay.as_deref(), BUILT_IN_RELAY))),
            relay_is_default: !state.config.tunnel.on
                && state
                    .pairing
                    .as_ref()
                    .map_or(state.config.relay.is_none(), |pairing| !pairing.hosted && pairing.relay == default_relay(BUILT_IN_RELAY)),
            tunnel: (state.config.tunnel.on || state.tunnel.is_some()).then(|| match state.tunnel.as_ref().map(Tunnel::state) {
                None => TunnelStatus { state: "waiting".to_owned(), address: None, detail: None },
                Some(TunnelState::Starting) => TunnelStatus { state: "starting".to_owned(), address: None, detail: None },
                Some(TunnelState::Up { address }) => TunnelStatus { state: "up".to_owned(), address: Some(address), detail: None },
                Some(TunnelState::Failed { reason }) => TunnelStatus { state: "failed".to_owned(), address: None, detail: Some(reason) },
            }),
            phone: state.pairing.as_ref().map(|pairing| pairing.peer_name.clone()),
            phone_problem: state.phone_problem(),
            waiting: waiting
                .into_iter()
                .map(|details| Waiting {
                    sign_in_host: details.sign_in_host.clone(),
                    cli: details.cli.clone(),
                    seconds: details.opened.elapsed().as_secs(),
                })
                .collect(),
            recent: state.recent.iter().cloned().collect(),
            remotes: state.remotes.clone(),
        }
    }

    /// Changes settings. `relay` is an address, `tunnel` to make this computer its own
    /// relay behind a tunnel, or empty for neither.
    fn set(
        self: &Arc<Self>,
        policy: Option<PolicyName>,
        browser: Option<String>,
        relay: Option<String>,
        tunnel_command: Option<String>,
        tunnel_address: Option<String>,
        tunnel_port: Option<String>,
    ) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        let mut config = state.config.clone();
        if let Some(policy) = policy {
            config.policy = policy;
        }
        if let Some(browser) = browser {
            config.browser = (!browser.is_empty()).then_some(browser);
        }
        match relay.as_deref() {
            None => {}
            Some("tunnel") => config.tunnel.on = true,
            Some("") => (config.relay, config.tunnel.on) = (None, false),
            Some(address) => {
                let address = relay_address(address).ok_or("that is not a relay address. It looks like wss://relay.example.com/v1")?;
                (config.relay, config.tunnel.on) = (Some(address), false);
            }
        }
        let unset = |value: &str, word: &str| value.is_empty() || value == word;
        if let Some(command) = tunnel_command {
            config.tunnel.command = (!unset(&command, "default")).then_some(command);
        }
        if let Some(address) = tunnel_address {
            if !unset(&address, "auto") && relay_address(&address.replace("{port}", "1")).is_none() {
                return Err("that is not a tunnel address. It looks like https://name.example.com".to_owned());
            }
            config.tunnel.address = (!unset(&address, "auto")).then_some(address);
        }
        if let Some(port) = tunnel_port {
            config.tunnel.port = match port.as_str() {
                "" | "auto" => None,
                number => Some(number.parse::<u16>().ok().filter(|port| *port != 0).ok_or("the port is a number from 1 to 65535, or auto")?),
            };
        }
        write_private(&self.paths.config, &config).map_err(|problem| format!("could not save the settings: {problem}"))?;

        let tunnel_changed = (&config.tunnel.command, &config.tunnel.address, config.tunnel.port)
            != (&state.config.tunnel.command, &state.config.tunnel.address, state.config.tunnel.port);
        state.config = config;
        // A running tunnel was set up the old way: it starts over with the new settings.
        if tunnel_changed && let Some(tunnel) = state.tunnel.take() {
            if state.link.as_ref().is_some_and(|(connected, _)| connected == tunnel.local()) {
                state.link = None;
            }
            drop(tunnel);
            if state.pairing.as_ref().is_some_and(|pairing| pairing.hosted) {
                state.tunnel(self);
            }
        }
        state.settle_tunnel();
        Ok(())
    }
}

/// Whether a relay takes a connection right now, and what to say when it does not.
async fn relay_answers(relay: &str) -> Result<(), String> {
    // The TLS library needs its backend chosen once per process.
    let _ = rustls::crypto::ring::default_provider().install_default();
    match tokio::time::timeout(RELAY_PATIENCE, tokio_tungstenite::connect_async(relay)).await {
        Ok(Ok((mut socket, _))) => {
            let _ = socket.close(None).await;
            Ok(())
        }
        _ => {
            let which = if relay == default_relay(BUILT_IN_RELAY) {
                "Farloop's relay".to_owned()
            } else {
                format!("the relay at {}", crate::tunnel::host_of(relay))
            };
            Err(format!(
                "{which} cannot be reached. Check that this computer is online and try again. A relay of your own, or a tunnel from this computer, can be chosen instead"
            ))
        }
    }
}

/// Where the phone answers the session an attempt runs in.
fn reply_mailbox(pairing: &Pairing, id: &AttemptId) -> Option<Mailbox> {
    SessionId::parse(&id.0).map(|session| pairing.to_computer(&session))
}

/// The first word of a command line. Arguments stay out of the log.
fn program(command: &str) -> &str {
    command.split(' ').next().unwrap_or(command)
}

/// This computer's name, for the phone to show.
fn computer_name() -> String {
    crate::platform::computer_name()
}

#[cfg(test)]
mod tests {
    use super::{FARLOOP_RELAY, relay_in_use};

    #[test]
    fn a_relay_that_was_set_wins_and_farloops_own_is_the_default() {
        const BUILT_IN: &str = "wss://relay.example.com/v1";
        assert_eq!(relay_in_use(Some("wss://mine.example.com/v1"), Some(BUILT_IN)), "wss://mine.example.com/v1");
        assert_eq!(relay_in_use(Some("wss://mine.example.com/v1"), None), "wss://mine.example.com/v1");
        // With nothing set, pairing goes through Farloop's relay.
        assert_eq!(relay_in_use(None, None), FARLOOP_RELAY);
        assert_eq!(FARLOOP_RELAY, "wss://relay.farloop.dev/v1");
        // A build can name another default. One that is not an address is ignored, as is
        // the empty text a release workflow passes when the setting is not made.
        assert_eq!(relay_in_use(None, Some(BUILT_IN)), BUILT_IN);
        assert_eq!(relay_in_use(None, Some("https://relay.example.com")), BUILT_IN);
        assert_eq!(relay_in_use(None, Some("relay.example.com")), FARLOOP_RELAY);
        assert_eq!(relay_in_use(None, Some("")), FARLOOP_RELAY);
    }
}
