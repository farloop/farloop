//! A phone without a phone: the engine the real apps run, with a WebSocket around it.
//!
//! `farloop dev phone` runs it in a terminal, and the tests use it to play both a
//! well-behaved phone and one that sends things it should not. Everything the phone
//! decides happens in `farloop_core::PhoneEngine`; this file only moves frames, which is
//! all the apps do too.

use std::collections::VecDeque;
use std::time::Duration;

use farloop_core::{Pairing, PhoneEngine, SignIn};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

pub use farloop_core::PhoneEvent;

pub struct SimPhone {
    engine: PhoneEngine,
    relay: String,
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    heard: VecDeque<PhoneEvent>,
}

impl SimPhone {
    /// Pairs with the computer whose pairing code this is.
    pub async fn pair(code: &str, name: &str) -> Result<Self, String> {
        Self::pair_within(code, name, Duration::from_secs(20)).await
    }

    /// Pairs, giving the computer this long to answer.
    pub async fn pair_within(code: &str, name: &str, patience: Duration) -> Result<Self, String> {
        // The TLS library needs its backend chosen once per process.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let mut engine = PhoneEngine::new(None);
        engine.begin_pairing(code, name)?;
        let relay = engine.relays().into_iter().next().ok_or("the pairing code names no relay")?;
        let (socket, _) = timeout(Duration::from_secs(10), connect_async(&relay))
            .await
            .map_err(|_| "the relay did not answer".to_owned())?
            .map_err(|error| format!("could not reach the relay: {error}"))?;
        let mut phone = Self { engine, relay, socket, heard: VecDeque::new() };
        match timeout(patience, phone.next()).await {
            Ok(Some(PhoneEvent::Paired { .. })) => Ok(phone),
            Ok(Some(PhoneEvent::PairingFailed { reason })) => Err(reason),
            Ok(_) => Err("the relay connection ended".to_owned()),
            Err(_) => Err("the computer did not answer; is the code still on its screen?".to_owned()),
        }
    }

    /// The paired computer's name.
    pub fn computer(&self) -> String {
        self.engine.computers().into_iter().next().map(|computer| computer.name).unwrap_or_default()
    }

    pub fn pairing(&self) -> &Pairing {
        &self.engine.pairings()[0]
    }

    /// What to open for a browser login the computer asked for.
    pub fn sign_in(&self, attempt: &str) -> Option<SignIn> {
        self.engine.sign_in(attempt)
    }

    async fn flush(&mut self) -> Result<(), String> {
        for outgoing in self.engine.take_outgoing() {
            self.socket.send(Message::Text(outgoing.frame.into())).await.map_err(|error| format!("the relay connection failed: {error}"))?;
        }
        Ok(())
    }

    /// Waits for the next thing the computer says. `None` when the relay link is gone.
    pub async fn next(&mut self) -> Option<PhoneEvent> {
        loop {
            if let Some(event) = self.heard.pop_front() {
                return Some(event);
            }
            self.flush().await.ok()?;
            if let Message::Text(frame) = self.socket.next().await?.ok()? {
                let events = self.engine.received(&self.relay, &frame);
                self.heard.extend(events);
            }
        }
    }

    /// Sends the address the browser ended on, if it is this login's callback. This is
    /// what the apps do: a wrong one would end the login on the computer, so it never leaves.
    pub async fn callback(&mut self, attempt: &str, url: &str) -> Result<(), String> {
        self.engine.send_callback(attempt, url)?;
        self.flush().await
    }

    /// Sends whatever it is given, to play a phone that misbehaves.
    pub async fn callback_unchecked(&mut self, attempt: &str, url: &str) -> Result<(), String> {
        self.engine.send_callback_unchecked(attempt, url)?;
        self.flush().await
    }

    pub async fn deny(&mut self, attempt: &str) -> Result<(), String> {
        self.engine.deny(attempt)?;
        self.flush().await
    }

    /// Agrees to the machine a computer asked to add. Returns the machine's name.
    pub async fn accept_introduction(&mut self, attempt: &str) -> Result<String, String> {
        let name = self.engine.accept_introduction(attempt)?;
        self.flush().await?;
        Ok(name)
    }

    /// The names of the computers this phone knows, in the order they were added.
    pub fn computers(&self) -> Vec<String> {
        self.engine.computers().into_iter().map(|computer| computer.name).collect()
    }
}
