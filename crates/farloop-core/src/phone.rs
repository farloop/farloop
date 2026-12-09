//! The phone's side of Farloop, with no I/O in it. The iOS and Android apps run exactly
//! this: they move text frames between a WebSocket and this engine, show what it reports,
//! and store what it asks them to keep.
//!
//! The engine pairs, answers session hellos, reads each request with the same rule the
//! computer used, and lets a callback leave the phone only if it is that login's.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::device_code::DeviceCode;
use crate::link::{
    Identity, Mailbox, OutcomeKind, Pairing, PendingPairing, PhoneSession, ScannedOffer, SessionId, SignInRequest, ToComputer, ToPhone, clean_name,
    hex, peek, unhex_bytes,
};

/// Sessions kept at once. A login needs one; the cap bounds what a replayed hello can cost.
const MAX_SESSIONS: usize = 64;
/// Computers a phone keeps. Far more than anyone pairs; the cap bounds what a computer
/// that keeps introducing machines can make the phone store.
const MAX_COMPUTERS: usize = 64;

/// Where the relay should send the content-free push for this phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushAddress {
    /// `apns` or `fcm`.
    pub platform: String,
    pub device_token: String,
    #[serde(default)]
    pub sandbox: bool,
}

/// Everything the phone must keep between launches. It holds the phone's private key, so
/// the apps store it in the Keychain or behind the Keystore.
#[derive(Serialize, Deserialize)]
struct Saved {
    identity: Identity,
    #[serde(default)]
    computers: Vec<Pairing>,
    #[serde(default)]
    push: Option<PushAddress>,
}

/// A text frame to send to a relay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub relay: String,
    pub frame: String,
}

/// A paired computer, for the app's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computer {
    /// Stable for the life of the pairing; pass it to [`PhoneEngine::forget`].
    pub id: String,
    pub name: String,
    pub relay: String,
    /// The computer is its own relay, behind a tunnel. If the tunnel's address changes,
    /// the phone finds the computer again only by scanning a new code.
    pub hosted: bool,
    /// For a machine that showed no code of its own: the computer that introduced it.
    pub added_by: Option<String>,
}

/// What the engine reports to the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneEvent {
    Paired {
        computer: String,
    },
    PairingFailed {
        reason: String,
    },
    /// A browser login to sign in to. Details come from [`PhoneEngine::sign_in`].
    Request {
        attempt: String,
        computer: String,
        sign_in_host: String,
        cli: String,
        expires_in_seconds: u64,
    },
    /// A device-code login: show the code and open the page.
    Code {
        attempt: String,
        computer: String,
        host: String,
        user_code: String,
        verification_url: String,
        cli: String,
        expires_in_seconds: u64,
    },
    /// The callback the phone sent was not replayed.
    Refused {
        attempt: String,
        reason: String,
        is_final: bool,
    },
    /// A paired computer asks to add a machine that has no screen to show a code on.
    /// The person answers with [`PhoneEngine::accept_introduction`] or [`PhoneEngine::deny`].
    Introduction {
        attempt: String,
        /// The computer that asks.
        computer: String,
        /// The machine it wants added.
        name: String,
        expires_in_seconds: u64,
    },
    Outcome {
        attempt: String,
        result: OutcomeKind,
        detail: String,
    },
}

/// The name a request is shown under. Machines set up with one setup key share the name
/// the phone knows them by, so each says which it is, and that is shown beside it:
/// `agents (sandbox-7f3a)`. What a machine calls itself is cleaned and kept short, like
/// every name that comes from elsewhere.
fn shown_as(computer: &str, from: Option<&str>) -> String {
    let own: String = from.map(|name| clean_name(name.trim())).unwrap_or_default().chars().take(40).collect();
    if own.is_empty() || own.eq_ignore_ascii_case(computer) { computer.to_owned() } else { format!("{computer} ({own})") }
}

/// What the capture step needs: the page to open and where its last redirect will land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    pub authorize_url: String,
    pub sign_in_host: String,
    /// `localhost`, `127.0.0.1` or `[::1]`, as the redirect spells it.
    pub redirect_host: String,
    pub redirect_port: u16,
    pub redirect_path: String,
}

struct Live {
    session: PhoneSession,
    computer: String,
    to_computer: Mailbox,
    relay: String,
    sign_in: Option<SignInRequest>,
    /// The machine this session asks the phone to add, until the person has answered.
    introduction: Option<Pairing>,
    /// The computer has asked for something in this session. It may ask once.
    asked: bool,
    /// The machine this phone added in this session, by its id, until the computer has
    /// said how the question ended.
    added: Option<String>,
    /// What this phone has left in the computer's mailbox for this session. Sent again
    /// when the connection comes back, because a frame written to a connection that has
    /// silently died is lost. A second copy is harmless: the computer drops repeats.
    posted: Vec<Value>,
}

pub struct PhoneEngine {
    saved: Saved,
    pairing: Option<(ScannedOffer, PendingPairing, Vec<u8>)>,
    live: HashMap<SessionId, Live>,
    /// Session IDs in the order they were opened, to drop the oldest past the cap.
    opened: VecDeque<SessionId>,
    outgoing: VecDeque<Outgoing>,
}

impl PhoneEngine {
    /// Starts from what [`PhoneEngine::save`] returned earlier, or as a new phone.
    pub fn new(saved: Option<&str>) -> Self {
        let saved = saved.and_then(|json| serde_json::from_str::<Saved>(json).ok()).unwrap_or_else(|| Saved {
            identity: Identity::generate(),
            computers: Vec::new(),
            push: None,
        });
        Self { saved, pairing: None, live: HashMap::new(), opened: VecDeque::new(), outgoing: VecDeque::new() }
    }

    /// The state to store. Call after pairing, forgetting or a new push address.
    pub fn save(&self) -> String {
        serde_json::to_string(&self.saved).expect("the state always serialises")
    }

    pub fn computers(&self) -> Vec<Computer> {
        self.saved
            .computers
            .iter()
            .map(|pairing| Computer {
                id: hex(&pairing.peer_public()),
                name: pairing.peer_name.clone(),
                relay: pairing.relay.clone(),
                hosted: pairing.hosted,
                added_by: pairing.added_by.clone(),
            })
            .collect()
    }

    /// The pairings themselves, for the daemon's tests.
    pub fn pairings(&self) -> &[Pairing] {
        &self.saved.computers
    }

    pub fn forget(&mut self, computer_id: &str) {
        let (gone, kept): (Vec<Pairing>, Vec<Pairing>) =
            std::mem::take(&mut self.saved.computers).into_iter().partition(|pairing| hex(&pairing.peer_public()) == computer_id);
        self.saved.computers = kept;
        for pairing in gone {
            let mailbox = pairing.to_phone();
            self.send(&pairing.relay, json!({"op": "unregister_push", "token": mailbox.read_token}));
            self.send(&pairing.relay, json!({"op": "unsubscribe", "mailbox": mailbox.id}));
        }
    }

    /// Starts pairing with the computer whose QR code this is. Returns its name. The
    /// outcome arrives later as [`PhoneEvent::Paired`] or [`PhoneEvent::PairingFailed`].
    pub fn begin_pairing(&mut self, code: &str, phone_name: &str) -> Result<String, String> {
        let offer = ScannedOffer::parse(code).map_err(|error| error.to_string())?;
        let (pending, hello) = offer.hello(&self.saved.identity, phone_name).map_err(|error| error.to_string())?;
        let name = offer.computer_name.clone();
        let relay = offer.relay.clone();
        self.pairing = Some((offer, pending, hello));
        self.announce(&relay);
        Ok(name)
    }

    /// The name of the computer a pairing is waiting on, if one is.
    pub fn pairing_with(&self) -> Option<String> {
        self.pairing.as_ref().map(|(offer, ..)| offer.computer_name.clone())
    }

    /// Gives up a pairing the computer has not answered. Does nothing when none is waiting.
    pub fn cancel_pairing(&mut self) {
        if let Some((offer, ..)) = self.pairing.take() {
            self.send(&offer.relay, json!({"op": "unsubscribe", "mailbox": offer.outbox().id}));
        }
    }

    /// The relays to keep a connection to while the app is in use.
    pub fn relays(&self) -> Vec<String> {
        let mut relays: Vec<String> = self.saved.computers.iter().map(|pairing| pairing.relay.clone()).collect();
        relays.extend(self.pairing.iter().map(|(offer, ..)| offer.relay.clone()));
        relays.sort();
        relays.dedup();
        relays
    }

    /// Call when a connection to a relay is up. Queues everything that relay must be told
    /// again: which mailboxes to deliver, where to push, a pairing hello not yet answered,
    /// and what was sent for logins still under way.
    pub fn connected(&mut self, relay: &str) {
        self.announce(relay);
        let again: Vec<Value> =
            self.opened.iter().filter_map(|id| self.live.get(id)).filter(|live| live.relay == relay).flat_map(|live| live.posted.clone()).collect();
        for frame in again {
            self.send(relay, frame);
        }
    }

    /// Tells a relay which mailboxes to deliver and where to push.
    fn announce(&mut self, relay: &str) {
        let mut frames = Vec::new();
        if let Some((offer, _, hello)) = self.pairing.as_ref().filter(|(offer, ..)| offer.relay == relay) {
            frames.push(json!({"op": "subscribe", "token": offer.outbox().read_token}));
            frames.push(json!({"op": "post", "mailbox": offer.inbox().id, "data": hex(hello)}));
        }
        for pairing in self.saved.computers.iter().filter(|pairing| pairing.relay == relay) {
            let mailbox = pairing.to_phone();
            frames.push(json!({"op": "subscribe", "token": mailbox.read_token}));
            if let Some(push) = &self.saved.push {
                frames.push(json!({"op": "register_push", "token": mailbox.read_token, "push": push}));
            }
        }
        for frame in frames {
            self.send(relay, frame);
        }
    }

    /// Sets where pushes for this phone go, and tells every relay.
    pub fn set_push(&mut self, push: PushAddress) {
        if self.saved.push.as_ref() == Some(&push) {
            return;
        }
        self.saved.push = Some(push);
        for relay in self.relays() {
            self.announce(&relay);
        }
    }

    /// The frames to send now, in order.
    pub fn take_outgoing(&mut self) -> Vec<Outgoing> {
        self.outgoing.drain(..).collect()
    }

    /// A text frame arrived from a relay.
    pub fn received(&mut self, relay: &str, frame: &str) -> Vec<PhoneEvent> {
        let Ok(event) = serde_json::from_str::<Value>(frame) else { return Vec::new() };
        let (Some("message"), Some(mailbox), Some(seq), Some(data)) =
            (event["event"].as_str(), event["mailbox"].as_str(), event["seq"].as_u64(), event["data"].as_str())
        else {
            return Vec::new();
        };
        // Acknowledged whatever it holds, so the relay can forget it.
        self.send(relay, json!({"op": "ack", "mailbox": mailbox, "seq": seq}));
        let Some(envelope) = unhex_bytes(data) else { return Vec::new() };

        if self.pairing.as_ref().is_some_and(|(offer, ..)| offer.relay == relay && offer.outbox().id == mailbox) {
            return self.welcomed(&envelope);
        }
        let Some(pairing) = self.saved.computers.iter().find(|pairing| pairing.relay == relay && pairing.to_phone().id == mailbox).cloned() else {
            return Vec::new();
        };
        self.heard_from_computer(&pairing, &envelope).into_iter().collect()
    }

    /// The computer answered the pairing hello.
    fn welcomed(&mut self, welcome: &[u8]) -> Vec<PhoneEvent> {
        let Some((offer, pending, _)) = self.pairing.take() else { return Vec::new() };
        self.send(&offer.relay, json!({"op": "unsubscribe", "mailbox": offer.outbox().id}));
        match pending.finish(welcome) {
            Ok(pairing) => {
                let computer = pairing.peer_name.clone();
                // Pairing again with the same computer replaces the old pairing.
                self.saved.computers.retain(|known| known.peer_public() != pairing.peer_public());
                let relay = pairing.relay.clone();
                self.saved.computers.push(pairing);
                self.announce(&relay);
                vec![PhoneEvent::Paired { computer }]
            }
            Err(_) => vec![PhoneEvent::PairingFailed { reason: "the computer's answer was not valid; scan a new code".to_owned() }],
        }
    }

    fn heard_from_computer(&mut self, pairing: &Pairing, envelope: &[u8]) -> Option<PhoneEvent> {
        let (id, opens_session) = peek(envelope)?;
        let attempt = id.to_string();
        if opens_session {
            // A hello seen before is ignored: the relay may deliver one twice.
            if self.live.contains_key(&id) {
                return None;
            }
            let (session, welcome) = PhoneSession::accept(&self.saved.identity, &pairing.peer_public(), envelope).ok()?;
            let to_computer = pairing.to_computer(&id);
            let welcome = json!({"op": "post", "mailbox": to_computer.id, "data": hex(&welcome)});
            self.send(&pairing.relay, welcome.clone());
            self.live.insert(
                id,
                Live {
                    session,
                    computer: pairing.peer_name.clone(),
                    to_computer,
                    relay: pairing.relay.clone(),
                    sign_in: None,
                    introduction: None,
                    asked: false,
                    added: None,
                    posted: vec![welcome],
                },
            );
            self.opened.push_back(id);
            while self.opened.len() > MAX_SESSIONS {
                if let Some(oldest) = self.opened.pop_front() {
                    self.live.remove(&oldest);
                }
            }
            return None;
        }

        let live = self.live.get_mut(&id)?;
        let computer = live.computer.clone();
        let message = live.session.receive(envelope).ok()?;
        // A session carries one thing to decide. A computer that asks for a sign-in in a
        // session that already asked to add a machine, or the other way round, is told no.
        let asks = matches!(message, ToPhone::Request { .. } | ToPhone::Code { .. } | ToPhone::Introduce { .. });
        if asks && live.asked {
            let _ = self.tell(&attempt, &ToComputer::Deny);
            return None;
        }
        live.asked |= asks;
        match message {
            // The phone reads the URL itself. A computer cannot make it open anything but
            // a loopback login.
            ToPhone::Request { authorize_url, cli, expires_in_seconds, from } => {
                match SignInRequest::read(&authorize_url, &cli, expires_in_seconds) {
                    Ok(request) => {
                        let sign_in_host = request.login.sign_in_host.clone();
                        live.sign_in = Some(request);
                        let computer = shown_as(&computer, from.as_deref());
                        Some(PhoneEvent::Request { attempt, computer, sign_in_host, cli, expires_in_seconds })
                    }
                    Err(_) => {
                        let _ = self.tell(&attempt, &ToComputer::Deny);
                        None
                    }
                }
            }
            ToPhone::Code { verification_url, user_code, cli, expires_in_seconds, from } => match DeviceCode::read(&verification_url, &user_code) {
                Ok(code) => {
                    let computer = shown_as(&computer, from.as_deref());
                    Some(PhoneEvent::Code { attempt, computer, host: code.host, user_code, verification_url, cli, expires_in_seconds })
                }
                Err(_) => {
                    let _ = self.tell(&attempt, &ToComputer::Deny);
                    None
                }
            },
            ToPhone::Refused { reason, is_final } => Some(PhoneEvent::Refused { attempt, reason, is_final }),
            // The machine is reached through the asking computer's relay. One the phone
            // already knows, under the same key or the same mailboxes, is never replaced
            // this way, and neither is the phone's own key taken for a machine's.
            ToPhone::Introduce { name, public, root, expires_in_seconds } => {
                let machine = Pairing::introduced(&name, &public, &root, pairing).filter(|machine| {
                    machine.peer_public() != self.saved.identity.public()
                        && self.saved.computers.len() < MAX_COMPUTERS
                        && !self
                            .saved
                            .computers
                            .iter()
                            .any(|known| known.peer_public() == machine.peer_public() || known.to_phone() == machine.to_phone())
                });
                match machine {
                    Some(machine) => {
                        let name = machine.peer_name.clone();
                        live.introduction = Some(machine);
                        Some(PhoneEvent::Introduction { attempt, computer, name, expires_in_seconds })
                    }
                    None => {
                        let _ = self.tell(&attempt, &ToComputer::Deny);
                        None
                    }
                }
            }
            ToPhone::Outcome { result, detail } => {
                // A machine added at the person's word that the computer then does not
                // confirm (the question had just been taken back, or had run out) has no
                // setup key anywhere. Nothing could ever use it, so it is forgotten again.
                let unconfirmed = live.added.take().filter(|_| result != OutcomeKind::Accepted);
                self.live.remove(&id);
                self.opened.retain(|known| *known != id);
                if let Some(machine) = unconfirmed {
                    self.forget(&machine);
                }
                Some(PhoneEvent::Outcome { attempt, result, detail })
            }
        }
    }

    fn send(&mut self, relay: &str, frame: Value) {
        self.outgoing.push_back(Outgoing { relay: relay.to_owned(), frame: frame.to_string() });
    }

    fn tell(&mut self, attempt: &str, message: &ToComputer) -> Result<(), String> {
        let id = SessionId::parse(attempt).ok_or("not a login this phone knows")?;
        let live = self.live.get_mut(&id).ok_or("not a login this phone knows")?;
        let envelope = live.session.send(message).map_err(|error| error.to_string())?;
        let frame = json!({"op": "post", "mailbox": live.to_computer.id, "data": hex(&envelope)});
        live.posted.push(frame.clone());
        let relay = live.relay.clone();
        self.send(&relay, frame);
        Ok(())
    }

    /// What to open and where to listen for a browser login.
    pub fn sign_in(&self, attempt: &str) -> Option<SignIn> {
        let request = self.live.get(&SessionId::parse(attempt)?)?.sign_in.as_ref()?;
        Some(SignIn {
            authorize_url: request.login.authorize_url.clone(),
            sign_in_host: request.login.sign_in_host.clone(),
            redirect_host: request.login.redirect.host.as_str().to_owned(),
            redirect_port: request.login.redirect.port,
            redirect_path: request.login.redirect.path.clone(),
        })
    }

    /// Why an address the browser reached is not this login's callback, or `None` if it is.
    /// The phone's listener asks this for every request it gets and ignores what fails.
    pub fn callback_problem(&self, attempt: &str, url: &str) -> Option<String> {
        let request = SessionId::parse(attempt).and_then(|id| self.live.get(&id)).and_then(|live| live.sign_in.as_ref());
        match request {
            None => Some("not a login this phone knows".to_owned()),
            Some(request) => request.is_callback(url).err().map(|why| why.to_string()),
        }
    }

    /// Sends the callback to the computer, if it is this login's. A wrong one would end
    /// the login on the computer, so it never leaves the phone.
    pub fn send_callback(&mut self, attempt: &str, url: &str) -> Result<(), String> {
        if let Some(problem) = self.callback_problem(attempt, url) {
            return Err(format!("that is not this login's address: {problem}"));
        }
        self.send_callback_unchecked(attempt, url)
    }

    /// Sends whatever it is given. Only the tests use it, to play a phone that misbehaves.
    pub fn send_callback_unchecked(&mut self, attempt: &str, url: &str) -> Result<(), String> {
        self.tell(attempt, &ToComputer::Callback { url: url.to_owned() })
    }

    pub fn deny(&mut self, attempt: &str) -> Result<(), String> {
        if let Some(live) = SessionId::parse(attempt).and_then(|id| self.live.get_mut(&id)) {
            live.introduction = None;
        }
        self.tell(attempt, &ToComputer::Deny)
    }

    /// The person agreed to the machine a computer introduced. The phone keeps it as a
    /// computer of its own from now on and tells the computer that asked. Returns the
    /// machine's name. Call [`PhoneEngine::save`] afterwards, and again after the outcome
    /// that follows: if the computer does not confirm, the machine is forgotten again.
    pub fn accept_introduction(&mut self, attempt: &str) -> Result<String, String> {
        let id = SessionId::parse(attempt).ok_or("not a request this phone knows")?;
        let machine = self.live.get_mut(&id).and_then(|live| live.introduction.take()).ok_or("there is no machine to add for this request")?;
        // Checked again: another request may have added the same machine in between.
        if self.saved.computers.iter().any(|known| known.peer_public() == machine.peer_public() || known.to_phone() == machine.to_phone()) {
            let _ = self.tell(attempt, &ToComputer::Deny);
            return Err("this phone already knows that machine".to_owned());
        }
        let (name, relay, machine_id) = (machine.peer_name.clone(), machine.relay.clone(), hex(&machine.peer_public()));
        self.saved.computers.push(machine);
        if let Some(live) = self.live.get_mut(&id) {
            live.added = Some(machine_id);
        }
        self.announce(&relay);
        self.tell(attempt, &ToComputer::Introduced)?;
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{ComputerSession, Introduction, PairingOffer, SetupKey};

    const RELAY: &str = "wss://relay.farloop.dev/v1";
    const AUTHORIZE: &str =
        "https://claude.com/cai/oauth/authorize?response_type=code&redirect_uri=http%3A%2F%2Flocalhost%3A61412%2Fcallback&state=STATE-123";

    /// Plays the relay and the computer for one phone.
    struct World {
        computer: Identity,
        offer: PairingOffer,
        pairing: Option<Pairing>,
        phone: PhoneEngine,
        seq: u64,
    }

    impl World {
        fn new() -> Self {
            Self { computer: Identity::generate(), offer: PairingOffer::generate(), pairing: None, phone: PhoneEngine::new(None), seq: 0 }
        }

        /// A computer that is its own relay, behind a tunnel.
        fn behind_a_tunnel() -> Self {
            Self { offer: PairingOffer::generate().hosted(), ..Self::new() }
        }

        /// Opens a session, says one thing in it and returns what the phone showed and
        /// what it answered.
        fn ask(&mut self, message: &ToPhone) -> (Vec<PhoneEvent>, Option<ToComputer>) {
            let mut session = self.session();
            let shown = self.say(&mut session, message);
            (shown, self.heard(&mut session))
        }

        fn code(&self) -> String {
            self.offer.code(RELAY, &self.computer, "Sam's Mac")
        }

        /// What the phone posted to a mailbox, taken from its outgoing frames.
        fn posted(&mut self, mailbox: &Mailbox) -> Vec<Vec<u8>> {
            self.phone
                .take_outgoing()
                .into_iter()
                .filter_map(|outgoing| serde_json::from_str::<Value>(&outgoing.frame).ok())
                .filter(|frame| frame["op"] == "post" && frame["mailbox"] == mailbox.id.as_str())
                .filter_map(|frame| unhex_bytes(frame["data"].as_str()?))
                .collect()
        }

        fn deliver(&mut self, mailbox: &Mailbox, envelope: &[u8]) -> Vec<PhoneEvent> {
            self.seq += 1;
            let frame = json!({"event": "message", "mailbox": mailbox.id, "seq": self.seq, "data": hex(envelope)}).to_string();
            self.phone.received(RELAY, &frame)
        }

        fn pair(&mut self) {
            let code = self.code();
            assert_eq!(self.phone.begin_pairing(&code, "Pixel"), Ok("Sam's Mac".to_owned()));
            let hello = self.posted(&self.offer.inbox()).remove(0);
            let (pairing, welcome) = self.offer.accept(&self.computer, RELAY, &hello).unwrap();
            let outbox = self.offer.outbox();
            assert_eq!(self.deliver(&outbox, &welcome), vec![PhoneEvent::Paired { computer: "Sam's Mac".into() }]);
            self.pairing = Some(pairing);
        }

        /// Opens a session from the computer and returns its end of it.
        fn session(&mut self) -> ComputerSession {
            let pairing = self.pairing.clone().unwrap();
            let (mut session, hello) = ComputerSession::start(&self.computer, &pairing.peer_public(), SessionId::random()).unwrap();
            self.phone.take_outgoing();
            assert!(self.deliver(&pairing.to_phone(), &hello).is_empty());
            let welcome = self.posted(&pairing.to_computer(&session.id())).remove(0);
            assert_eq!(session.receive(&welcome), Ok(None));
            session
        }

        fn say(&mut self, session: &mut ComputerSession, message: &ToPhone) -> Vec<PhoneEvent> {
            let envelope = session.send(message).unwrap();
            let mailbox = self.pairing.as_ref().unwrap().to_phone();
            self.deliver(&mailbox, &envelope)
        }

        fn heard(&mut self, session: &mut ComputerSession) -> Option<ToComputer> {
            let mailbox = self.pairing.as_ref().unwrap().to_computer(&session.id());
            let envelope = self.posted(&mailbox).pop()?;
            session.receive(&envelope).unwrap()
        }
    }

    fn request() -> ToPhone {
        ToPhone::Request { authorize_url: AUTHORIZE.into(), cli: "claude auth login".into(), expires_in_seconds: 600, from: None }
    }

    fn introduce(name: &str, public: &[u8; 32], root: &[u8; 32]) -> ToPhone {
        ToPhone::Introduce { name: name.into(), public: hex(public), root: hex(root), expires_in_seconds: 300 }
    }

    #[test]
    fn a_machine_a_paired_computer_introduces_is_added_only_when_the_person_agrees() {
        let mut world = World::new();
        world.pair();
        let mut session = world.session();
        let machine = Introduction::generate("build-box").unwrap();
        let shown = world.say(&mut session, &machine.message(300));
        let [PhoneEvent::Introduction { attempt, computer, name, expires_in_seconds: 300 }] = shown.as_slice() else { panic!("{shown:?}") };
        assert_eq!((computer.as_str(), name.as_str()), ("Sam's Mac", "build-box"));
        // Being asked adds nothing and answers nothing.
        assert_eq!(world.phone.computers().len(), 1);
        assert_eq!(world.heard(&mut session), None);

        assert_eq!(world.phone.accept_introduction(attempt), Ok("build-box".to_owned()));
        let frames: Vec<Value> = world.phone.take_outgoing().iter().map(|outgoing| serde_json::from_str(&outgoing.frame).unwrap()).collect();
        let on_phone = world.phone.pairings()[1].clone();
        // The phone now listens for the machine, and tells the computer that asked.
        assert!(frames.iter().any(|frame| frame["op"] == "subscribe" && frame["token"] == on_phone.to_phone().read_token.as_str()));
        let told = frames.iter().find(|frame| frame["op"] == "post").and_then(|frame| unhex_bytes(frame["data"].as_str()?)).unwrap();
        assert_eq!(session.receive(&told), Ok(Some(ToComputer::Introduced)));
        let computers = world.phone.computers();
        assert_eq!(computers.len(), 2);
        assert_eq!(
            (computers[1].name.as_str(), computers[1].relay.as_str(), computers[1].added_by.as_deref()),
            ("build-box", RELAY, Some("Sam's Mac"))
        );
        assert_eq!(PhoneEngine::new(Some(&world.phone.save())).computers(), computers);
        // A second yes adds nothing more.
        assert!(world.phone.accept_introduction(attempt).is_err());
        assert_eq!(world.phone.computers().len(), 2);

        // The machine, set up from the key, is now a computer whose logins the phone shows.
        let key = SetupKey::parse(&machine.key(world.pairing.as_ref().unwrap()).unwrap()).unwrap();
        assert_eq!(key.pairing.to_phone(), on_phone.to_phone());
        let (mut from_machine, hello) = ComputerSession::start(&key.identity, &key.pairing.peer_public(), SessionId::random()).unwrap();
        assert!(world.deliver(&on_phone.to_phone(), &hello).is_empty());
        let welcome = world.posted(&on_phone.to_computer(&from_machine.id())).remove(0);
        assert_eq!(from_machine.receive(&welcome), Ok(None));
        let envelope = from_machine.send(&request()).unwrap();
        let shown = world.deliver(&on_phone.to_phone(), &envelope);
        assert!(matches!(shown.as_slice(), [PhoneEvent::Request { computer, .. }] if computer == "build-box"), "{shown:?}");
    }

    #[test]
    fn a_machine_that_is_declined_or_not_answered_in_time_is_not_added() {
        let mut world = World::new();
        world.pair();
        let machine = Introduction::generate("build-box").unwrap();

        let mut session = world.session();
        let shown = world.say(&mut session, &machine.message(300));
        let [PhoneEvent::Introduction { attempt, .. }] = shown.as_slice() else { panic!("{shown:?}") };
        world.phone.deny(attempt).unwrap();
        assert_eq!(world.heard(&mut session), Some(ToComputer::Deny));
        // A yes after the no adds nothing.
        assert!(world.phone.accept_introduction(attempt).is_err());

        let mut session = world.session();
        let shown = world.say(&mut session, &machine.message(300));
        let [PhoneEvent::Introduction { attempt, .. }] = shown.as_slice() else { panic!("{shown:?}") };
        let ended = world.say(&mut session, &ToPhone::Outcome { result: OutcomeKind::Expired, detail: "nobody answered in time".into() });
        assert!(matches!(ended.as_slice(), [PhoneEvent::Outcome { result: OutcomeKind::Expired, .. }]));
        assert!(world.phone.accept_introduction(attempt).is_err());

        assert_eq!(world.phone.computers().len(), 1);
        // A login's yes is not a machine's yes: a sign-in request cannot be accepted as one.
        let mut session = world.session();
        let shown = world.say(&mut session, &request());
        let [PhoneEvent::Request { attempt, .. }] = shown.as_slice() else { panic!("{shown:?}") };
        assert!(world.phone.accept_introduction(attempt).is_err());
        assert_eq!(world.phone.computers().len(), 1);
    }

    #[test]
    fn a_machine_the_computer_does_not_confirm_is_forgotten_again() {
        let mut world = World::new();
        world.pair();
        let machine = Introduction::generate("build-box").unwrap();
        // The person taps Add just as the computer takes the question back: the yes and
        // the "cancelled" cross on the way.
        for (ending, kept) in [(OutcomeKind::ListenerGone, 1), (OutcomeKind::Expired, 1), (OutcomeKind::Failed, 1), (OutcomeKind::Accepted, 2)] {
            let mut session = world.session();
            let shown = world.say(&mut session, &machine.message(300));
            let [PhoneEvent::Introduction { attempt, .. }] = shown.as_slice() else { panic!("{shown:?}") };
            world.phone.accept_introduction(attempt).unwrap();
            assert_eq!(world.phone.computers().len(), 2);
            let added = world.phone.pairings()[1].clone();
            world.phone.take_outgoing();
            let ended = world.say(&mut session, &ToPhone::Outcome { result: ending, detail: "how it ended".into() });
            assert!(matches!(ended.as_slice(), [PhoneEvent::Outcome { result, .. }] if *result == ending));
            assert_eq!(world.phone.computers().len(), kept, "{ending:?}");
            let frames: Vec<Value> = world.phone.take_outgoing().iter().map(|outgoing| serde_json::from_str(&outgoing.frame).unwrap()).collect();
            let let_go = frames.iter().any(|frame| frame["op"] == "unsubscribe" && frame["mailbox"] == added.to_phone().id.as_str());
            assert_eq!(let_go, kept == 1, "{ending:?}: {frames:?}");
            assert_eq!(PhoneEngine::new(Some(&world.phone.save())).computers().len(), kept);
        }
        // The computer that asked is never the one forgotten.
        assert_eq!(world.phone.computers()[0].name, "Sam's Mac");
    }

    #[test]
    fn an_introduction_cannot_replace_or_imitate_what_the_phone_knows() {
        let mut world = World::new();
        world.pair();
        let (computer, phone) = (world.computer.public(), PhoneEngine::new(Some(&world.phone.save())).saved.identity.public());
        let (key, root) = (Identity::generate().public(), [7u8; 32]);
        let refused = [
            // The asking computer itself, under a new name and new mailboxes.
            introduce("build-box", &computer, &root),
            // The phone's own key.
            introduce("build-box", &phone, &root),
            // No name once cleaned.
            introduce(" \u{7} ", &key, &root),
            // Not keys.
            ToPhone::Introduce { name: "build-box".into(), public: "abcd".into(), root: hex(&root), expires_in_seconds: 300 },
            ToPhone::Introduce { name: "build-box".into(), public: hex(&key), root: "zz".repeat(32), expires_in_seconds: 300 },
            ToPhone::Introduce { name: "build-box".into(), public: hex(&key).to_uppercase(), root: hex(&root), expires_in_seconds: 300 },
        ];
        for message in &refused {
            assert_eq!(world.ask(message), (Vec::new(), Some(ToComputer::Deny)), "{message:?}");
        }
        assert_eq!(world.phone.computers().len(), 1);

        // Once a machine is added, neither its key nor its mailboxes can be introduced again.
        let mut session = world.session();
        let shown = world.say(&mut session, &introduce("build-box", &key, &root));
        let [PhoneEvent::Introduction { attempt, .. }] = shown.as_slice() else { panic!("{shown:?}") };
        world.phone.accept_introduction(attempt).unwrap();
        for message in [introduce("other name", &key, &[8u8; 32]), introduce("other name", &Identity::generate().public(), &root)] {
            assert_eq!(world.ask(&message), (Vec::new(), Some(ToComputer::Deny)), "{message:?}");
        }
        assert_eq!(world.phone.computers().len(), 2);
        assert_eq!(world.phone.computers()[1].name, "build-box");
    }

    #[test]
    fn two_requests_for_the_same_machine_add_it_once() {
        let mut world = World::new();
        world.pair();
        let (key, root) = (Identity::generate().public(), [7u8; 32]);
        let mut attempts = Vec::new();
        for _ in 0..2 {
            let mut session = world.session();
            let shown = world.say(&mut session, &introduce("build-box", &key, &root));
            let [PhoneEvent::Introduction { attempt, .. }] = shown.as_slice() else { panic!("{shown:?}") };
            attempts.push(attempt.clone());
        }
        assert!(world.phone.accept_introduction(&attempts[0]).is_ok());
        assert!(world.phone.accept_introduction(&attempts[1]).is_err());
        assert_eq!(world.phone.computers().len(), 2);
    }

    #[test]
    fn a_computer_behind_its_own_tunnel_cannot_introduce_a_machine() {
        let mut world = World::behind_a_tunnel();
        world.pair();
        let machine = Introduction::generate("build-box").unwrap();
        assert_eq!(world.ask(&machine.message(300)), (Vec::new(), Some(ToComputer::Deny)));
        assert_eq!(world.phone.computers().len(), 1);
        // And that computer cannot make a key either.
        assert!(machine.key(world.pairing.as_ref().unwrap()).is_err());
    }

    #[test]
    fn every_session_is_answered_in_a_mailbox_of_its_own() {
        // Machines set up with one key share a pairing. Two of them asking at once must
        // not find each other's answers: the phone answers each where only it listens.
        let mut world = World::new();
        world.pair();
        let pairing = world.pairing.clone().unwrap();
        let (mut first, mut second) = (world.session(), world.session());
        assert_ne!(pairing.to_computer(&first.id()), pairing.to_computer(&second.id()));
        world.say(&mut first, &request());
        world.say(&mut second, &request());
        world.phone.take_outgoing();
        world.phone.deny(&second.id().to_string()).unwrap();
        // The no to the second is not in the first one's mailbox.
        let frames: Vec<Value> = world.phone.take_outgoing().iter().map(|outgoing| serde_json::from_str(&outgoing.frame).unwrap()).collect();
        let posts: Vec<&Value> = frames.iter().filter(|frame| frame["op"] == "post").collect();
        assert_eq!(posts.len(), 1);
        assert_eq!(posts[0]["mailbox"], pairing.to_computer(&second.id()).id.as_str());
        assert_ne!(posts[0]["mailbox"], pairing.to_computer(&first.id()).id.as_str());
        let envelope = unhex_bytes(posts[0]["data"].as_str().unwrap()).unwrap();
        assert_eq!(second.receive(&envelope), Ok(Some(ToComputer::Deny)));
        assert!(first.receive(&envelope).is_err());
    }

    #[test]
    fn a_machine_that_shares_a_key_is_shown_with_its_own_name() {
        let mut world = World::new();
        world.pair();
        let named = |from: Option<&str>| ToPhone::Request {
            authorize_url: AUTHORIZE.into(),
            cli: "claude auth login".into(),
            expires_in_seconds: 600,
            from: from.map(str::to_owned),
        };
        let shown = |world: &mut World, from: Option<&str>| -> String {
            let mut session = world.session();
            match world.say(&mut session, &named(from)).as_slice() {
                [PhoneEvent::Request { computer, .. }] => computer.clone(),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(shown(&mut world, None), "Sam's Mac");
        assert_eq!(shown(&mut world, Some("sandbox-7f3a")), "Sam's Mac (sandbox-7f3a)");
        // Nothing is added when the machine has nothing to add, and what it calls itself
        // is cleaned and cut like any name from elsewhere.
        assert_eq!(shown(&mut world, Some("sam's mac")), "Sam's Mac");
        assert_eq!(shown(&mut world, Some(" \u{1b} ")), "Sam's Mac");
        assert_eq!(shown(&mut world, Some("box\u{7}\n-1")), "Sam's Mac (box-1)");
        assert_eq!(shown(&mut world, Some(&"x".repeat(300))), format!("Sam's Mac ({})", "x".repeat(40)));
    }

    #[test]
    fn a_session_asks_for_one_thing() {
        let mut world = World::new();
        world.pair();
        let machine = Introduction::generate("build-box").unwrap();

        // A sign-in first: the machine asked for after it is refused without being shown.
        let mut session = world.session();
        let shown = world.say(&mut session, &request());
        let [PhoneEvent::Request { attempt, .. }] = shown.as_slice() else { panic!("{shown:?}") };
        assert!(world.say(&mut session, &machine.message(300)).is_empty());
        assert_eq!(world.heard(&mut session), Some(ToComputer::Deny));
        assert!(world.phone.accept_introduction(attempt).is_err());

        // A machine first: the sign-in asked for after it is refused, and opens nothing.
        let mut session = world.session();
        let shown = world.say(&mut session, &machine.message(300));
        let [PhoneEvent::Introduction { attempt, .. }] = shown.as_slice() else { panic!("{shown:?}") };
        assert!(world.say(&mut session, &request()).is_empty());
        assert_eq!(world.heard(&mut session), Some(ToComputer::Deny));
        assert_eq!(world.phone.sign_in(attempt), None);
        assert_eq!(world.phone.computers().len(), 1);
    }

    #[test]
    fn the_phone_keeps_a_bounded_number_of_computers() {
        let mut world = World::new();
        world.pair();
        for number in 1..MAX_COMPUTERS {
            let mut session = world.session();
            let shown = world.say(&mut session, &introduce(&format!("box {number}"), &Identity::generate().public(), &[number as u8; 32]));
            let [PhoneEvent::Introduction { attempt, .. }] = shown.as_slice() else { panic!("{shown:?}") };
            world.phone.accept_introduction(attempt).unwrap();
        }
        assert_eq!(world.phone.computers().len(), MAX_COMPUTERS);
        assert_eq!(world.ask(&introduce("one too many", &Identity::generate().public(), &[200u8; 32])), (Vec::new(), Some(ToComputer::Deny)));
    }

    #[test]
    fn pairing_is_kept_across_launches() {
        let mut world = World::new();
        world.pair();
        let computers = world.phone.computers();
        assert_eq!(computers.len(), 1);
        assert_eq!((computers[0].name.as_str(), computers[0].relay.as_str()), ("Sam's Mac", RELAY));

        let mut relaunched = PhoneEngine::new(Some(&world.phone.save()));
        assert_eq!(relaunched.computers(), computers);
        assert_eq!(relaunched.relays(), vec![RELAY.to_owned()]);
        // On connecting, it asks for its mailbox again.
        relaunched.connected(RELAY);
        let token = world.pairing.as_ref().unwrap().to_phone().read_token;
        assert!(relaunched.take_outgoing().iter().any(|outgoing| outgoing.frame.contains(&token) && outgoing.frame.contains("subscribe")));

        relaunched.forget(&computers[0].id);
        assert!(relaunched.computers().is_empty());
        assert!(PhoneEngine::new(Some(&relaunched.save())).computers().is_empty());
    }

    #[test]
    fn a_bad_pairing_code_or_answer_does_not_pair() {
        let mut world = World::new();
        assert!(world.phone.begin_pairing("https://evil.example/pair", "Pixel").is_err());
        assert!(world.phone.relays().is_empty());

        let code = world.code();
        world.phone.begin_pairing(&code, "Pixel").unwrap();
        let outbox = world.offer.outbox();
        let events = world.deliver(&outbox, &[2u8; 80]);
        assert!(matches!(events[..], [PhoneEvent::PairingFailed { .. }]), "{events:?}");
        assert!(world.phone.computers().is_empty());
    }

    #[test]
    fn a_pairing_nobody_answers_can_be_given_up() {
        let mut world = World::new();
        let code = world.code();
        world.phone.begin_pairing(&code, "Pixel").unwrap();
        assert_eq!(world.phone.pairing_with().as_deref(), Some("Sam's Mac"));
        assert_eq!(world.phone.relays(), vec![RELAY.to_owned()]);
        let hello = world.posted(&world.offer.inbox()).remove(0);

        world.phone.cancel_pairing();
        assert_eq!(world.phone.pairing_with(), None);
        assert!(world.phone.relays().is_empty());
        let outbox = world.offer.outbox();
        let told: Vec<String> = world.phone.take_outgoing().into_iter().map(|outgoing| outgoing.frame).collect();
        assert!(told.iter().any(|frame| frame.contains("unsubscribe") && frame.contains(&outbox.id)), "{told:?}");

        // The computer's answer arriving afterwards pairs nothing.
        let (_, welcome) = world.offer.accept(&world.computer, RELAY, &hello).unwrap();
        assert!(world.deliver(&outbox, &welcome).is_empty());
        assert!(world.phone.computers().is_empty());
    }

    #[test]
    fn scanning_a_new_code_from_a_paired_computer_replaces_its_address() {
        const TUNNEL: &str = "wss://quiet-river-example.trycloudflare.com/v1";
        const MOVED: &str = "wss://other-words-example.trycloudflare.com/v1";
        let computer = Identity::generate();
        let mut phone = PhoneEngine::new(None);
        let mut seq = 0;
        for address in [TUNNEL, MOVED] {
            let offer = PairingOffer::generate().hosted();
            phone.begin_pairing(&offer.code(address, &computer, "Sam's Mac"), "Pixel").unwrap();
            let hello = phone
                .take_outgoing()
                .into_iter()
                .filter_map(|outgoing| serde_json::from_str::<Value>(&outgoing.frame).ok())
                .find(|frame| frame["op"] == "post")
                .and_then(|frame| unhex_bytes(frame["data"].as_str()?))
                .unwrap();
            let (_, welcome) = offer.accept(&computer, address, &hello).unwrap();
            seq += 1;
            let frame = json!({"event": "message", "mailbox": offer.outbox().id, "seq": seq, "data": hex(&welcome)}).to_string();
            assert_eq!(phone.received(address, &frame), vec![PhoneEvent::Paired { computer: "Sam's Mac".into() }]);
        }
        let computers = phone.computers();
        assert_eq!(computers.len(), 1, "one computer, not two");
        assert_eq!(computers[0].relay, MOVED);
        assert!(computers[0].hosted);
        assert_eq!(phone.relays(), vec![MOVED.to_owned()]);
    }

    #[test]
    fn a_login_request_is_shown_and_its_callback_sent() {
        let mut world = World::new();
        world.pair();
        let mut session = world.session();
        let events = world.say(&mut session, &request());
        let attempt = session.id().to_string();
        assert_eq!(
            events,
            vec![PhoneEvent::Request {
                attempt: attempt.clone(),
                computer: "Sam's Mac".into(),
                sign_in_host: "claude.com".into(),
                cli: "claude auth login".into(),
                expires_in_seconds: 600
            }]
        );
        let sign_in = world.phone.sign_in(&attempt).unwrap();
        assert_eq!((sign_in.redirect_host.as_str(), sign_in.redirect_port, sign_in.redirect_path.as_str()), ("localhost", 61412, "/callback"));
        assert_eq!(sign_in.authorize_url, AUTHORIZE);

        let callback = "http://localhost:61412/callback?code=C&state=STATE-123";
        assert_eq!(world.phone.callback_problem(&attempt, callback), None);
        world.phone.send_callback(&attempt, callback).unwrap();
        assert_eq!(world.heard(&mut session), Some(ToComputer::Callback { url: callback.into() }));

        let outcome = ToPhone::Outcome { result: OutcomeKind::Accepted, detail: "ok".into() };
        assert_eq!(
            world.say(&mut session, &outcome),
            vec![PhoneEvent::Outcome { attempt: attempt.clone(), result: OutcomeKind::Accepted, detail: "ok".into() }]
        );
        // The login is over on the phone too.
        assert!(world.phone.sign_in(&attempt).is_none());
        assert!(world.phone.send_callback_unchecked(&attempt, callback).is_err());
    }

    #[test]
    fn a_wrong_callback_never_leaves_the_phone() {
        let mut world = World::new();
        world.pair();
        let mut session = world.session();
        world.say(&mut session, &request());
        let attempt = session.id().to_string();
        for wrong in [
            "http://localhost:61412/callback?code=C&state=other",
            "http://localhost:61412/favicon.ico",
            "http://localhost:61413/callback?code=C&state=STATE-123",
            "http://127.0.0.1:61412/callback?code=C&state=STATE-123",
            "",
        ] {
            assert!(world.phone.callback_problem(&attempt, wrong).is_some(), "{wrong}");
            assert!(world.phone.send_callback(&attempt, wrong).is_err(), "{wrong}");
        }
        assert_eq!(world.heard(&mut session), None);
        assert!(world.phone.send_callback("not an attempt", "http://localhost:61412/callback?code=C&state=STATE-123").is_err());
    }

    #[test]
    fn a_computer_cannot_make_the_phone_open_anything_else() {
        let mut world = World::new();
        world.pair();
        for message in [
            ToPhone::Request { authorize_url: "https://evil.example/phish".into(), cli: "x".into(), expires_in_seconds: 600, from: None },
            ToPhone::Request {
                authorize_url: "https://id.example/a?response_type=code&redirect_uri=https://evil.example/cb&state=s".into(),
                cli: "x".into(),
                expires_in_seconds: 600,
                from: None,
            },
            ToPhone::Code {
                verification_url: "http://github.com/login/device".into(),
                user_code: "ABCD-1234".into(),
                cli: "x".into(),
                expires_in_seconds: 600,
                from: None,
            },
            ToPhone::Code {
                verification_url: "javascript:alert(1)".into(),
                user_code: "ABCD-1234".into(),
                cli: "x".into(),
                expires_in_seconds: 600,
                from: None,
            },
        ] {
            let mut session = world.session();
            assert!(world.say(&mut session, &message).is_empty(), "{message:?}");
            assert_eq!(world.heard(&mut session), Some(ToComputer::Deny), "{message:?}");
        }
    }

    #[test]
    fn a_device_code_is_shown() {
        let mut world = World::new();
        world.pair();
        let mut session = world.session();
        let code = ToPhone::Code {
            verification_url: "https://github.com/login/device".into(),
            user_code: "1A2B-3C4D".into(),
            cli: "gh auth login".into(),
            expires_in_seconds: 600,
            from: None,
        };
        let events = world.say(&mut session, &code);
        assert_eq!(
            events,
            vec![PhoneEvent::Code {
                attempt: session.id().to_string(),
                computer: "Sam's Mac".into(),
                host: "github.com".into(),
                user_code: "1A2B-3C4D".into(),
                verification_url: "https://github.com/login/device".into(),
                cli: "gh auth login".into(),
                expires_in_seconds: 600
            }]
        );
        world.phone.deny(&session.id().to_string()).unwrap();
        assert_eq!(world.heard(&mut session), Some(ToComputer::Deny));
    }

    #[test]
    fn only_the_paired_computer_is_heard() {
        let mut world = World::new();
        world.pair();
        let pairing = world.pairing.clone().unwrap();
        // A stranger who learned the mailbox's ID and the phone's public key.
        let stranger = Identity::generate();
        let (asked, hello) = ComputerSession::start(&stranger, &pairing.peer_public(), SessionId::random()).unwrap();
        world.phone.take_outgoing();
        assert!(world.deliver(&pairing.to_phone(), &hello).is_empty());
        assert!(world.phone.take_outgoing().iter().all(|outgoing| !outgoing.frame.contains("\"post\"")), "the phone answered a stranger's hello");
        assert!(world.posted(&pairing.to_computer(&asked.id())).is_empty());
        assert!(world.deliver(&pairing.to_phone(), b"junk").is_empty());
        // Frames for mailboxes the phone does not own, and non-frames, are ignored.
        let other = PairingOffer::generate().inbox();
        assert!(world.deliver(&other, &hello).is_empty());
        assert!(world.phone.received(RELAY, "not json").is_empty());
        assert!(
            world
                .phone
                .received(
                    "wss://other.example/v1",
                    &json!({"event": "message", "mailbox": pairing.to_phone().id, "seq": 1, "data": "00"}).to_string()
                )
                .is_empty()
        );
    }

    #[test]
    fn a_repeated_hello_opens_one_session() {
        let mut world = World::new();
        world.pair();
        let pairing = world.pairing.clone().unwrap();
        let (asked, hello) = ComputerSession::start(&world.computer, &pairing.peer_public(), SessionId::random()).unwrap();
        world.phone.take_outgoing();
        world.deliver(&pairing.to_phone(), &hello);
        assert_eq!(world.posted(&pairing.to_computer(&asked.id())).len(), 1);
        world.deliver(&pairing.to_phone(), &hello);
        assert!(world.posted(&pairing.to_computer(&asked.id())).is_empty());
    }

    #[test]
    fn what_was_sent_for_a_login_is_sent_again_when_the_connection_returns() {
        let mut world = World::new();
        world.pair();
        let mut session = world.session();
        world.say(&mut session, &request());
        let attempt = session.id().to_string();
        let callback = "http://localhost:61412/callback?code=C&state=STATE-123";
        world.phone.send_callback(&attempt, callback).unwrap();
        // The frames go to a connection that has silently died: the computer gets nothing.
        world.phone.take_outgoing();

        // On reconnecting, the welcome and the callback are posted again.
        world.phone.connected(RELAY);
        let mailbox = world.pairing.as_ref().unwrap().to_computer(&session.id());
        let again = world.posted(&mailbox);
        assert_eq!(again.len(), 2);
        // The computer already has the welcome and ignores the copy; the callback arrives.
        assert!(session.receive(&again[0]).is_err());
        assert_eq!(session.receive(&again[1]), Ok(Some(ToComputer::Callback { url: callback.into() })));
        // A third copy is dropped as a repeat.
        world.phone.connected(RELAY);
        let third = world.posted(&mailbox);
        assert!(session.receive(&third[1]).is_err());

        // Once the login is over nothing is repeated.
        world.say(&mut session, &ToPhone::Outcome { result: OutcomeKind::Accepted, detail: "ok".into() });
        world.phone.take_outgoing();
        world.phone.connected(RELAY);
        assert!(world.posted(&mailbox).is_empty());
    }

    #[test]
    fn the_push_address_is_registered_for_every_computer_and_kept() {
        let mut world = World::new();
        world.pair();
        world.phone.take_outgoing();
        let push = PushAddress { platform: "apns".into(), device_token: "abc123".into(), sandbox: true };
        world.phone.set_push(push.clone());
        let token = world.pairing.as_ref().unwrap().to_phone().read_token;
        let frames = world.phone.take_outgoing();
        assert!(
            frames
                .iter()
                .any(|outgoing| outgoing.frame.contains("register_push") && outgoing.frame.contains(&token) && outgoing.frame.contains("abc123"))
        );
        // Setting the same address again says nothing new.
        world.phone.set_push(push);
        assert!(world.phone.take_outgoing().is_empty());
        let mut relaunched = PhoneEngine::new(Some(&world.phone.save()));
        relaunched.connected(RELAY);
        assert!(relaunched.take_outgoing().iter().any(|outgoing| outgoing.frame.contains("register_push")));
    }
}
