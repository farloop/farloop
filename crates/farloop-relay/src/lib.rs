//! The Farloop relay.
//!
//! It keeps sealed envelopes in mailboxes for a few minutes and hands them to whoever
//! shows the mailbox's read token. It has no accounts and no device names, and it cannot
//! open an envelope: the keys never leave the paired devices. All it can see is mailbox
//! IDs, envelope sizes, timing, addresses and push tokens.
//!
//! One WebSocket endpoint, one JSON object per text frame:
//!
//! ```text
//! -> {"op":"subscribe","token":"<read token>"}
//! -> {"op":"post","mailbox":"<id>","data":"<hex>","notify":true}
//! -> {"op":"ack","mailbox":"<id>","seq":3}
//! -> {"op":"register_push","token":"<read token>","push":{"platform":"apns","device_token":"…"}}
//! <- {"event":"message","mailbox":"<id>","seq":3,"data":"<hex>"}
//! ```

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use axum::routing::get;
use farloop_core::{MAX_ENVELOPE_LEN, mailbox_id_for};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

#[cfg(feature = "push")]
pub mod push;

/// How long an envelope waits to be collected. A login attempt lasts as long.
pub const ENVELOPE_LIFETIME: Duration = Duration::from_secs(600);
/// Envelopes one mailbox holds at a time. A login needs about five.
const MAX_WAITING: usize = 32;
const MAX_MAILBOXES: usize = 100_000;
const MAX_FRAME: usize = 2 * MAX_ENVELOPE_LEN + 1024;

/// Where to send a push that says only "open the app".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushTarget {
    /// `apns` or `fcm`.
    pub platform: String,
    pub device_token: String,
    /// Apple's development push service instead of the production one.
    #[serde(default)]
    pub sandbox: bool,
}

/// Sends the content-free push. The real senders for Apple and Google arrive with the
/// phone apps; until then nothing is sent.
pub trait Pusher: Send + Sync {
    fn push(&self, target: &PushTarget);
}

pub struct NoPush;

impl Pusher for NoPush {
    fn push(&self, _target: &PushTarget) {}
}

/// The mailboxes a private relay serves. A computer that is its own relay lists the
/// mailboxes of its own pairing here and nothing else, so that a stranger who finds the
/// address can neither leave anything on the computer nor wait on it.
#[derive(Clone, Default)]
pub struct Allowed(Arc<Mutex<HashSet<String>>>);

impl Allowed {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the list. Envelopes waiting in a mailbox that is no longer on it are dropped.
    pub fn set(&self, mailboxes: impl IntoIterator<Item = String>) {
        *self.0.lock().unwrap() = mailboxes.into_iter().collect();
    }

    fn has(&self, mailbox: &str) -> bool {
        self.0.lock().unwrap().contains(mailbox)
    }
}

const NOT_SERVED: &str = "not a mailbox this relay serves";

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum FromClient {
    Subscribe {
        token: String,
    },
    Unsubscribe {
        mailbox: String,
    },
    Post {
        mailbox: String,
        data: String,
        #[serde(default)]
        notify: bool,
    },
    Ack {
        mailbox: String,
        seq: u64,
    },
    RegisterPush {
        token: String,
        push: PushTarget,
    },
    UnregisterPush {
        token: String,
    },
}

#[derive(Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum ToClient<'a> {
    Message { mailbox: &'a str, seq: u64, data: &'a str },
    Subscribed { mailbox: &'a str },
    Error { message: &'a str },
}

impl ToClient<'_> {
    fn json(&self) -> String {
        serde_json::to_string(self).expect("these always serialise")
    }
}

struct Waiting {
    seq: u64,
    data: String,
    since: Instant,
}

#[derive(Default)]
struct MailboxState {
    waiting: VecDeque<Waiting>,
    next_seq: u64,
    /// Connection ID and the way to reach it.
    subscribers: Vec<(u64, mpsc::UnboundedSender<String>)>,
    push: Option<PushTarget>,
}

struct Hub {
    mailboxes: Mutex<HashMap<String, MailboxState>>,
    pusher: Arc<dyn Pusher>,
    next_connection: AtomicU64,
    lifetime: Duration,
    /// Where push registrations are kept across restarts, if anywhere.
    state_file: Option<PathBuf>,
    /// Set on a private relay: the only mailboxes it serves.
    allowed: Option<Allowed>,
}

/// Serves the relay on a socket until the task is dropped.
pub async fn serve(listener: TcpListener, pusher: Arc<dyn Pusher>) -> std::io::Result<()> {
    serve_with(listener, pusher, ENVELOPE_LIFETIME).await
}

pub async fn serve_with(listener: TcpListener, pusher: Arc<dyn Pusher>, lifetime: Duration) -> std::io::Result<()> {
    serve_stored(listener, pusher, lifetime, None).await
}

/// Like [`serve_with`], keeping push registrations in a file so they survive a restart.
/// Envelopes are never written anywhere: they live in memory for their ten minutes.
pub async fn serve_stored(listener: TcpListener, pusher: Arc<dyn Pusher>, lifetime: Duration, state_file: Option<PathBuf>) -> std::io::Result<()> {
    let registered: HashMap<String, PushTarget> =
        state_file.as_ref().and_then(|path| std::fs::read(path).ok()).and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let mailboxes = registered.into_iter().map(|(mailbox, push)| (mailbox, MailboxState { push: Some(push), ..MailboxState::default() })).collect();
    run(listener, Hub { mailboxes: Mutex::new(mailboxes), pusher, next_connection: AtomicU64::new(1), lifetime, state_file, allowed: None }).await
}

/// Serves a relay for the listed mailboxes only, with no push and nothing kept on disk.
/// This is the relay a computer runs for itself behind a tunnel.
pub async fn serve_private(listener: TcpListener, allowed: Allowed) -> std::io::Result<()> {
    let hub = Hub {
        mailboxes: Mutex::new(HashMap::new()),
        pusher: Arc::new(NoPush),
        next_connection: AtomicU64::new(1),
        lifetime: ENVELOPE_LIFETIME,
        state_file: None,
        allowed: Some(allowed),
    };
    run(listener, hub).await
}

async fn run(listener: TcpListener, hub: Hub) -> std::io::Result<()> {
    let hub = Arc::new(hub);
    let sweeper = hub.clone();
    let sweeping = tokio::spawn(async move {
        loop {
            tokio::time::sleep((sweeper.lifetime / 20).max(Duration::from_millis(5))).await;
            sweeper.sweep();
        }
    });
    let router = Router::new().route("/v1", get(upgrade)).route("/healthz", get(|| async { "ok" })).with_state(hub);
    let served = axum::serve(listener, router).await;
    sweeping.abort();
    served
}

async fn upgrade(State(hub): State<Arc<Hub>>, socket: WebSocketUpgrade) -> Response {
    socket.max_message_size(MAX_FRAME).on_upgrade(move |socket| connection(hub, socket))
}

/// A connection may send this many frames at once, then five a second. A login needs a
/// handful, so this only stops a client that floods.
struct Allowance {
    left: f64,
    refilled: Instant,
}

impl Allowance {
    const BURST: f64 = 60.0;
    const PER_SECOND: f64 = 5.0;

    fn take(&mut self) -> bool {
        let now = Instant::now();
        self.left = (self.left + now.duration_since(self.refilled).as_secs_f64() * Self::PER_SECOND).min(Self::BURST);
        self.refilled = now;
        if self.left < 1.0 {
            return false;
        }
        self.left -= 1.0;
        true
    }
}

async fn connection(hub: Arc<Hub>, mut socket: WebSocket) {
    let id = hub.next_connection.fetch_add(1, Ordering::Relaxed);
    let (to_me, mut outgoing) = mpsc::unbounded_channel::<String>();
    let mut subscribed: Vec<String> = Vec::new();
    let mut allowance = Allowance { left: Allowance::BURST, refilled: Instant::now() };
    loop {
        tokio::select! {
            frame = outgoing.recv() => {
                let Some(frame) = frame else { break };
                if socket.send(Message::Text(frame.into())).await.is_err() {
                    break;
                }
            }
            received = socket.recv() => {
                let Some(Ok(message)) = received else { break };
                let Message::Text(text) = message else { continue };
                let answer = if !allowance.take() {
                    Err("too many requests; slow down")
                } else {
                    match serde_json::from_str::<FromClient>(&text) {
                        Ok(request) => hub.handle(id, &to_me, &mut subscribed, request),
                        Err(_) => Err("not a request this relay understands"),
                    }
                };
                if let Err(message) = answer {
                    let _ = to_me.send(ToClient::Error { message }.json());
                }
            }
        }
    }
    let mut mailboxes = hub.mailboxes.lock().unwrap();
    for mailbox in &subscribed {
        if let Some(state) = mailboxes.get_mut(mailbox) {
            state.subscribers.retain(|(subscriber, _)| *subscriber != id);
        }
    }
}

fn is_mailbox_id(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Hub {
    fn serves(&self, mailbox: &str) -> bool {
        self.allowed.as_ref().is_none_or(|allowed| allowed.has(mailbox))
    }

    fn handle(
        &self,
        connection: u64,
        to_me: &mpsc::UnboundedSender<String>,
        subscribed: &mut Vec<String>,
        request: FromClient,
    ) -> Result<(), &'static str> {
        match request {
            FromClient::Subscribe { token } => {
                // Only the read token opens a mailbox. Knowing its ID is not enough.
                let mailbox = mailbox_id_for(&token).ok_or("not a read token")?;
                if !self.serves(&mailbox) {
                    return Err(NOT_SERVED);
                }
                let mut mailboxes = self.mailboxes.lock().unwrap();
                if !mailboxes.contains_key(&mailbox) && mailboxes.len() >= MAX_MAILBOXES {
                    return Err("the relay is full");
                }
                let state = mailboxes.entry(mailbox.clone()).or_default();
                if !state.subscribers.iter().any(|(subscriber, _)| *subscriber == connection) {
                    state.subscribers.push((connection, to_me.clone()));
                    subscribed.push(mailbox.clone());
                }
                let _ = to_me.send(ToClient::Subscribed { mailbox: &mailbox }.json());
                for waiting in &state.waiting {
                    let _ = to_me.send(ToClient::Message { mailbox: &mailbox, seq: waiting.seq, data: &waiting.data }.json());
                }
                Ok(())
            }
            FromClient::Unsubscribe { mailbox } => {
                if let Some(state) = self.mailboxes.lock().unwrap().get_mut(&mailbox) {
                    state.subscribers.retain(|(subscriber, _)| *subscriber != connection);
                }
                subscribed.retain(|known| *known != mailbox);
                Ok(())
            }
            FromClient::Post { mailbox, data, notify } => {
                if !is_mailbox_id(&mailbox) {
                    return Err("not a mailbox");
                }
                if !self.serves(&mailbox) {
                    return Err(NOT_SERVED);
                }
                let hex = data.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
                if data.is_empty() || data.len() % 2 != 0 || data.len() > 2 * MAX_ENVELOPE_LEN || !hex {
                    return Err("not an envelope");
                }
                let push = {
                    let mut mailboxes = self.mailboxes.lock().unwrap();
                    if !mailboxes.contains_key(&mailbox) && mailboxes.len() >= MAX_MAILBOXES {
                        return Err("the relay is full");
                    }
                    let state = mailboxes.entry(mailbox.clone()).or_default();
                    if state.waiting.len() >= MAX_WAITING {
                        return Err("this mailbox is full");
                    }
                    let seq = state.next_seq;
                    state.next_seq += 1;
                    let frame = ToClient::Message { mailbox: &mailbox, seq, data: &data }.json();
                    state.subscribers.retain(|(_, subscriber)| subscriber.send(frame.clone()).is_ok());
                    state.waiting.push_back(Waiting { seq, data, since: Instant::now() });
                    state.push.clone().filter(|_| notify)
                };
                if let Some(target) = push {
                    self.pusher.push(&target);
                }
                Ok(())
            }
            FromClient::Ack { mailbox, seq } => {
                // Only a connection that proved it holds the read token may remove envelopes.
                if subscribed.contains(&mailbox)
                    && let Some(state) = self.mailboxes.lock().unwrap().get_mut(&mailbox)
                {
                    state.waiting.retain(|waiting| waiting.seq != seq);
                }
                Ok(())
            }
            FromClient::RegisterPush { token, push } => {
                let mailbox = mailbox_id_for(&token).ok_or("not a read token")?;
                if !self.serves(&mailbox) {
                    return Err(NOT_SERVED);
                }
                let known_platform = matches!(push.platform.as_str(), "apns" | "fcm");
                if !known_platform || push.device_token.is_empty() || push.device_token.len() > 512 {
                    return Err("not a push target");
                }
                let mut mailboxes = self.mailboxes.lock().unwrap();
                if !mailboxes.contains_key(&mailbox) && mailboxes.len() >= MAX_MAILBOXES {
                    return Err("the relay is full");
                }
                mailboxes.entry(mailbox).or_default().push = Some(push);
                self.store(&mailboxes);
                Ok(())
            }
            FromClient::UnregisterPush { token } => {
                let mailbox = mailbox_id_for(&token).ok_or("not a read token")?;
                let mut mailboxes = self.mailboxes.lock().unwrap();
                if let Some(state) = mailboxes.get_mut(&mailbox) {
                    state.push = None;
                }
                self.store(&mailboxes);
                Ok(())
            }
        }
    }

    /// Writes the push registrations to the state file: mailbox IDs and push tokens,
    /// which the relay holds anyway. Written whole and swapped in, so a crash leaves the
    /// old file or the new one.
    fn store(&self, mailboxes: &HashMap<String, MailboxState>) {
        let Some(path) = &self.state_file else { return };
        let registered: HashMap<&String, &PushTarget> =
            mailboxes.iter().filter_map(|(mailbox, state)| Some((mailbox, state.push.as_ref()?))).collect();
        let Ok(json) = serde_json::to_vec(&registered) else { return };
        let fresh = path.with_extension("new");
        let written = {
            use std::io::Write;
            let mut options = std::fs::OpenOptions::new();
            options.create(true).write(true).truncate(true);
            // Readable by the relay's user only. A relay is a server program for Linux; on
            // Windows it only runs in tests, and the file takes its folder's permissions.
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(&fresh).and_then(|mut file| file.write_all(&json))
        };
        if written.is_ok() {
            let _ = std::fs::rename(&fresh, path);
        }
    }

    /// Drops envelopes past their lifetime, mailboxes with nothing left in them, and on a
    /// private relay every mailbox that is no longer served.
    fn sweep(&self) {
        let mut mailboxes = self.mailboxes.lock().unwrap();
        mailboxes.retain(|mailbox, _| self.serves(mailbox));
        for state in mailboxes.values_mut() {
            state.waiting.retain(|waiting| waiting.since.elapsed() < self.lifetime);
        }
        mailboxes.retain(|_, state| !state.waiting.is_empty() || !state.subscribers.is_empty() || state.push.is_some());
    }
}
