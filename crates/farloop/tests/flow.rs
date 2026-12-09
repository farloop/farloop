//! The daemon end to end, with a fake CLI listener and the stand-in phone: what reaches
//! the CLI's listener, and what never does.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use farloop::daemon::Daemon;
use farloop::ipc::{Event, PolicyName, Request, ResultName, RouteName};
use farloop::local::AsyncClient;
use farloop::machine::{Listener, Machine, ThisMachine};
use farloop::paths::Paths;
use farloop::relay_link::RelayLink;
use farloop::simphone::{PhoneEvent, SimPhone};
use farloop_core::{ListenerIdentity, Presence};
use farloop_relay::{NoPush, serve_with};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines, ReadHalf, WriteHalf};
use tokio::net::TcpListener;
use tokio::time::timeout;

const AWAY: Presence = Presence { has_desktop_session: true, screen_locked: true, display_asleep: false, idle_seconds: Some(900.0) };
const AT_DESK: Presence = Presence { has_desktop_session: true, screen_locked: false, display_asleep: false, idle_seconds: Some(2.0) };
const IDLE: Presence = Presence { has_desktop_session: true, screen_locked: false, display_asleep: false, idle_seconds: Some(300.0) };

/// A machine whose listeners and presence the test controls.
struct FakeMachine {
    listeners: Mutex<HashMap<u16, Listener>>,
    presence: Mutex<Presence>,
}

impl FakeMachine {
    fn listen(&self, port: u16, pid: u32) {
        let listener = Listener {
            identity: ListenerIdentity { pid, started_at: 1 },
            command: "fakecli auth login --secret-flag".into(),
            on_ipv4: true,
            on_ipv6: false,
        };
        self.listeners.lock().unwrap().insert(port, listener);
    }

    fn stop_listening(&self, port: u16) {
        self.listeners.lock().unwrap().remove(&port);
    }
}

impl Machine for FakeMachine {
    fn listener_on(&self, port: u16) -> Option<Listener> {
        self.listeners.lock().unwrap().get(&port).cloned()
    }

    fn presence(&self) -> Presence {
        *self.presence.lock().unwrap()
    }
}

/// Stands in for a CLI waiting for its login: a real loopback listener that records
/// every request it gets.
struct FakeCli {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    connections: Arc<AtomicUsize>,
}

impl FakeCli {
    /// `answer` maps a request target to a full HTTP response.
    async fn start(answer: impl Fn(&str) -> String + Send + Sync + 'static) -> Self {
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = socket.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(AtomicUsize::new(0));
        let (seen, count) = (requests.clone(), connections.clone());
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = socket.accept().await else { return };
                count.fetch_add(1, Ordering::SeqCst);
                let mut head = Vec::new();
                let mut chunk = [0u8; 1024];
                while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                    match stream.read(&mut chunk).await {
                        Ok(read) if read > 0 => head.extend_from_slice(&chunk[..read]),
                        _ => break,
                    }
                }
                let head = String::from_utf8_lossy(&head).into_owned();
                let target = head.split(' ').nth(1).unwrap_or("").to_owned();
                seen.lock().unwrap().push(head);
                let _ = stream.write_all(answer(&target).as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        Self { port, requests, connections }
    }

    async fn ok() -> Self {
        Self::start(|_| "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".into()).await
    }

    fn authorize_url(&self, state: &str) -> String {
        format!("https://id.example/authorize?client_id=x&response_type=code&redirect_uri=http%3A%2F%2F127.0.0.1%3A{}%2Fcb&state={state}", self.port)
    }

    fn callback(&self, state: &str) -> String {
        format!("http://127.0.0.1:{}/cb?code=THE-SECRET-CODE&state={state}", self.port)
    }

    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

struct Harness {
    paths: Paths,
    machine: Arc<FakeMachine>,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.paths.directory);
    }
}

fn scratch_directory() -> PathBuf {
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).unwrap();
    let name: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let preferred = std::env::temp_dir().join(format!("fl-{name}"));
    // A Unix socket path is limited to about a hundred bytes. Windows has no socket file.
    if cfg!(windows) || preferred.as_os_str().len() < 80 { preferred } else { PathBuf::from(format!("/tmp/fl-{name}")) }
}

/// Starts a relay and a daemon that pairs through it. Returns the daemon's files.
async fn start_daemon(machine: Arc<dyn Machine>) -> Paths {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(serve_with(listener, Arc::new(NoPush), Duration::from_secs(600)));
    let paths = Paths::in_directory(scratch_directory()).unwrap();
    std::fs::write(&paths.config, format!(r#"{{"policy":"auto","relay":"{relay}"}}"#)).unwrap();
    let daemon = Daemon::bind_with(paths.clone(), machine, Duration::from_millis(40)).await.unwrap();
    tokio::spawn(daemon.run());
    paths
}

async fn start(presence: Presence) -> Harness {
    let machine = Arc::new(FakeMachine { listeners: Mutex::new(HashMap::new()), presence: Mutex::new(presence) });
    Harness { paths: start_daemon(machine.clone()).await, machine }
}

/// The simulated phone, paired with the daemon under test.
struct Phone {
    sim: SimPhone,
}

impl Phone {
    async fn pair(paths: &Paths) -> Self {
        let mut pairing = Client::connect(paths).await;
        pairing.send(&Request::Pair { tunnel: false }).await;
        let Event::PairingCode { code, .. } = pairing.next().await else { panic!("no pairing code") };
        let sim = SimPhone::pair(&code, "Test phone").await.unwrap();
        assert_eq!(pairing.next().await, Event::Paired { phone: "Test phone".into() });
        Self { sim }
    }

    async fn next(&mut self) -> PhoneEvent {
        timeout(Duration::from_secs(5), self.sim.next())
            .await
            .expect("the phone hears something within five seconds")
            .expect("the relay link stays up")
    }

    async fn hears_nothing(&mut self) {
        assert!(timeout(Duration::from_millis(150), self.sim.next()).await.is_err(), "the phone heard something unexpected");
    }

    /// Sends a callback without the phone's own check, as a misbehaving phone could.
    async fn callback(&mut self, attempt: &str, url: &str) {
        self.sim.callback_unchecked(attempt, url).await.unwrap();
    }

    async fn deny(&mut self, attempt: &str) {
        self.sim.deny(attempt).await.unwrap();
    }
}

struct Client {
    lines: Lines<BufReader<ReadHalf<AsyncClient>>>,
    writer: WriteHalf<AsyncClient>,
}

impl Client {
    /// Over the daemon's own way in: a Unix socket, or a named pipe on Windows.
    async fn connect(paths: &Paths) -> Self {
        let (reader, writer) = tokio::io::split(farloop::local::connect_async(paths).await.unwrap());
        Self { lines: BufReader::new(reader).lines(), writer }
    }

    async fn send(&mut self, request: &Request) {
        let line = serde_json::to_string(request).unwrap() + "\n";
        self.writer.write_all(line.as_bytes()).await.unwrap();
    }

    async fn next(&mut self) -> Event {
        let line = timeout(Duration::from_secs(5), self.lines.next_line())
            .await
            .expect("an event within five seconds")
            .unwrap()
            .expect("the connection stays open");
        serde_json::from_str(&line).unwrap()
    }
}

async fn open(paths: &Paths, url: &str) -> Event {
    let mut client = Client::connect(paths).await;
    client.send(&Request::Open { url: url.into(), route: None, wait: false }).await;
    client.next().await
}

/// Events from the daemon's socket and from the phone both name an attempt and a result.
trait Reported: std::fmt::Debug {
    fn attempt(&self) -> Option<String>;
    fn result(&self) -> Option<ResultName>;
}

impl Reported for Event {
    fn attempt(&self) -> Option<String> {
        match self {
            Event::Outcome { attempt, .. } => Some(attempt.clone()),
            Event::Decision { attempt, .. } => attempt.clone(),
            _ => None,
        }
    }

    fn result(&self) -> Option<ResultName> {
        match self {
            Event::Outcome { result, .. } => Some(*result),
            _ => None,
        }
    }
}

impl Reported for PhoneEvent {
    fn attempt(&self) -> Option<String> {
        match self {
            PhoneEvent::Request { attempt, .. }
            | PhoneEvent::Code { attempt, .. }
            | PhoneEvent::Refused { attempt, .. }
            | PhoneEvent::Introduction { attempt, .. }
            | PhoneEvent::Outcome { attempt, .. } => Some(attempt.clone()),
            PhoneEvent::Paired { .. } | PhoneEvent::PairingFailed { .. } => None,
        }
    }

    fn result(&self) -> Option<ResultName> {
        match self {
            PhoneEvent::Outcome { result, .. } => Some(*result),
            _ => None,
        }
    }
}

fn attempt_of(event: &impl Reported) -> String {
    event.attempt().unwrap_or_else(|| panic!("no attempt in {event:?}"))
}

fn result_of(event: &impl Reported) -> ResultName {
    event.result().unwrap_or_else(|| panic!("not an outcome: {event:?}"))
}

#[tokio::test]
async fn a_login_goes_to_the_phone_and_its_callback_is_replayed_exactly_once() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;

    let decision = open(&harness.paths, &cli.authorize_url("S1")).await;
    assert!(matches!(&decision, Event::Decision { route: RouteName::Phone, sign_in_host: Some(host), .. } if host == "id.example"), "{decision:?}");

    let request = phone.next().await;
    let PhoneEvent::Request { attempt, sign_in_host, cli: command, computer, .. } = &request else { panic!("{request:?}") };
    assert!(!computer.is_empty());
    assert_eq!(phone.sim.sign_in(attempt).unwrap().authorize_url, cli.authorize_url("S1"));
    assert_eq!(sign_in_host, "id.example");
    assert_eq!(command, "fakecli auth login --secret-flag");
    assert_eq!(cli.connections(), 0, "seeing a login start must not touch its listener");

    phone.callback(&attempt.clone(), &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);

    let requests = cli.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("GET /cb?code=THE-SECRET-CODE&state=S1 HTTP/1.1\r\n"), "{}", requests[0]);
    assert!(requests[0].contains(&format!("\r\nHost: 127.0.0.1:{}\r\n", cli.port)), "{}", requests[0]);
    assert!(!requests[0].to_lowercase().contains("cookie"));

    // The same callback again never reaches the listener.
    // The session ended with the attempt: the phone has nothing left to send a callback in.
    assert!(phone.sim.callback_unchecked(&attempt.clone(), &cli.callback("S1")).await.is_err());
    assert_eq!(cli.connections(), 1);
}

#[tokio::test]
async fn a_callback_with_the_wrong_state_never_reaches_the_cli() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    open(&harness.paths, &cli.authorize_url("S1")).await;
    let attempt = attempt_of(&phone.next().await);

    for wrong in [
        cli.callback("WRONG"),
        cli.callback("S1").replace("/cb?", "/cancel?"),
        cli.callback("S1").replace("127.0.0.1", "localhost"),
        cli.callback("S1").replace(&cli.port.to_string(), "1455"),
        format!("{}&state=S1", cli.callback("S1")),
        format!("http://evil.example/cb?code=x&state=S1&r=http://127.0.0.1:{}/cb", cli.port),
        format!("{}\r\nX-Injected: 1", cli.callback("S1")),
        String::new(),
    ] {
        phone.callback(&attempt.clone(), &wrong.clone()).await;
        assert!(matches!(phone.next().await, PhoneEvent::Refused { is_final: false, .. }), "{wrong:?}");
    }
    assert_eq!(cli.connections(), 0);

    // The right one still works afterwards: stray requests cannot burn the login.
    phone.callback(&attempt, &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);
    assert_eq!(cli.connections(), 1);
}

#[tokio::test]
async fn a_callback_cannot_be_replayed_into_another_login() {
    let harness = start(AWAY).await;
    let (first, second) = (FakeCli::ok().await, FakeCli::ok().await);
    harness.machine.listen(first.port, 100);
    harness.machine.listen(second.port, 200);
    let mut phone = Phone::pair(&harness.paths).await;
    open(&harness.paths, &first.authorize_url("S1")).await;
    let first_attempt = attempt_of(&phone.next().await);
    open(&harness.paths, &second.authorize_url("S2")).await;
    let second_attempt = attempt_of(&phone.next().await);

    phone.callback(&second_attempt.clone(), &first.callback("S1")).await;
    assert!(matches!(phone.next().await, PhoneEvent::Refused { is_final: false, .. }));
    phone.callback(&first_attempt, &second.callback("S2")).await;
    assert!(matches!(phone.next().await, PhoneEvent::Refused { is_final: false, .. }));
    assert_eq!(first.connections() + second.connections(), 0);
}

#[tokio::test]
async fn a_login_nobody_is_listening_for_stays_on_the_computer() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    // A real socket listens, but the machine reports no process of this user on the port.
    let mut phone = Phone::pair(&harness.paths).await;

    let decision = open(&harness.paths, &cli.authorize_url("S1")).await;
    assert!(matches!(&decision, Event::Decision { route: RouteName::Local, attempt: None, .. }), "{decision:?}");
    phone.hears_nothing().await;
    assert_eq!(cli.connections(), 0);
}

#[tokio::test]
async fn ordinary_links_stay_on_the_computer() {
    let harness = start(AWAY).await;
    let mut phone = Phone::pair(&harness.paths).await;
    for url in [
        "https://example.com/",
        "https://example.com/?redirect_uri=https://example.com/cb&state=1&response_type=code",
        "http://localhost:3000/",
        "not a url",
    ] {
        let decision = open(&harness.paths, url).await;
        assert!(matches!(&decision, Event::Decision { route: RouteName::Local, attempt: None, .. }), "{url}: {decision:?}");
    }
    phone.hears_nothing().await;
}

#[tokio::test]
async fn nothing_is_replayed_once_another_process_holds_the_port() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    let mut waiter = Client::connect(&harness.paths).await;
    waiter.send(&Request::Open { url: cli.authorize_url("S1"), route: None, wait: true }).await;
    waiter.next().await;
    let attempt = attempt_of(&phone.next().await);

    // The CLI exits and something else takes its port.
    harness.machine.listen(cli.port, 999);
    phone.callback(&attempt, &cli.callback("S1")).await;

    // The callback is refused, or the daemon noticed the change first and ended the
    // attempt before the callback arrived. Either way the attempt ends as "listener gone".
    let mut heard = phone.next().await;
    if matches!(heard, PhoneEvent::Refused { is_final: true, .. }) {
        heard = phone.next().await;
    }
    assert_eq!(result_of(&heard), ResultName::ListenerGone);
    assert_eq!(result_of(&waiter.next().await), ResultName::ListenerGone);
    assert_eq!(cli.connections(), 0);
}

#[tokio::test]
async fn the_attempt_ends_when_the_cli_stops_listening() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    open(&harness.paths, &cli.authorize_url("S1")).await;
    let attempt = attempt_of(&phone.next().await);

    harness.machine.stop_listening(cli.port);
    assert_eq!(result_of(&phone.next().await), ResultName::ListenerGone);

    // A callback arriving afterwards is refused, even if a listener is back.
    harness.machine.listen(cli.port, 100);
    // The session ended with the attempt: the phone has nothing left to send a callback in.
    assert!(phone.sim.callback_unchecked(&attempt, &cli.callback("S1")).await.is_err());
    assert_eq!(cli.connections(), 0);
}

#[tokio::test]
async fn a_codex_style_success_redirect_is_fetched_by_path_only() {
    let harness = start(AWAY).await;
    // Codex answers the callback with a redirect to its own success page, with an ID
    // token in the query, and only exits once that page is fetched.
    let own_port = Arc::new(AtomicU16::new(0));
    let port_in_answer = own_port.clone();
    let cli = FakeCli::start(move |target| {
        if target.starts_with("/cb?") {
            let port = port_in_answer.load(Ordering::SeqCst);
            format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/success?id_token=TOKEN.IN.URL&needs_setup=false\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        } else {
            "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
        }
    })
    .await;
    own_port.store(cli.port, Ordering::SeqCst);
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    open(&harness.paths, &cli.authorize_url("S1")).await;
    let attempt = attempt_of(&phone.next().await);

    phone.callback(&attempt, &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);

    let requests = cli.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(requests[0].starts_with("GET /cb?code=THE-SECRET-CODE&state=S1 HTTP/1.1"));
    assert!(requests[1].starts_with("GET /success HTTP/1.1\r\n"), "{}", requests[1]);
    assert!(!requests.concat().contains("TOKEN.IN.URL"), "a token from the listener's redirect was sent on");
}

#[tokio::test]
async fn a_relative_redirect_is_fetched_by_path_only() {
    let harness = start(AWAY).await;
    let cli = FakeCli::start(|target| {
        if target.starts_with("/cb?") {
            "HTTP/1.1 302 Found\r\nLocation: /success?id_token=TOKEN.IN.URL&needs_setup=false\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .into()
        } else {
            "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
        }
    })
    .await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    open(&harness.paths, &cli.authorize_url("S1")).await;
    let attempt = attempt_of(&phone.next().await);

    phone.callback(&attempt, &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);

    let requests = cli.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(requests[1].starts_with("GET /success HTTP/1.1\r\n"), "{}", requests[1]);
    assert!(!requests.concat().contains("TOKEN.IN.URL"), "a token from the listener's redirect was sent on");
}

#[tokio::test]
async fn a_redirect_to_anywhere_else_is_not_followed() {
    let harness = start(AWAY).await;
    let elsewhere = FakeCli::ok().await;
    let other_port = elsewhere.port;
    let cli = FakeCli::start(move |_| {
        format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{other_port}/success\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
    })
    .await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    open(&harness.paths, &cli.authorize_url("S1")).await;
    let attempt = attempt_of(&phone.next().await);

    phone.callback(&attempt, &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);
    assert_eq!(cli.connections(), 1);
    assert_eq!(elsewhere.connections(), 0);
}

#[tokio::test]
async fn an_error_from_the_cli_is_reported_and_not_retried() {
    let harness = start(AWAY).await;
    let cli = FakeCli::start(|_| "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()).await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    open(&harness.paths, &cli.authorize_url("S1")).await;
    let attempt = attempt_of(&phone.next().await);

    phone.callback(&attempt.clone(), &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Rejected);
    // The session ended with the attempt: the phone has nothing left to send a callback in.
    assert!(phone.sim.callback_unchecked(&attempt, &cli.callback("S1")).await.is_err());
    assert_eq!(cli.connections(), 1);
}

#[tokio::test]
async fn a_listener_that_hangs_up_is_a_failure_and_not_retried() {
    let harness = start(AWAY).await;
    let cli = FakeCli::start(|_| String::new()).await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    open(&harness.paths, &cli.authorize_url("S1")).await;
    let attempt = attempt_of(&phone.next().await);

    phone.callback(&attempt, &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Failed);
    assert_eq!(cli.connections(), 1);
}

#[tokio::test]
async fn presence_decides_who_signs_in() {
    for (presence, forced, expected) in [
        (AT_DESK, None, RouteName::Local),
        (AWAY, None, RouteName::Phone),
        (IDLE, None, RouteName::Both),
        (AT_DESK, Some(PolicyName::Phone), RouteName::Phone),
        (AWAY, Some(PolicyName::Local), RouteName::Local),
    ] {
        let harness = start(presence).await;
        let cli = FakeCli::ok().await;
        harness.machine.listen(cli.port, 100);
        let mut phone = Phone::pair(&harness.paths).await;
        let mut client = Client::connect(&harness.paths).await;
        client.send(&Request::Open { url: cli.authorize_url("S1"), route: forced, wait: false }).await;

        let decision = client.next().await;
        assert!(matches!(&decision, Event::Decision { route, .. } if *route == expected), "{presence:?} {forced:?}: {decision:?}");
        if expected == RouteName::Local {
            phone.hears_nothing().await;
        } else {
            assert!(matches!(phone.next().await, PhoneEvent::Request { .. }));
        }
    }
}

#[tokio::test]
async fn the_configured_policy_is_used_and_kept() {
    let harness = start(AT_DESK).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let _phone = Phone::pair(&harness.paths).await;

    let mut settings = Client::connect(&harness.paths).await;
    settings
        .send(&Request::Set {
            policy: Some(PolicyName::Phone),
            browser: Some("com.example.Browser".into()),
            relay: None,
            tunnel_command: None,
            tunnel_address: None,
            tunnel_port: None,
        })
        .await;
    assert_eq!(settings.next().await, Event::Done);

    let decision = open(&harness.paths, &cli.authorize_url("S1")).await;
    assert!(matches!(&decision, Event::Decision { route: RouteName::Phone, browser: Some(app), .. } if app == "com.example.Browser"), "{decision:?}");
    let saved = std::fs::read_to_string(&harness.paths.config).unwrap();
    assert!(saved.contains("\"phone\"") && saved.contains("com.example.Browser"), "{saved}");
}

#[tokio::test]
async fn without_a_phone_everything_stays_on_the_computer() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);

    let decision = open(&harness.paths, &cli.authorize_url("S1")).await;
    assert!(matches!(&decision, Event::Decision { route: RouteName::Local, attempt: None, .. }), "{decision:?}");
}

#[tokio::test]
async fn denying_on_the_phone_ends_the_attempt() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    let mut waiter = Client::connect(&harness.paths).await;
    waiter.send(&Request::Open { url: cli.authorize_url("S1"), route: None, wait: true }).await;
    waiter.next().await;
    let attempt = attempt_of(&phone.next().await);

    phone.deny(&attempt.clone()).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Denied);
    assert_eq!(result_of(&waiter.next().await), ResultName::Denied);

    // The session ended with the attempt: the phone has nothing left to send a callback in.
    assert!(phone.sim.callback_unchecked(&attempt, &cli.callback("S1")).await.is_err());
    assert_eq!(cli.connections(), 0);
}

#[tokio::test]
async fn open_with_wait_reports_how_the_login_ended() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    let mut waiter = Client::connect(&harness.paths).await;
    waiter.send(&Request::Open { url: cli.authorize_url("S1"), route: None, wait: true }).await;
    let decision = waiter.next().await;
    let attempt = attempt_of(&phone.next().await);
    assert_eq!(attempt_of(&decision), attempt);

    phone.callback(&attempt.clone(), &cli.callback("S1")).await;
    let outcome = waiter.next().await;
    assert_eq!(result_of(&outcome), ResultName::Accepted);
    assert_eq!(attempt_of(&outcome), attempt);
}

#[tokio::test]
async fn the_same_login_handed_over_twice_is_one_request() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;

    let first = open(&harness.paths, &cli.authorize_url("S1")).await;
    let second = open(&harness.paths, &cli.authorize_url("S1")).await;
    assert_eq!(attempt_of(&first), attempt_of(&second));
    assert!(matches!(phone.next().await, PhoneEvent::Request { .. }));
    phone.hears_nothing().await;
}

#[tokio::test]
async fn nothing_secret_is_written_to_disk() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    open(&harness.paths, &cli.authorize_url("STATE-VALUE-123")).await;
    let attempt = attempt_of(&phone.next().await);
    phone.callback(&attempt.clone(), &cli.callback("WRONG-STATE-456")).await;
    phone.next().await;
    phone.callback(&attempt, &cli.callback("STATE-VALUE-123")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);

    let mut everything = String::new();
    for entry in std::fs::read_dir(&harness.paths.directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            everything.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap()));
        }
    }
    assert!(everything.contains("id.example"), "the log names the sign-in host: {everything}");
    assert!(everything.contains("fakecli"), "the log names the program: {everything}");
    for secret in ["STATE-VALUE-123", "WRONG-STATE-456", "THE-SECRET-CODE", "client_id", "redirect_uri", "--secret-flag", "/cb?"] {
        assert!(!everything.contains(secret), "{secret} was written to disk: {everything}");
    }
}

#[tokio::test]
async fn a_second_daemon_does_not_take_over_the_socket() {
    let harness = start(AWAY).await;
    let machine = Arc::new(FakeMachine { listeners: Mutex::new(HashMap::new()), presence: Mutex::new(AWAY) });
    let second = Daemon::bind_with(harness.paths.clone(), machine, Duration::from_millis(40)).await;
    assert_eq!(second.err().map(|error| error.kind()), Some(std::io::ErrorKind::AddrInUse));
}

#[cfg(unix)]
#[tokio::test]
async fn the_socket_and_its_directory_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let harness = start(AWAY).await;
    let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&harness.paths.directory), 0o700);
    assert_eq!(mode(&harness.paths.socket), 0o600);
    assert_eq!(mode(&harness.paths.log), 0o600);
    assert_eq!(mode(&harness.paths.identity), 0o600);
    let _phone = Phone::pair(&harness.paths).await;
    assert_eq!(mode(&harness.paths.pairing), 0o600);
}

/// The same on Windows, where "private" is a rule that names one account: the directory,
/// each file in it, and the pipe the daemon answers on.
#[cfg(windows)]
#[tokio::test]
async fn the_pipe_and_the_directory_are_private() {
    use farloop::win::security::{directory_is_private, user_sid, who_may_open};
    let harness = start(AWAY).await;
    let only_me = (vec![user_sid().unwrap().to_owned()], false);
    assert!(directory_is_private(&harness.paths.directory).unwrap());
    assert_eq!(who_may_open(&harness.paths.log).unwrap(), only_me);
    assert_eq!(who_may_open(&harness.paths.identity).unwrap(), only_me);
    let _phone = Phone::pair(&harness.paths).await;
    assert_eq!(who_may_open(&harness.paths.pairing).unwrap(), only_me);
    // The daemon is reached through a pipe named after this account and this directory.
    // There is no socket file, and a client only talks to a pipe its own account made.
    let pipe = harness.paths.socket.to_string_lossy().into_owned();
    assert!(pipe.starts_with(&format!(r"\\.\pipe\farloop-{}-", user_sid().unwrap())), "{pipe}");
    assert!(!harness.paths.directory.join("daemon.sock").exists());
    assert!(matches!(status(&harness.paths).await, Event::Status { .. }));
}

/// The whole path with nothing faked on the machine side: the OS is asked who listens.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[tokio::test]
async fn the_real_machine_finds_this_test_as_the_listener() {
    let paths = start_daemon(Arc::new(ThisMachine)).await;
    let cli = FakeCli::ok().await;
    let mut phone = Phone::pair(&paths).await;

    let mut client = Client::connect(&paths).await;
    client.send(&Request::Open { url: cli.authorize_url("S1"), route: Some(PolicyName::Phone), wait: false }).await;
    assert!(matches!(client.next().await, Event::Decision { route: RouteName::Phone, .. }));
    let request = phone.next().await;
    let PhoneEvent::Request { attempt, cli: command, .. } = &request else { panic!("{request:?}") };
    assert!(!command.is_empty());

    phone.callback(&attempt.clone(), &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);
    assert_eq!(cli.connections(), 1);

    // A port nobody listens on is not a login, whatever the URL says.
    let closed_port = {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        socket.local_addr().unwrap().port()
    };
    let url = format!("https://id.example/authorize?response_type=code&redirect_uri=http://127.0.0.1:{closed_port}/cb&state=S2");
    let mut client = Client::connect(&paths).await;
    client.send(&Request::Open { url, route: Some(PolicyName::Phone), wait: false }).await;
    assert!(matches!(client.next().await, Event::Decision { route: RouteName::Local, attempt: None, .. }));
    let _ = std::fs::remove_dir_all(&paths.directory);
}

#[tokio::test]
async fn a_phone_cannot_send_for_a_login_it_was_never_told_about() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    assert!(phone.sim.callback_unchecked("0123456789abcdef0123456789abcdef", &cli.callback("S1")).await.is_err());
    phone.hears_nothing().await;
    assert_eq!(cli.connections(), 0);
}

#[tokio::test]
async fn junk_left_in_the_computers_mailbox_changes_nothing() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    open(&harness.paths, &cli.authorize_url("S1")).await;
    let attempt = attempt_of(&phone.next().await);

    // Someone who learned the mailbox's ID, the relay for one, can leave envelopes in it.
    // Without the phone's key they open nothing.
    let session = farloop_core::SessionId::parse(&attempt).unwrap();
    let mailbox = phone.sim.pairing().to_computer(&session);
    let (stranger, _collected) = RelayLink::start(phone.sim.pairing().relay.clone());
    let mut forged = vec![5u8];
    forged.extend_from_slice(&session.0);
    forged.extend_from_slice(&[0u8; 8]);
    forged.extend_from_slice(&[7u8; 2064]);
    for junk in [vec![1, 2, 3], forged, cli.callback("S1").into_bytes()] {
        stranger.post(&mailbox, junk, false);
    }
    phone.hears_nothing().await;
    assert_eq!(cli.connections(), 0);

    phone.callback(&attempt, &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);
    assert_eq!(cli.connections(), 1);
}

#[tokio::test]
async fn a_pairing_code_works_once_and_only_for_who_has_it() {
    let harness = start(AWAY).await;
    let mut pairing = Client::connect(&harness.paths).await;
    pairing.send(&Request::Pair { tunnel: false }).await;
    let Event::PairingCode { code, expires_in_seconds, .. } = pairing.next().await else { panic!("no pairing code") };
    assert_eq!(expires_in_seconds, 120);

    // The right relay and the right computer's key, but not the code's secret.
    let guessed = {
        let secret_at = code.find("&s=").unwrap() + 3;
        format!("{}{}{}", &code[..secret_at], "0".repeat(64), &code[secret_at + 64..])
    };
    assert!(SimPhone::pair_within(&guessed, "Stranger", Duration::from_millis(300)).await.is_err());

    let phone = SimPhone::pair(&code, "Real phone").await.unwrap();
    assert_eq!(pairing.next().await, Event::Paired { phone: "Real phone".into() });
    assert!(!phone.computer().is_empty());
    // The code is used up.
    assert!(SimPhone::pair_within(&code, "Second phone", Duration::from_millis(300)).await.is_err());

    let mut status = Client::connect(&harness.paths).await;
    status.send(&Request::Status).await;
    assert!(matches!(status.next().await, Event::Status { phone: Some(name), .. } if name == "Real phone"));
}

#[tokio::test]
async fn after_unpairing_logins_stay_on_the_computer() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    let mut client = Client::connect(&harness.paths).await;
    client.send(&Request::Unpair).await;
    assert_eq!(client.next().await, Event::Done);

    let decision = open(&harness.paths, &cli.authorize_url("S1")).await;
    assert!(matches!(&decision, Event::Decision { route: RouteName::Local, attempt: None, .. }), "{decision:?}");
    phone.hears_nothing().await;
    assert!(!harness.paths.pairing.exists());
}

#[tokio::test]
async fn the_pairing_survives_a_restart_of_the_daemon() {
    let harness = start(AWAY).await;
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    let mut phone = Phone::pair(&harness.paths).await;
    let mut client = Client::connect(&harness.paths).await;
    client.send(&Request::Stop).await;
    client.next().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    // A pipe's name is free a moment after its last handle is let go, not at once.
    while cfg!(windows) && farloop::local::is_bound(&harness.paths) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let daemon = Daemon::bind_with(harness.paths.clone(), harness.machine.clone(), Duration::from_millis(40)).await.unwrap();
    tokio::spawn(daemon.run());
    open(&harness.paths, &cli.authorize_url("S1")).await;
    let attempt = attempt_of(&phone.next().await);
    phone.callback(&attempt, &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);
}

/// The system's shell, told to run one line: `sh -c` on Unix, `cmd /d /c` on Windows.
#[cfg(unix)]
const SHELL: [&str; 2] = ["sh", "-c"];
#[cfg(windows)]
const SHELL: [&str; 3] = ["cmd", "/d", "/c"];
/// How the shell ends a line it prints.
const LINE_END: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// `farloop run`, the real binary, around a command that prints a device code.
fn run_printing_a_code(paths: &Paths, then: &str) -> std::process::Child {
    #[cfg(unix)]
    let script = format!(
        "echo '! First copy your one-time code: 1A2B-3C4D'; echo 'Open this URL to continue in your web browser: https://github.com/login/device' >&2; {then}"
    );
    // The same in the Windows shell, which has no `sleep`: `ping` waits a second between tries.
    #[cfg(windows)]
    let script = format!(
        "echo ! First copy your one-time code: 1A2B-3C4D& 1>&2 echo Open this URL to continue in your web browser: https://github.com/login/device& {}",
        match then {
            "sleep 1.5" => "ping -n 3 127.0.0.1 >nul",
            "sleep 30" => "ping -n 31 127.0.0.1 >nul",
            "sleep 0.5; exit 3" => "ping -n 2 127.0.0.1 >nul& exit 3",
            "true" => "rem",
            other => panic!("no Windows form of: {other}"),
        }
    );
    std::process::Command::new(env!("CARGO_BIN_EXE_farloop"))
        .args(["run", "--"])
        .args(SHELL)
        .arg(&script)
        .env("FARLOOP_HOME", &paths.directory)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap()
}

#[tokio::test]
async fn a_device_code_a_command_prints_is_shown_on_the_phone() {
    let harness = start(AWAY).await;
    let mut phone = Phone::pair(&harness.paths).await;
    let command = run_printing_a_code(&harness.paths, "sleep 1.5");

    let shown = phone.next().await;
    let PhoneEvent::Code { attempt, host, user_code, verification_url, cli, .. } = &shown else { panic!("{shown:?}") };
    assert_eq!((host.as_str(), user_code.as_str(), verification_url.as_str()), ("github.com", "1A2B-3C4D", "https://github.com/login/device"));
    assert!(cli.starts_with(&SHELL.join(" ")), "{cli}");

    // The CLI finishes by itself once the person has entered the code; the command's exit says so.
    let outcome = phone.next().await;
    assert_eq!(result_of(&outcome), ResultName::Accepted);
    assert_eq!(attempt_of(&outcome), *attempt);
    let output = tokio::task::spawn_blocking(move || command.wait_with_output().unwrap()).await.unwrap();
    assert!(output.status.success());
    // The command's own output passes through untouched.
    assert_eq!(String::from_utf8_lossy(&output.stdout), format!("! First copy your one-time code: 1A2B-3C4D{LINE_END}"));
    assert!(String::from_utf8_lossy(&output.stderr).contains(&format!("https://github.com/login/device{LINE_END}")));
}

#[tokio::test]
async fn denying_a_device_code_stops_the_command() {
    let harness = start(AWAY).await;
    let mut phone = Phone::pair(&harness.paths).await;
    let command = run_printing_a_code(&harness.paths, "sleep 30");
    let attempt = attempt_of(&phone.next().await);

    phone.deny(&attempt).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Denied);
    let output = timeout(Duration::from_secs(5), tokio::task::spawn_blocking(move || command.wait_with_output().unwrap()))
        .await
        .expect("the command was stopped")
        .unwrap();
    assert!(!output.status.success());
}

#[tokio::test]
async fn a_failing_command_is_reported_and_ordinary_output_sends_nothing() {
    let harness = start(AWAY).await;
    let mut phone = Phone::pair(&harness.paths).await;
    let command = run_printing_a_code(&harness.paths, "sleep 0.5; exit 3");
    phone.next().await;
    assert_eq!(result_of(&phone.next().await), ResultName::Failed);
    assert_eq!(tokio::task::spawn_blocking(move || command.wait_with_output().unwrap()).await.unwrap().status.code(), Some(3));

    let quiet = std::process::Command::new(env!("CARGO_BIN_EXE_farloop"))
        .args(["run", "--"])
        .args(SHELL)
        .arg(if cfg!(windows) { "echo exit code 0, see https://example.com/docs" } else { "echo 'exit code 0, see https://example.com/docs'" })
        .env("FARLOOP_HOME", &harness.paths.directory)
        .output()
        .unwrap();
    assert!(quiet.status.success());
    phone.hears_nothing().await;
}

#[tokio::test]
async fn at_the_computer_a_device_code_stays_in_the_terminal() {
    let harness = start(AT_DESK).await;
    let mut phone = Phone::pair(&harness.paths).await;
    let command = run_printing_a_code(&harness.paths, "true");
    assert!(tokio::task::spawn_blocking(move || command.wait_with_output().unwrap()).await.unwrap().status.success());
    phone.hears_nothing().await;
}

// MARK: The computer as its own relay, behind a tunnel

/// Settings for a tunnel that needs no tunnel program: the "public" address is the relay's
/// own loopback port. Everything but the tunnel program itself runs as it would for real.
const LOOPBACK_TUNNEL: &str = r#"{"policy":"phone","tunnel":{"on":true,"command":"none","address":"ws://127.0.0.1:{port}/v1"}}"#;

async fn start_with_settings(settings: &str) -> Harness {
    let machine = Arc::new(FakeMachine { listeners: Mutex::new(HashMap::new()), presence: Mutex::new(AWAY) });
    let paths = Paths::in_directory(scratch_directory()).unwrap();
    std::fs::write(&paths.config, settings).unwrap();
    let daemon = Daemon::bind_with(paths.clone(), machine.clone(), Duration::from_millis(40)).await.unwrap();
    tokio::spawn(daemon.run());
    Harness { paths, machine }
}

/// Asks for a pairing code through the tunnel. Returns the connection that is told how
/// pairing ends, the code, and the address the phone is sent to.
async fn tunnel_code(paths: &Paths) -> (Client, String, String) {
    let mut pairing = Client::connect(paths).await;
    pairing.send(&Request::Pair { tunnel: false }).await;
    assert!(matches!(pairing.next().await, Event::Preparing { .. }), "the wait for the tunnel is announced");
    let Event::PairingCode { code, relay, hosted, .. } = pairing.next().await else { panic!("no pairing code") };
    assert!(hosted);
    (pairing, code, relay)
}

async fn pair_through_tunnel(paths: &Paths) -> (Phone, String) {
    let (mut pairing, code, relay) = tunnel_code(paths).await;
    let sim = SimPhone::pair(&code, "Test phone").await.unwrap();
    assert_eq!(pairing.next().await, Event::Paired { phone: "Test phone".into() });
    (Phone { sim }, relay)
}

async fn status(paths: &Paths) -> Event {
    let mut client = Client::connect(paths).await;
    client.send(&Request::Status).await;
    client.next().await
}

async fn open_and_wait(paths: &Paths, url: String) -> Client {
    let mut client = Client::connect(paths).await;
    client.send(&Request::Open { url, route: None, wait: true }).await;
    client
}

#[tokio::test]
async fn a_phone_pairs_and_signs_in_through_the_computers_own_relay() {
    let harness = start_with_settings(LOOPBACK_TUNNEL).await;
    let (mut pairing, code, relay) = tunnel_code(&harness.paths).await;
    // The code names the tunnel's address and says the computer is its own relay.
    assert!(relay.starts_with("ws://127.0.0.1:") && relay.ends_with("/v1"), "{relay}");
    assert!(code.ends_with("&h=1"), "the phone is told");
    assert!(code.contains(&relay.replace(':', "%3A").replace('/', "%2F")));

    let mut phone = Phone { sim: SimPhone::pair(&code, "Test phone").await.unwrap() };
    assert_eq!(pairing.next().await, Event::Paired { phone: "Test phone".into() });
    let Event::Status { tunnel: Some(tunnel), phone_problem, relay: no_relay, .. } = status(&harness.paths).await else { panic!("no status") };
    assert_eq!((tunnel.state.as_str(), tunnel.address.as_deref(), phone_problem, no_relay), ("up", Some(relay.as_str()), None, None));

    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 4242);
    let mut login = open_and_wait(&harness.paths, cli.authorize_url("S1")).await;
    assert!(matches!(login.next().await, Event::Decision { route: RouteName::Phone, .. }));
    let PhoneEvent::Request { attempt, .. } = phone.next().await else { panic!("no request on the phone") };
    phone.callback(&attempt, &cli.callback("S1")).await;
    assert!(matches!(login.next().await, Event::Outcome { result: ResultName::Accepted, .. }));
    assert_eq!(cli.connections(), 1);
}

#[tokio::test]
async fn the_relay_on_the_computer_serves_only_its_own_pairing() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    let harness = start_with_settings(LOOPBACK_TUNNEL).await;
    let (_phone, relay) = pair_through_tunnel(&harness.paths).await;

    // Someone who finds the address can leave nothing there and wait for nothing.
    let (mut stranger, _) = tokio_tungstenite::connect_async(&relay).await.unwrap();
    let mailbox = "ab".repeat(32);
    for request in [format!(r#"{{"op":"post","mailbox":"{mailbox}","data":"c0ffee"}}"#), format!(r#"{{"op":"subscribe","token":"{mailbox}"}}"#)] {
        stranger.send(Message::Text(request.into())).await.unwrap();
        let answer = timeout(Duration::from_secs(5), stranger.next()).await.unwrap().unwrap().unwrap();
        assert_eq!(answer.to_text().unwrap(), r#"{"event":"error","message":"not a mailbox this relay serves"}"#);
    }
}

#[tokio::test]
async fn after_the_tunnels_address_changes_logins_stay_on_the_computer_until_the_phone_pairs_again() {
    let harness = start_with_settings(LOOPBACK_TUNNEL).await;
    let (old_phone, old_address) = pair_through_tunnel(&harness.paths).await;

    // The daemon restarts, as after a reboot. Its relay gets another port, which stands
    // for a quick tunnel coming back with another address.
    let mut stopping = Client::connect(&harness.paths).await;
    stopping.send(&Request::Stop).await;
    assert_eq!(stopping.next().await, Event::Done);
    while farloop::local::is_bound(&harness.paths) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    drop(old_phone);
    let daemon = Daemon::bind_with(harness.paths.clone(), harness.machine.clone(), Duration::from_millis(40)).await.unwrap();
    tokio::spawn(daemon.run());

    // The tunnel comes back by itself, because a phone is paired through it.
    let came_back = async {
        loop {
            if let Event::Status { tunnel: Some(tunnel), .. } = status(&harness.paths).await
                && tunnel.state == "up"
            {
                return tunnel.address.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let new_address = timeout(Duration::from_secs(5), came_back).await.expect("the tunnel comes back");
    assert_ne!(new_address, old_address);
    let Event::Status { phone_problem: Some(problem), phone: Some(_), .. } = status(&harness.paths).await else { panic!("no problem is reported") };
    assert!(problem.contains("new address") && problem.contains("farloop pair"), "{problem}");

    // The phone could not hear of a login now. Rather than wait ten minutes for nobody,
    // the login goes to the local browser, and the reason is given.
    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 4242);
    let mut login = open_and_wait(&harness.paths, cli.authorize_url("S1")).await;
    let Event::Decision { route: RouteName::Local, reason, .. } = login.next().await else { panic!("the login did not stay on the computer") };
    assert!(reason.contains("the phone cannot reach this computer"), "{reason}");

    // Scanning a new code is all it takes.
    let (mut phone, address) = pair_through_tunnel(&harness.paths).await;
    assert_eq!(address, new_address);
    assert!(matches!(status(&harness.paths).await, Event::Status { phone_problem: None, .. }));
    let mut login = open_and_wait(&harness.paths, cli.authorize_url("S2")).await;
    assert!(matches!(login.next().await, Event::Decision { route: RouteName::Phone, .. }));
    let PhoneEvent::Request { attempt, .. } = phone.next().await else { panic!("no request on the phone") };
    phone.callback(&attempt, &cli.callback("S2")).await;
    assert!(matches!(login.next().await, Event::Outcome { result: ResultName::Accepted, .. }));
}

/// Writes a shell script to stand in for a tunnel program.
#[cfg(unix)]
fn tunnel_program(directory: &std::path::Path, name: &str, body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    let path = directory.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path.to_str().unwrap().to_owned()
}

#[cfg(unix)]
fn alive(pid: i32) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

/// The same on Windows: a batch file. The path is given with forward slashes, which
/// Windows takes as well, because it is put into the settings file as it is.
#[cfg(windows)]
fn tunnel_program(directory: &std::path::Path, name: &str, body: &str) -> String {
    let path = directory.join(format!("{name}.cmd"));
    std::fs::write(&path, format!("@echo off\r\n{}\r\n", body.replace('\n', "\r\n"))).unwrap();
    path.to_str().unwrap().replace('\\', "/")
}

#[cfg(windows)]
fn alive(pid: i32) -> bool {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    // SAFETY: a handle is opened, asked once and closed.
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid as u32);
        if handle.is_null() {
            return false;
        }
        let handle = OwnedHandle::from_raw_handle(handle);
        WaitForSingleObject(handle.as_raw_handle(), 0) == WAIT_TIMEOUT
    }
}

/// A directory for a tunnel program and what it writes. The tunnel's command is cut at
/// spaces, so the path must have none in it.
fn tunnel_directory() -> PathBuf {
    let directory = scratch_directory();
    let spaceless = |path: &PathBuf| !path.to_string_lossy().contains(char::is_whitespace);
    let directory = if spaceless(&directory) { directory } else { PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(directory.file_name().unwrap()) };
    assert!(spaceless(&directory), "this test needs a temporary directory with no space in its path: {}", directory.display());
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

#[tokio::test]
async fn the_tunnel_program_runs_while_a_phone_is_paired_through_it_and_stops_after() {
    let directory = tunnel_directory();
    let pid_file = directory.join("pid");
    #[cfg(unix)]
    let program = tunnel_program(&directory, "tunnel", "echo $$ > \"$1\"\nexec sleep 600");
    // On Windows the batch file starts a second program, which notes its own number and
    // waits. That one must be stopped too, and it is the one the test watches.
    #[cfg(windows)]
    let program = {
        std::fs::write(directory.join("wait.ps1"), "Set-Content -Path $args[0] -Value $PID\r\nStart-Sleep -Seconds 600\r\n").unwrap();
        tunnel_program(&directory, "tunnel", "powershell -NoProfile -ExecutionPolicy Bypass -File \"%~dp0wait.ps1\" %1")
    };
    let settings = format!(
        r#"{{"policy":"phone","tunnel":{{"on":true,"command":"{program} {}","address":"ws://127.0.0.1:{{port}}/v1"}}}}"#,
        pid_file.to_string_lossy().replace('\\', "/")
    );
    let harness = start_with_settings(&settings).await;
    assert!(!pid_file.exists(), "nothing runs before a phone is paired");

    let (_phone, _) = pair_through_tunnel(&harness.paths).await;
    let started = async {
        loop {
            if let Some(pid) = std::fs::read_to_string(&pid_file).ok().and_then(|text| text.trim().parse::<i32>().ok()) {
                return pid;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    // The Windows stand-in is slower to start than a shell script.
    let pid = timeout(Duration::from_secs(if cfg!(windows) { 30 } else { 5 }), started).await.expect("the tunnel program is started");
    assert!(alive(pid));

    // Unpaired and with tunnel pairing switched off, nothing needs the tunnel any more.
    let mut client = Client::connect(&harness.paths).await;
    client.send(&Request::Unpair).await;
    assert_eq!(client.next().await, Event::Done);
    assert!(alive(pid), "tunnel pairing is still on: the next pairing finds the tunnel up");
    let mut client = Client::connect(&harness.paths).await;
    let off = Request::Set { policy: None, browser: None, relay: Some(String::new()), tunnel_command: None, tunnel_address: None, tunnel_port: None };
    client.send(&off).await;
    assert_eq!(client.next().await, Event::Done);
    let stopped = async {
        while alive(pid) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(5), stopped).await.expect("the tunnel program is stopped");
    assert!(matches!(status(&harness.paths).await, Event::Status { tunnel: None, .. }));
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test]
async fn a_tunnel_that_does_not_come_up_says_why_and_shows_no_code() {
    // The program is not there.
    let harness = start_with_settings(r#"{"tunnel":{"on":true,"command":"farloop-no-such-tunnel-program {port}"}}"#).await;
    let mut pairing = Client::connect(&harness.paths).await;
    pairing.send(&Request::Pair { tunnel: false }).await;
    assert!(matches!(pairing.next().await, Event::Preparing { .. }));
    let Event::Error { message } = pairing.next().await else { panic!("a code was shown") };
    assert_eq!(message, "the tunnel program farloop-no-such-tunnel-program was not found");

    // The program stops before it has an address. Its last words are passed on.
    let directory = tunnel_directory();
    #[cfg(unix)]
    let program = tunnel_program(&directory, "tunnel", "echo starting; echo 'failed to reach the edge: no network' >&2; exit 1");
    #[cfg(windows)]
    let program = tunnel_program(&directory, "tunnel", "echo starting\n1>&2 echo failed to reach the edge: no network\nexit /b 1");
    let harness = start_with_settings(&format!(r#"{{"tunnel":{{"on":true,"command":"{program} {{port}}"}}}}"#)).await;
    let mut pairing = Client::connect(&harness.paths).await;
    pairing.send(&Request::Pair { tunnel: false }).await;
    assert!(matches!(pairing.next().await, Event::Preparing { .. }));
    let Event::Error { message } = pairing.next().await else { panic!("a code was shown") };
    assert!(message.starts_with("the tunnel program stopped"), "{message}");
    let Event::Status { tunnel: Some(tunnel), phone: None, .. } = status(&harness.paths).await else { panic!("no status") };
    assert!(matches!(tunnel.state.as_str(), "failed" | "starting"), "{}", tunnel.state);
    let _ = std::fs::remove_dir_all(&directory);
}

#[tokio::test]
async fn pairing_can_switch_to_the_tunnel_in_one_step_and_settings_are_checked() {
    // The tunnel is set up and not switched on: pairing would go through a relay.
    let harness = start_with_settings(r#"{"tunnel":{"command":"none","address":"ws://127.0.0.1:{port}/v1"}}"#).await;
    let Event::Status { tunnel, .. } = status(&harness.paths).await else { panic!() };
    assert_eq!(tunnel, None);

    // `farloop pair --tunnel` turns it on and pairs.
    let mut pairing = Client::connect(&harness.paths).await;
    pairing.send(&Request::Pair { tunnel: true }).await;
    assert!(matches!(pairing.next().await, Event::Preparing { .. }));
    assert!(matches!(pairing.next().await, Event::PairingCode { hosted: true, .. }));
    let saved = std::fs::read_to_string(&harness.paths.config).unwrap();
    assert!(saved.contains(r#""on": true"#), "{saved}");

    // An address that is not one is refused, and nothing is saved.
    for (relay, address, port) in [(Some("http://relay.example.com"), None, None), (None, Some("ftp://x.example.com"), None), (None, None, Some("0"))]
    {
        let mut client = Client::connect(&harness.paths).await;
        let change = Request::Set {
            policy: None,
            browser: None,
            relay: relay.map(str::to_owned),
            tunnel_command: None,
            tunnel_address: address.map(str::to_owned),
            tunnel_port: port.map(str::to_owned),
        };
        client.send(&change).await;
        assert!(matches!(client.next().await, Event::Error { .. }), "{relay:?} {address:?} {port:?}");
    }
    assert_eq!(std::fs::read_to_string(&harness.paths.config).unwrap(), saved);
}

/// Opens a real Cloudflare quick tunnel and pairs through it. It needs `cloudflared` and
/// the internet, so it runs only when asked: `cargo test -p farloop -- --ignored`.
#[tokio::test]
#[ignore]
async fn a_real_cloudflare_tunnel_carries_a_pairing() {
    let harness = start_with_settings(r#"{"policy":"phone","tunnel":{"on":true}}"#).await;
    let mut pairing = Client::connect(&harness.paths).await;
    pairing.send(&Request::Pair { tunnel: false }).await;
    assert!(matches!(pairing.next().await, Event::Preparing { .. }));
    let line = timeout(Duration::from_secs(100), pairing.lines.next_line()).await.expect("the tunnel comes up").unwrap().unwrap();
    let Event::PairingCode { code, relay, hosted: true, .. } = serde_json::from_str(&line).unwrap() else { panic!("no code: {line}") };
    assert!(relay.starts_with("wss://") && relay.ends_with(".trycloudflare.com/v1"), "{relay}");

    let mut phone = Phone { sim: SimPhone::pair_within(&code, "Test phone", Duration::from_secs(40)).await.unwrap() };
    assert_eq!(pairing.next().await, Event::Paired { phone: "Test phone".into() });

    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 4242);
    let mut login = open_and_wait(&harness.paths, cli.authorize_url("S1")).await;
    assert!(matches!(login.next().await, Event::Decision { route: RouteName::Phone, .. }));
    let PhoneEvent::Request { attempt, .. } = timeout(Duration::from_secs(20), phone.sim.next()).await.unwrap().unwrap() else {
        panic!("no request")
    };
    phone.callback(&attempt, &cli.callback("S1")).await;
    let line = timeout(Duration::from_secs(20), login.lines.next_line()).await.unwrap().unwrap().unwrap();
    assert!(matches!(serde_json::from_str(&line).unwrap(), Event::Outcome { result: ResultName::Accepted, .. }), "{line}");
}

// MARK: Remote machines and setup keys

/// Everything in a daemon's directory, as one text.
fn written_to_disk(paths: &Paths) -> String {
    let mut everything = String::new();
    for entry in std::fs::read_dir(&paths.directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            everything.push_str(&String::from_utf8_lossy(&std::fs::read(&path).unwrap()));
        }
    }
    everything
}

/// Asks the phone for a machine and returns the connection that will hear the answer,
/// with the question as the phone got it.
async fn ask_for_machine(paths: &Paths, phone: &mut Phone, name: &str) -> (Client, String) {
    let mut asking = Client::connect(paths).await;
    asking.send(&Request::Remote { name: name.into() }).await;
    let asked = asking.next().await;
    assert!(matches!(&asked, Event::Asking { phone, expires_in_seconds: 300 } if phone == "Test phone"), "{asked:?}");
    let shown = phone.next().await;
    let PhoneEvent::Introduction { attempt, name: shown_name, computer, .. } = &shown else { panic!("{shown:?}") };
    assert_eq!(shown_name, name.trim());
    assert!(!computer.is_empty());
    (asking, attempt.clone())
}

/// A setup key for a machine, made the whole way: asked on the computer, agreed on the phone.
async fn setup_key(paths: &Paths, phone: &mut Phone, name: &str) -> String {
    let (mut asking, attempt) = ask_for_machine(paths, phone, name).await;
    assert_eq!(phone.sim.accept_introduction(&attempt).await.as_deref(), Ok(name));
    let Event::SetupKey { key, name: named } = asking.next().await else { panic!("no setup key") };
    assert_eq!(named, name);
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);
    key
}

async fn join(paths: &Paths, key: &str, replace: bool) -> Event {
    let mut client = Client::connect(paths).await;
    client.send(&Request::Join { key: key.into(), replace }).await;
    client.next().await
}

#[tokio::test]
async fn a_machine_set_up_with_a_key_sends_its_logins_to_the_same_phone() {
    let computer = start(AT_DESK).await;
    let mut phone = Phone::pair(&computer.paths).await;
    let key = setup_key(&computer.paths, &mut phone, "build-box").await;
    assert_eq!(phone.sim.computers().len(), 2);
    assert_eq!(phone.sim.computers()[1], "build-box");

    // The computer that made the key keeps the machine's name and public key, and nothing
    // that would let it, or a thief of its disk, be the machine.
    let Event::Status { remotes, .. } = status(&computer.paths).await else { panic!() };
    let machine = farloop_core::SetupKey::parse(&key).unwrap();
    assert_eq!(remotes.len(), 1);
    assert_eq!((remotes[0].name.as_str(), remotes[0].id.as_str()), ("build-box", farloop_core::hex(&machine.identity.public()).as_str()));
    let identity = serde_json::to_value(&machine.identity).unwrap();
    let kept = written_to_disk(&computer.paths);
    assert!(kept.contains("build-box"));
    assert!(!kept.contains(&key) && !kept.contains(&key[7..]), "the setup key was written to disk");
    assert!(!kept.contains(identity["private"].as_str().unwrap()), "the machine's private key was written to disk");

    // The machine itself: another daemon, somewhere else, that was only ever given the key.
    let machine = start(AWAY).await;
    assert_eq!(join(&machine.paths, &key, false).await, Event::Paired { phone: "Test phone".into() });
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&machine.paths.identity), mode(&machine.paths.pairing)), (0o600, 0o600));
    }
    let cli = FakeCli::ok().await;
    machine.machine.listen(cli.port, 100);
    let decision = open(&machine.paths, &cli.authorize_url("S1")).await;
    assert!(matches!(&decision, Event::Decision { route: RouteName::Phone, .. }), "{decision:?}");
    let request = phone.next().await;
    let PhoneEvent::Request { attempt, computer: from, .. } = &request else { panic!("{request:?}") };
    // A machine set up with a key says which machine it is, after the shared name.
    assert!(from.starts_with("build-box (") && from.ends_with(')'), "{from}");
    phone.callback(&attempt.clone(), &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);
    assert_eq!(cli.requests().len(), 1);

    // The pairing made from the key survives a restart of the machine's daemon.
    let mut client = Client::connect(&machine.paths).await;
    client.send(&Request::Stop).await;
    client.next().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let daemon = Daemon::bind_with(machine.paths.clone(), machine.machine.clone(), Duration::from_millis(40)).await.unwrap();
    assert_eq!(daemon.join_unless_paired(&key), Ok(None), "a machine that is paired ignores a key in its environment");
    tokio::spawn(daemon.run());
    let Event::Status { phone: paired_with, .. } = status(&machine.paths).await else { panic!() };
    assert_eq!(paired_with.as_deref(), Some("Test phone"));
}

#[tokio::test]
async fn a_machine_declined_on_the_phone_gets_no_key() {
    let computer = start(AT_DESK).await;
    let mut phone = Phone::pair(&computer.paths).await;
    let (mut asking, attempt) = ask_for_machine(&computer.paths, &mut phone, "build-box").await;
    phone.deny(&attempt).await;
    assert_eq!(asking.next().await, Event::Error { message: "it was declined on the phone".into() });
    assert_eq!(result_of(&phone.next().await), ResultName::Denied);
    let Event::Status { remotes, .. } = status(&computer.paths).await else { panic!() };
    assert!(remotes.is_empty());
    assert_eq!(phone.sim.computers().len(), 1);
    // A yes after the no changes nothing.
    assert!(phone.sim.accept_introduction(&attempt).await.is_err());
    assert_eq!(phone.sim.computers().len(), 1);
}

#[tokio::test]
async fn closing_the_window_takes_the_question_back_from_the_phone() {
    let computer = start(AT_DESK).await;
    let mut phone = Phone::pair(&computer.paths).await;
    let (asking, attempt) = ask_for_machine(&computer.paths, &mut phone, "build-box").await;
    drop(asking);
    let ended = phone.next().await;
    assert!(matches!(&ended, PhoneEvent::Outcome { result: ResultName::ListenerGone, .. }), "{ended:?}");
    assert!(phone.sim.accept_introduction(&attempt).await.is_err());
    assert_eq!(phone.sim.computers().len(), 1);
    let Event::Status { remotes, .. } = status(&computer.paths).await else { panic!() };
    assert!(remotes.is_empty());
}

#[tokio::test]
async fn a_remote_machine_needs_a_phone_a_name_and_a_relay() {
    let ask = async |paths: &Paths, name: &str| -> String {
        let mut asking = Client::connect(paths).await;
        asking.send(&Request::Remote { name: name.into() }).await;
        match asking.next().await {
            Event::Error { message } => message,
            other => panic!("{other:?}"),
        }
    };
    let computer = start(AT_DESK).await;
    assert!(ask(&computer.paths, "build-box").await.contains("no phone is paired"));
    let mut phone = Phone::pair(&computer.paths).await;
    assert!(ask(&computer.paths, " \u{7} ").await.contains("name"));
    setup_key(&computer.paths, &mut phone, "build-box").await;
    assert!(ask(&computer.paths, "build-box").await.contains("already in the list"));

    // Off the list, the name is free again. The phone still knows the first machine.
    let Event::Status { remotes, .. } = status(&computer.paths).await else { panic!() };
    let mut client = Client::connect(&computer.paths).await;
    client.send(&Request::ForgetRemote { id: remotes[0].id.clone() }).await;
    assert_eq!(client.next().await, Event::Done);
    let Event::Status { remotes, .. } = status(&computer.paths).await else { panic!() };
    assert!(remotes.is_empty());
    assert_eq!(phone.sim.computers().len(), 2);

    // A computer that is its own relay cannot vouch for a machine: its address would not
    // outlast it. It says so before the phone is asked anything.
    let hosted = start_with_settings(LOOPBACK_TUNNEL).await;
    let (mut phone, _) = pair_through_tunnel(&hosted.paths).await;
    assert!(ask(&hosted.paths, "build-box").await.contains("need a relay"));
    phone.hears_nothing().await;
}

#[tokio::test]
async fn a_setup_key_is_taken_once_whole_and_only_by_a_machine_that_is_free() {
    let computer = start(AT_DESK).await;
    let mut phone = Phone::pair(&computer.paths).await;
    let first = setup_key(&computer.paths, &mut phone, "build-box").await;
    let second = setup_key(&computer.paths, &mut phone, "ci-runner").await;

    let machine = start(AWAY).await;
    let before = std::fs::read(&machine.paths.identity).unwrap();
    for damaged in ["", "flkey1_", "flkey1_AAAA", &first[..first.len() - 3], &first.replace("flkey1_", "flkey9_"), "farloop:pair?v=1&k=00"] {
        let answer = join(&machine.paths, damaged, false).await;
        assert!(matches!(&answer, Event::Error { message } if message.contains("setup key")), "{damaged}: {answer:?}");
    }
    assert_eq!(std::fs::read(&machine.paths.identity).unwrap(), before, "a refused key changes nothing");
    assert!(!machine.paths.pairing.exists());

    // Spaces and a line end around a pasted key are fine, and so is the same key twice.
    assert_eq!(join(&machine.paths, &format!("  {first}\n"), false).await, Event::Paired { phone: "Test phone".into() });
    assert_eq!(join(&machine.paths, &first, false).await, Event::Paired { phone: "Test phone".into() });
    let answer = join(&machine.paths, &second, false).await;
    assert!(matches!(&answer, Event::Error { message } if message.contains("already paired with Test phone")), "{answer:?}");
    assert_eq!(join(&machine.paths, &second, true).await, Event::Paired { phone: "Test phone".into() });

    // The machine now answers as the second one.
    let cli = FakeCli::ok().await;
    machine.machine.listen(cli.port, 100);
    open(&machine.paths, &cli.authorize_url("S1")).await;
    let request = phone.next().await;
    assert!(matches!(&request, PhoneEvent::Request { computer, .. } if computer.starts_with("ci-runner")), "{request:?}");
    // And the key never reached its log or its other files as text.
    let kept = written_to_disk(&machine.paths);
    assert!(!kept.contains(&first) && !kept.contains(&second));
}

#[tokio::test]
async fn a_daemon_handed_its_key_at_start_comes_up_paired() {
    let computer = start(AT_DESK).await;
    let mut phone = Phone::pair(&computer.paths).await;
    let key = setup_key(&computer.paths, &mut phone, "sandbox").await;

    let machine = Arc::new(FakeMachine { listeners: Mutex::new(HashMap::new()), presence: Mutex::new(AWAY) });
    let paths = Paths::in_directory(scratch_directory()).unwrap();
    let daemon = Daemon::bind_with(paths.clone(), machine.clone(), Duration::from_millis(40)).await.unwrap();
    assert!(daemon.join_unless_paired("flkey1_nonsense").is_err());
    assert_eq!(daemon.join_unless_paired(&key), Ok(Some("Test phone".to_owned())));
    tokio::spawn(daemon.run());
    let harness = Harness { paths, machine };

    let cli = FakeCli::ok().await;
    harness.machine.listen(cli.port, 100);
    open(&harness.paths, &cli.authorize_url("S1")).await;
    let request = phone.next().await;
    let PhoneEvent::Request { attempt, computer: from, .. } = &request else { panic!("{request:?}") };
    assert!(from.starts_with("sandbox"), "{from}");
    phone.callback(&attempt.clone(), &cli.callback("S1")).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Accepted);
}

#[tokio::test]
async fn the_computer_that_made_a_key_still_asks_under_its_own_name() {
    // Making a key does not turn the computer into the machine: it keeps no copy of the
    // machine's key, and a login it starts reaches the phone as its own.
    let computer = start(AWAY).await;
    let mut phone = Phone::pair(&computer.paths).await;
    setup_key(&computer.paths, &mut phone, "build-box").await;
    let cli = FakeCli::ok().await;
    computer.machine.listen(cli.port, 100);
    open(&computer.paths, &cli.authorize_url("S1")).await;
    let request = phone.next().await;
    assert!(matches!(&request, PhoneEvent::Request { computer, .. } if computer != "build-box"), "{request:?}");
}

#[tokio::test]
async fn machines_set_up_with_one_key_ask_at_once_and_each_gets_its_own_answer() {
    // One key, baked into a machine image: every machine made from it is paired. Two of
    // them need a sign-in at the same moment. Each must get its own answer and no other.
    let computer = start(AT_DESK).await;
    let mut phone = Phone::pair(&computer.paths).await;
    let key = setup_key(&computer.paths, &mut phone, "agents").await;

    let (first, second) = (start(AWAY).await, start(AWAY).await);
    for machine in [&first, &second] {
        assert_eq!(join(&machine.paths, &key, false).await, Event::Paired { phone: "Test phone".into() });
    }
    assert_eq!(phone.sim.computers().len(), 2, "the phone knows them as one: {:?}", phone.sim.computers());
    let (cli_one, cli_two) = (FakeCli::ok().await, FakeCli::ok().await);
    first.machine.listen(cli_one.port, 100);
    second.machine.listen(cli_two.port, 200);
    let mut waiting_one = open_and_wait(&first.paths, cli_one.authorize_url("ONE")).await;
    let mut waiting_two = open_and_wait(&second.paths, cli_two.authorize_url("TWO")).await;
    assert!(matches!(waiting_one.next().await, Event::Decision { route: RouteName::Phone, .. }));
    assert!(matches!(waiting_two.next().await, Event::Decision { route: RouteName::Phone, .. }));

    // The phone is asked twice, each time under the shared name with the machine's own.
    let mut asked = HashMap::new();
    for _ in 0..2 {
        let request = phone.next().await;
        let PhoneEvent::Request { attempt, computer: from, .. } = &request else { panic!("{request:?}") };
        assert!(from.starts_with("agents"), "{from}");
        let url = phone.sim.sign_in(attempt).unwrap().authorize_url;
        asked.insert(if url.contains("state=ONE") { "ONE" } else { "TWO" }, attempt.clone());
    }
    assert_eq!(asked.len(), 2);
    // Answered in the other order, to be sure nothing depends on who asked first.
    phone.callback(&asked["TWO"], &cli_two.callback("TWO")).await;
    phone.callback(&asked["ONE"], &cli_one.callback("ONE")).await;
    for _ in 0..2 {
        assert_eq!(result_of(&phone.next().await), ResultName::Accepted);
    }
    assert_eq!(result_of(&waiting_one.next().await), ResultName::Accepted);
    assert_eq!(result_of(&waiting_two.next().await), ResultName::Accepted);
    let (to_one, to_two) = (cli_one.requests(), cli_two.requests());
    assert_eq!((to_one.len(), to_two.len()), (1, 1));
    assert!(to_one[0].starts_with("GET /cb?code=THE-SECRET-CODE&state=ONE "), "{}", to_one[0]);
    assert!(to_two[0].starts_with("GET /cb?code=THE-SECRET-CODE&state=TWO "), "{}", to_two[0]);

    // An answer for one machine's login, sent to the other, opens nothing there: the
    // sessions have their own keys although the machines share theirs.
    let cli_three = FakeCli::ok().await;
    first.machine.listen(cli_three.port, 300);
    open(&first.paths, &cli_three.authorize_url("THREE")).await;
    let attempt = attempt_of(&phone.next().await);
    phone.deny(&attempt).await;
    assert_eq!(result_of(&phone.next().await), ResultName::Denied);
    assert_eq!(cli_three.connections(), 0);
    assert_eq!((cli_one.requests().len(), cli_two.requests().len()), (1, 1));
}

#[tokio::test]
async fn pairing_goes_through_farloops_relay_unless_another_is_chosen() {
    // A daemon with no settings at all.
    let unset = start_with_settings("{}").await;
    let Event::Status { relay, relay_is_default, tunnel, .. } = status(&unset.paths).await else { panic!() };
    assert_eq!((relay.as_deref(), relay_is_default, tunnel), (Some("wss://relay.farloop.dev/v1"), true, None));

    // A relay of one's own, then back to the default.
    let mut client = Client::connect(&unset.paths).await;
    client
        .send(&Request::Set {
            policy: None,
            browser: None,
            relay: Some("wss://relay.example.com/v1".into()),
            tunnel_command: None,
            tunnel_address: None,
            tunnel_port: None,
        })
        .await;
    assert_eq!(client.next().await, Event::Done);
    let Event::Status { relay, relay_is_default, .. } = status(&unset.paths).await else { panic!() };
    assert_eq!((relay.as_deref(), relay_is_default), (Some("wss://relay.example.com/v1"), false));
    let mut client = Client::connect(&unset.paths).await;
    client
        .send(&Request::Set {
            policy: None,
            browser: None,
            relay: Some(String::new()),
            tunnel_command: None,
            tunnel_address: None,
            tunnel_port: None,
        })
        .await;
    assert_eq!(client.next().await, Event::Done);
    let Event::Status { relay, relay_is_default, .. } = status(&unset.paths).await else { panic!() };
    assert_eq!((relay.as_deref(), relay_is_default), (Some("wss://relay.farloop.dev/v1"), true));
}

#[tokio::test]
async fn no_code_is_shown_for_a_relay_that_does_not_answer() {
    // Nothing listens on this port: the relay "is down".
    let harness = start_with_settings(r#"{"relay":"ws://127.0.0.1:9/v1"}"#).await;
    let mut pairing = Client::connect(&harness.paths).await;
    pairing.send(&Request::Pair { tunnel: false }).await;
    let answer = timeout(Duration::from_secs(12), pairing.lines.next_line()).await.expect("an answer in time").unwrap().unwrap();
    let event: Event = serde_json::from_str(&answer).unwrap();
    assert!(matches!(&event, Event::Error { message } if message.contains("the relay at 127.0.0.1:9 cannot be reached")), "{event:?}");
}
