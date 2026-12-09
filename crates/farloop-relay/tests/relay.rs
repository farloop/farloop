//! The relay as a client sees it.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use farloop_core::{Identity, PairingOffer, ScannedOffer};
use farloop_relay::{Allowed, PushTarget, Pusher, serve_private, serve_stored, serve_with};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

#[derive(Default)]
struct RecordingPusher(Mutex<Vec<PushTarget>>);

impl Pusher for RecordingPusher {
    fn push(&self, target: &PushTarget) {
        self.0.lock().unwrap().push(target.clone());
    }
}

struct Relay {
    url: String,
    pushes: Arc<RecordingPusher>,
}

async fn relay(lifetime: Duration) -> Relay {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/v1", listener.local_addr().unwrap());
    let pushes = Arc::new(RecordingPusher::default());
    tokio::spawn(serve_with(listener, pushes.clone(), lifetime));
    Relay { url, pushes }
}

struct Client(WebSocketStream<MaybeTlsStream<TcpStream>>);

impl Client {
    async fn connect(relay: &Relay) -> Self {
        Self(connect_async(&relay.url).await.unwrap().0)
    }

    async fn send(&mut self, request: Value) {
        self.0.send(Message::Text(request.to_string().into())).await.unwrap();
    }

    async fn next(&mut self) -> Value {
        loop {
            let frame = timeout(Duration::from_secs(5), self.0.next()).await.expect("a frame within five seconds").unwrap().unwrap();
            if let Message::Text(text) = frame {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }

    async fn hears_nothing(&mut self) {
        assert!(timeout(Duration::from_millis(120), self.0.next()).await.is_err(), "an unexpected frame arrived");
    }

    /// Returns once the relay has handled everything this connection sent so far.
    async fn settled(&mut self) {
        self.send(json!({"op": "launch"})).await;
        assert_eq!(self.next().await["event"], "error");
    }

    async fn subscribe(&mut self, token: &str) {
        self.send(json!({"op": "subscribe", "token": token})).await;
        assert_eq!(self.next().await["event"], "subscribed");
    }
}

/// A mailbox the way the devices make one: from a pairing secret.
fn mailbox() -> farloop_core::Mailbox {
    PairingOffer::generate().inbox()
}

const LONG: Duration = Duration::from_secs(600);

#[tokio::test]
async fn an_envelope_reaches_a_subscriber_and_waits_for_a_late_one() {
    let relay = relay(LONG).await;
    let mailbox = mailbox();
    let mut sender = Client::connect(&relay).await;
    let mut early = Client::connect(&relay).await;
    early.subscribe(&mailbox.read_token).await;

    sender.send(json!({"op": "post", "mailbox": mailbox.id, "data": "c0ffee"})).await;
    let delivered = early.next().await;
    assert_eq!(delivered, json!({"event": "message", "mailbox": mailbox.id, "seq": 0, "data": "c0ffee"}));

    let mut late = Client::connect(&relay).await;
    late.subscribe(&mailbox.read_token).await;
    assert_eq!(late.next().await["data"], "c0ffee");
    sender.hears_nothing().await;
}

#[tokio::test]
async fn only_the_read_token_opens_a_mailbox() {
    let relay = relay(LONG).await;
    let mailbox = mailbox();
    let mut sender = Client::connect(&relay).await;
    sender.send(json!({"op": "post", "mailbox": mailbox.id, "data": "c0ffee"})).await;

    // The ID is what a sender knows, and what the relay stores. It does not open the mailbox.
    let mut stranger = Client::connect(&relay).await;
    stranger.send(json!({"op": "subscribe", "token": mailbox.id})).await;
    assert_eq!(stranger.next().await["event"], "subscribed");
    stranger.hears_nothing().await;
    stranger.send(json!({"op": "subscribe", "token": "not a token"})).await;
    assert_eq!(stranger.next().await["event"], "error");

    // Nor can a stranger remove what is waiting.
    stranger.send(json!({"op": "ack", "mailbox": mailbox.id, "seq": 0})).await;
    let mut owner = Client::connect(&relay).await;
    owner.subscribe(&mailbox.read_token).await;
    assert_eq!(owner.next().await["data"], "c0ffee");
}

#[tokio::test]
async fn an_envelope_stays_until_it_is_acknowledged() {
    let relay = relay(LONG).await;
    let mailbox = mailbox();
    let mut sender = Client::connect(&relay).await;
    sender.send(json!({"op": "post", "mailbox": mailbox.id, "data": "aa"})).await;
    sender.send(json!({"op": "post", "mailbox": mailbox.id, "data": "bb"})).await;

    let mut first = Client::connect(&relay).await;
    first.subscribe(&mailbox.read_token).await;
    assert_eq!(first.next().await["data"], "aa");
    assert_eq!(first.next().await["data"], "bb");
    first.send(json!({"op": "ack", "mailbox": mailbox.id, "seq": 0})).await;
    // The connection drops before the second one is acknowledged.
    drop(first);
    tokio::time::sleep(Duration::from_millis(50)).await;

    let mut again = Client::connect(&relay).await;
    again.subscribe(&mailbox.read_token).await;
    assert_eq!(again.next().await, json!({"event": "message", "mailbox": mailbox.id, "seq": 1, "data": "bb"}));
    again.hears_nothing().await;
}

#[tokio::test]
async fn envelopes_expire() {
    let relay = relay(Duration::from_millis(150)).await;
    let mailbox = mailbox();
    let mut sender = Client::connect(&relay).await;
    sender.send(json!({"op": "post", "mailbox": mailbox.id, "data": "aa"})).await;
    tokio::time::sleep(Duration::from_millis(400)).await;

    let mut late = Client::connect(&relay).await;
    late.subscribe(&mailbox.read_token).await;
    late.hears_nothing().await;
}

#[tokio::test]
async fn what_is_not_an_envelope_is_refused() {
    let relay = relay(LONG).await;
    let mailbox = mailbox();
    let mut client = Client::connect(&relay).await;
    for bad in [
        json!({"op": "post", "mailbox": "short", "data": "aa"}),
        json!({"op": "post", "mailbox": mailbox.id.to_uppercase(), "data": "aa"}),
        json!({"op": "post", "mailbox": mailbox.id, "data": ""}),
        json!({"op": "post", "mailbox": mailbox.id, "data": "abc"}),
        json!({"op": "post", "mailbox": mailbox.id, "data": "zz"}),
        json!({"op": "post", "mailbox": mailbox.id, "data": "aa".repeat(farloop_core::MAX_ENVELOPE_LEN + 1)}),
        json!({"op": "launch"}),
        json!("hello"),
    ] {
        client.send(bad.clone()).await;
        assert_eq!(client.next().await["event"], "error", "{bad}");
    }
    let mut owner = Client::connect(&relay).await;
    owner.subscribe(&mailbox.read_token).await;
    owner.hears_nothing().await;
}

#[tokio::test]
async fn a_mailbox_holds_a_limited_number_of_envelopes() {
    let relay = relay(LONG).await;
    let mailbox = mailbox();
    let mut sender = Client::connect(&relay).await;
    for _ in 0..32 {
        sender.send(json!({"op": "post", "mailbox": mailbox.id, "data": "aa"})).await;
    }
    sender.send(json!({"op": "post", "mailbox": mailbox.id, "data": "aa"})).await;
    assert_eq!(sender.next().await["event"], "error");
}

#[tokio::test]
async fn a_flooding_connection_is_slowed_down() {
    let relay = relay(LONG).await;
    let mut client = Client::connect(&relay).await;
    for _ in 0..80 {
        client.send(json!({"op": "unsubscribe", "mailbox": "x"})).await;
    }
    assert_eq!(client.next().await["event"], "error");
}

#[tokio::test]
async fn a_push_is_sent_only_when_asked_for_and_registered() {
    let relay = relay(LONG).await;
    let mailbox = mailbox();
    let target = json!({"platform": "apns", "device_token": "abc123", "sandbox": true});
    let mut phone = Client::connect(&relay).await;
    let mut computer = Client::connect(&relay).await;

    computer.send(json!({"op": "post", "mailbox": mailbox.id, "data": "aa", "notify": true})).await;
    // Registering needs the read token, so nobody else can point a mailbox's pushes elsewhere.
    computer.send(json!({"op": "register_push", "token": mailbox.id, "push": target})).await;
    computer.send(json!({"op": "post", "mailbox": mailbox.id, "data": "aa", "notify": true})).await;
    computer.settled().await;
    assert!(relay.pushes.0.lock().unwrap().is_empty(), "nothing is registered for this mailbox yet");

    phone.send(json!({"op": "register_push", "token": mailbox.read_token, "push": target})).await;
    phone.send(json!({"op": "register_push", "token": mailbox.read_token, "push": {"platform": "carrier-pigeon", "device_token": "x"}})).await;
    assert_eq!(phone.next().await["event"], "error");
    computer.send(json!({"op": "post", "mailbox": mailbox.id, "data": "aa"})).await;
    computer.settled().await;
    assert!(relay.pushes.0.lock().unwrap().is_empty(), "the envelope did not ask for a push");

    computer.send(json!({"op": "post", "mailbox": mailbox.id, "data": "aa", "notify": true})).await;
    computer.settled().await;
    let sent = relay.pushes.0.lock().unwrap().clone();
    assert_eq!(sent, vec![PushTarget { platform: "apns".into(), device_token: "abc123".into(), sandbox: true }]);

    phone.send(json!({"op": "unregister_push", "token": mailbox.read_token})).await;
    phone.settled().await;
    computer.send(json!({"op": "post", "mailbox": mailbox.id, "data": "aa", "notify": true})).await;
    computer.settled().await;
    assert_eq!(relay.pushes.0.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_pairing_runs_through_the_relay_with_only_sealed_bytes_in_between() {
    let relay = relay(LONG).await;
    let (computer_key, phone_key) = (Identity::generate(), Identity::generate());
    let offer = PairingOffer::generate();
    let scanned = ScannedOffer::parse(&offer.code("wss://relay.example/v1", &computer_key, "Mac")).unwrap();
    let mut computer = Client::connect(&relay).await;
    let mut phone = Client::connect(&relay).await;
    computer.subscribe(&offer.inbox().read_token).await;
    phone.subscribe(&scanned.outbox().read_token).await;

    let (pending, hello) = scanned.hello(&phone_key, "Pixel").unwrap();
    phone.send(json!({"op": "post", "mailbox": scanned.inbox().id, "data": farloop_core::hex(&hello)})).await;
    let delivered = computer.next().await["data"].as_str().unwrap().to_owned();
    let (on_computer, welcome) = offer.accept(&computer_key, "wss://relay.example/v1", &farloop_core::unhex_bytes(&delivered).unwrap()).unwrap();
    computer.send(json!({"op": "post", "mailbox": offer.outbox().id, "data": farloop_core::hex(&welcome)})).await;
    let delivered = phone.next().await["data"].as_str().unwrap().to_owned();
    let on_phone = pending.finish(&farloop_core::unhex_bytes(&delivered).unwrap()).unwrap();

    assert_eq!(on_computer.to_phone(), on_phone.to_phone());
    assert_eq!(on_computer.peer_name, "Pixel");
}

#[tokio::test]
async fn push_registrations_survive_a_restart_and_envelopes_do_not() {
    let state = std::env::temp_dir().join(format!("farloop-relay-test-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&state);
    let mailbox = mailbox();
    let target = json!({"platform": "fcm", "device_token": "tok-1"});

    let start = |pushes: Arc<RecordingPusher>, state: std::path::PathBuf| async move {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/v1", listener.local_addr().unwrap());
        let serving = tokio::spawn(serve_stored(listener, pushes.clone(), LONG, Some(state)));
        (Relay { url, pushes }, serving)
    };

    let (first, serving) = start(Arc::new(RecordingPusher::default()), state.clone()).await;
    let mut phone = Client::connect(&first).await;
    phone.send(json!({"op": "register_push", "token": mailbox.read_token, "push": target})).await;
    phone.send(json!({"op": "post", "mailbox": mailbox.id, "data": "aa"})).await;
    phone.settled().await;
    serving.abort();

    // The file holds the mailbox ID and the push token, and not the read token or an envelope.
    let stored = std::fs::read_to_string(&state).unwrap();
    assert!(stored.contains(&mailbox.id) && stored.contains("tok-1"), "{stored}");
    assert!(!stored.contains(&mailbox.read_token) && !stored.contains("\"aa\""), "{stored}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&state).unwrap().permissions().mode() & 0o777, 0o600);
    }

    let (second, _serving) = start(Arc::new(RecordingPusher::default()), state.clone()).await;
    let mut computer = Client::connect(&second).await;
    computer.send(json!({"op": "post", "mailbox": mailbox.id, "data": "bb", "notify": true})).await;
    computer.settled().await;
    assert_eq!(second.pushes.0.lock().unwrap().len(), 1, "the registration came back from the file");
    let mut owner = Client::connect(&second).await;
    owner.subscribe(&mailbox.read_token).await;
    assert_eq!(owner.next().await["data"], "bb", "only the new envelope is there");
    owner.hears_nothing().await;

    owner.send(json!({"op": "unregister_push", "token": mailbox.read_token})).await;
    owner.settled().await;
    assert!(!std::fs::read_to_string(&state).unwrap().contains("tok-1"));
    let _ = std::fs::remove_file(&state);
}

#[tokio::test]
async fn a_private_relay_serves_only_the_listed_mailboxes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = Relay { url: format!("ws://{}/v1", listener.local_addr().unwrap()), pushes: Arc::default() };
    let allowed = Allowed::new();
    tokio::spawn(serve_private(listener, allowed.clone()));
    let (mine, strangers) = (mailbox(), mailbox());
    allowed.set([mine.id.clone()]);
    let refused = json!({"event": "error", "message": "not a mailbox this relay serves"});

    // Someone who found the address can neither leave anything nor wait for anything.
    let mut stranger = Client::connect(&relay).await;
    stranger.send(json!({"op": "post", "mailbox": strangers.id, "data": "c0ffee"})).await;
    assert_eq!(stranger.next().await, refused);
    stranger.send(json!({"op": "subscribe", "token": strangers.read_token})).await;
    assert_eq!(stranger.next().await, refused);
    let push = json!({"platform": "apns", "device_token": "abc"});
    stranger.send(json!({"op": "register_push", "token": strangers.read_token, "push": push})).await;
    assert_eq!(stranger.next().await, refused);

    // The listed mailbox works as on any relay.
    let mut phone = Client::connect(&relay).await;
    phone.subscribe(&mine.read_token).await;
    stranger.send(json!({"op": "post", "mailbox": mine.id, "data": "c0ffee"})).await;
    assert_eq!(phone.next().await["data"], "c0ffee");

    // Taken off the list, it stops at once.
    allowed.set([]);
    stranger.send(json!({"op": "post", "mailbox": mine.id, "data": "c0ffee"})).await;
    assert_eq!(stranger.next().await, refused);
    phone.hears_nothing().await;
}
