//! A connection to the relay, used by the daemon and by the simulated phone.
//!
//! It connects only while there is something to wait for or to send, reconnects by itself,
//! and passes envelopes through unopened: sealing and opening happen in `farloop-core`.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use farloop_core::{Mailbox, hex, unhex_bytes};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

/// An envelope collected from a mailbox this link subscribed to.
pub struct Incoming {
    pub mailbox: String,
    pub envelope: Vec<u8>,
}

enum Command {
    Subscribe(Mailbox),
    Unsubscribe(String),
    Post { mailbox: String, envelope: Vec<u8>, notify: bool },
}

#[derive(Clone)]
pub struct RelayLink {
    commands: mpsc::UnboundedSender<Command>,
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const KEEPALIVE: Duration = Duration::from_secs(25);
const FIRST_RETRY: Duration = Duration::from_millis(200);
const LONGEST_RETRY: Duration = Duration::from_secs(5);

impl RelayLink {
    /// Starts the link. Nothing is connected until the first subscribe or post. The link
    /// ends when every clone of it is dropped, or when the receiver is.
    pub fn start(url: String) -> (Self, mpsc::UnboundedReceiver<Incoming>) {
        // The TLS library needs its crypto backend chosen once per process, and panics on
        // the first `wss://` connection otherwise. An error only means it is already chosen.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let (commands, receiver) = mpsc::unbounded_channel();
        let (incoming, collected) = mpsc::unbounded_channel();
        tokio::spawn(run(url, receiver, incoming));
        (Self { commands }, collected)
    }

    pub fn subscribe(&self, mailbox: &Mailbox) {
        let _ = self.commands.send(Command::Subscribe(mailbox.clone()));
    }

    pub fn unsubscribe(&self, mailbox: &Mailbox) {
        let _ = self.commands.send(Command::Unsubscribe(mailbox.id.clone()));
    }

    /// Leaves an envelope in a mailbox. `notify` asks the relay to also send the
    /// content-free push registered for that mailbox.
    pub fn post(&self, mailbox: &Mailbox, envelope: Vec<u8>, notify: bool) {
        let _ = self.commands.send(Command::Post { mailbox: mailbox.id.clone(), envelope, notify });
    }
}

/// What the link wants from the relay, kept across reconnections.
#[derive(Default)]
struct Wanted {
    /// Mailbox ID to read token.
    subscriptions: HashMap<String, String>,
    unsent: VecDeque<String>,
}

impl Wanted {
    /// Records a command and returns the frame to send for it now, if connected.
    fn apply(&mut self, command: Command) -> String {
        match command {
            Command::Subscribe(mailbox) => {
                let frame = json!({"op": "subscribe", "token": mailbox.read_token}).to_string();
                self.subscriptions.insert(mailbox.id, mailbox.read_token);
                frame
            }
            Command::Unsubscribe(mailbox) => {
                self.subscriptions.remove(&mailbox);
                json!({"op": "unsubscribe", "mailbox": mailbox}).to_string()
            }
            Command::Post { mailbox, envelope, notify } => {
                let frame = json!({"op": "post", "mailbox": mailbox, "data": hex(&envelope), "notify": notify}).to_string();
                self.unsent.push_back(frame.clone());
                frame
            }
        }
    }

    fn is_idle(&self) -> bool {
        self.subscriptions.is_empty() && self.unsent.is_empty()
    }
}

async fn run(url: String, mut commands: mpsc::UnboundedReceiver<Command>, incoming: mpsc::UnboundedSender<Incoming>) {
    let mut wanted = Wanted::default();
    let mut retry = FIRST_RETRY;
    loop {
        // Stay away from the relay while there is nothing to do there.
        while wanted.is_idle() {
            match commands.recv().await {
                Some(command) => drop(wanted.apply(command)),
                None => return,
            }
        }
        let Ok(Ok((socket, _))) = timeout(CONNECT_TIMEOUT, connect_async(&url)).await else {
            sleep(retry).await;
            retry = (retry * 2).min(LONGEST_RETRY);
            continue;
        };
        retry = FIRST_RETRY;
        let (mut sink, mut stream) = socket.split();

        let mut opening: Vec<String> = wanted.subscriptions.values().map(|token| json!({"op": "subscribe", "token": token}).to_string()).collect();
        opening.extend(wanted.unsent.iter().cloned());
        let mut healthy = true;
        for frame in opening {
            healthy &= sink.send(Message::Text(frame.into())).await.is_ok();
        }
        if healthy {
            wanted.unsent.clear();
        }

        while healthy {
            tokio::select! {
                command = commands.recv() => {
                    let Some(command) = command else { return };
                    let frame = wanted.apply(command);
                    if sink.send(Message::Text(frame.into())).await.is_ok() {
                        wanted.unsent.clear();
                    } else {
                        healthy = false;
                    }
                    if wanted.is_idle() {
                        let _ = sink.close().await;
                        break;
                    }
                }
                frame = stream.next() => {
                    let Some(Ok(frame)) = frame else { break };
                    let Message::Text(text) = frame else { continue };
                    let Ok(event) = serde_json::from_str::<Value>(&text) else { continue };
                    let (Some("message"), Some(mailbox), Some(seq), Some(data)) =
                        (event["event"].as_str(), event["mailbox"].as_str(), event["seq"].as_u64(), event["data"].as_str())
                    else {
                        continue;
                    };
                    if !wanted.subscriptions.contains_key(mailbox) {
                        continue;
                    }
                    if let Some(envelope) = unhex_bytes(data)
                        && incoming.send(Incoming { mailbox: mailbox.to_owned(), envelope }).is_err()
                    {
                        return;
                    }
                    // Acknowledged once handed over: the relay can now forget it.
                    let ack = json!({"op": "ack", "mailbox": mailbox, "seq": seq}).to_string();
                    healthy = sink.send(Message::Text(ack.into())).await.is_ok();
                }
                _ = sleep(KEEPALIVE) => {
                    healthy = sink.send(Message::Ping(Vec::new().into())).await.is_ok();
                }
            }
        }
    }
}
