//! Everything that travels between the computer and the phone, sealed so that the relay
//! in the middle learns nothing from it.
//!
//! Two Noise handshakes, both through the `snow` library:
//!
//! * Pairing, once: `IKpsk1`. The phone starts it with the computer's public key and a
//!   one-time secret, both read from the QR code on the computer's screen. The secret is
//!   mixed into the first message, so the computer knows from that message alone that
//!   the phone saw the code. (With `psk2` it would not: the first message would open
//!   for anyone who knows the computer's public key.)
//! * A session per login attempt: `KK`, between the two keys exchanged at pairing. The
//!   authorize URL is sent only after the handshake, so it has forward secrecy.
//!
//! This module does no I/O. It turns messages into envelopes (opaque bytes for the relay)
//! and back.

use std::fmt;

use blake2::{Blake2s256, Digest};
use serde::{Deserialize, Serialize};
use snow::params::DHChoice;
use snow::resolvers::{CryptoResolver, DefaultResolver};
use snow::{Builder, HandshakeState, StatelessTransportState};
use zeroize::Zeroize;

use crate::callback::{CallbackRejected, check_callback};
use crate::login::{LoginRequest, NotALogin};
use crate::text::query_pairs;

const PAIRING_PATTERN: &str = "Noise_IKpsk1_25519_ChaChaPoly_BLAKE2s";
const SESSION_PATTERN: &str = "Noise_KK_25519_ChaChaPoly_BLAKE2s";
const PAIRING_PROLOGUE: &[u8] = b"farloop/1 pairing";
const SESSION_PROLOGUE: &[u8] = b"farloop/1 session";

/// Envelope kinds, the first byte of every envelope.
const PAIR_HELLO: u8 = 1;
const PAIR_WELCOME: u8 = 2;
const SESSION_HELLO: u8 = 3;
const SESSION_WELCOME: u8 = 4;
const MESSAGE: u8 = 5;

const ID_LEN: usize = 16;
const HEADER_LEN: usize = 1 + ID_LEN;
const TAG_LEN: usize = 16;
/// Sealed messages are padded to a multiple of this, so their size says little about
/// which service a login is for.
const PADDING_STEP: usize = 2048;
/// The largest envelope the relay takes.
pub const MAX_ENVELOPE_LEN: usize = 16 * 1024;
const MAX_NAME_LEN: usize = 64;
/// Far longer than any real relay address, and short enough for a setup key's one-byte length.
const MAX_RELAY_LEN: usize = 200;
/// How a setup key starts. The digit is the version of what follows.
const SETUP_KEY_PREFIX: &str = "flkey1_";
const SETUP_KEY_CHECK: &[u8] = b"farloop/1 setup key";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// Not an envelope of the kind expected at this point.
    Unexpected,
    /// The envelope belongs to another session.
    WrongSession,
    /// Decryption or the handshake failed: wrong keys, wrong secret, or altered bytes.
    Sealed,
    /// The counter is not higher than the last one seen: a repeated or reordered envelope.
    Replayed,
    /// Decrypted correctly but is not a message this version understands.
    Unreadable,
    TooLarge,
    /// The pairing code is not one this version can read.
    BadPairingCode(&'static str),
    /// The setup key is not one this version can read.
    BadSetupKey(&'static str),
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Unexpected => f.write_str("an unexpected envelope"),
            LinkError::WrongSession => f.write_str("an envelope for another session"),
            LinkError::Sealed => f.write_str("the envelope could not be opened"),
            LinkError::Replayed => f.write_str("a repeated envelope"),
            LinkError::Unreadable => f.write_str("an unreadable message"),
            LinkError::TooLarge => f.write_str("the message is too large"),
            LinkError::BadPairingCode(why) => write!(f, "the pairing code is not valid: {why}"),
            LinkError::BadSetupKey(why) => write!(f, "the setup key is not valid: {why}"),
        }
    }
}

impl From<snow::Error> for LinkError {
    fn from(_: snow::Error) -> Self {
        LinkError::Sealed
    }
}

// MARK: Small helpers

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != 2 * N || !text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    let mut bytes = [0u8; N];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * index..2 * index + 2], 16).ok()?;
    }
    Some(bytes)
}

/// Hex of any even length, as envelopes travel through the relay.
pub fn unhex_bytes(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    (0..text.len() / 2).map(|index| u8::from_str_radix(&text[2 * index..2 * index + 2], 16).ok()).collect()
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the system's random number generator works");
    bytes
}

/// Hashes parts with their lengths, so no two different lists of parts collide.
fn hash(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Blake2s256::new();
    for part in parts {
        hasher.update((part.len() as u32).to_be_bytes());
        hasher.update(part);
    }
    hasher.finalize().into()
}

// MARK: Keys and mailboxes

/// A device's long-term key pair, made once and kept on that device.
#[derive(Clone, Serialize, Deserialize)]
pub struct Identity {
    private: String,
    public: String,
}

impl Identity {
    pub fn generate() -> Self {
        let pair = Builder::new(SESSION_PATTERN.parse().expect("a valid pattern")).generate_keypair().expect("key generation works");
        let identity = Self { private: hex(&pair.private), public: hex(&pair.public) };
        let mut private = pair.private;
        private.zeroize();
        identity
    }

    /// The key pair a private key belongs to. The public half is computed, never taken
    /// on trust, so a pair read from a setup key cannot be mismatched.
    fn from_private(private: &[u8; 32]) -> Option<Self> {
        let mut dh = DefaultResolver.resolve_dh(&DHChoice::Curve25519)?;
        dh.set(private);
        Some(Self { private: hex(private), public: hex(dh.pubkey()) })
    }

    pub fn public(&self) -> [u8; 32] {
        unhex(&self.public).unwrap_or([0; 32])
    }

    fn private(&self) -> [u8; 32] {
        unhex(&self.private).unwrap_or([0; 32])
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Identity({}…)", &self.public[..8.min(self.public.len())])
    }
}

/// A place on the relay where sealed envelopes wait. Anyone who knows the ID can leave
/// one; only who knows the read token can collect them. The relay stores the ID only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mailbox {
    pub id: String,
    pub read_token: String,
}

impl Mailbox {
    fn derive(root: &[u8; 32], label: &str) -> Self {
        let token = hash(&[b"farloop/1 mailbox token", label.as_bytes(), root]);
        Self { id: hex(&hash(&[b"farloop/1 mailbox id", &token])), read_token: hex(&token) }
    }
}

/// What the relay computes to check that a read token opens a mailbox.
pub fn mailbox_id_for(read_token: &str) -> Option<String> {
    let token = unhex::<32>(read_token)?;
    Some(hex(&hash(&[b"farloop/1 mailbox id", &token])))
}

// MARK: Messages

/// How a login attempt ended. Shared by the daemon's local protocol and the phone's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeKind {
    /// The CLI's listener took the callback.
    Accepted,
    /// The CLI's listener answered the callback with an error.
    Rejected,
    /// The callback was sent and no answer could be read.
    Failed,
    Denied,
    Expired,
    /// The CLI stopped waiting: it finished in the local browser, or gave up.
    ListenerGone,
}

/// What the computer tells the phone inside a session.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToPhone {
    Request {
        authorize_url: String,
        /// The program that is waiting, as the computer sees it: `claude auth login`.
        cli: String,
        expires_in_seconds: u64,
        /// Which machine asks, by its own name, when several machines were set up with
        /// one setup key and share the name the phone knows them by.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
    },
    /// A device-code login. There is no callback: the person types this code on that page
    /// and the CLI notices by itself.
    Code {
        verification_url: String,
        user_code: String,
        cli: String,
        expires_in_seconds: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<String>,
    },
    /// The callback the phone sent was not replayed.
    Refused {
        reason: String,
        #[serde(rename = "final")]
        is_final: bool,
    },
    /// This computer asks the phone to take on another machine: one with no screen to
    /// show a pairing code on. The person decides on the phone. `public` is the machine's
    /// key and `root` what its mailboxes are derived from, both as hex.
    Introduce {
        name: String,
        public: String,
        root: String,
        expires_in_seconds: u64,
    },
    Outcome {
        result: OutcomeKind,
        detail: String,
    },
}

/// What the phone tells the computer inside a session.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToComputer {
    Callback {
        url: String,
    },
    Deny,
    /// The person agreed to the machine an `introduce` named, and the phone now knows it.
    Introduced,
}

impl fmt::Debug for ToPhone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ToPhone::Request { cli, .. } => write!(f, "Request({cli})"),
            ToPhone::Code { cli, .. } => write!(f, "Code({cli})"),
            ToPhone::Refused { reason, is_final } => write!(f, "Refused({reason}, final={is_final})"),
            ToPhone::Introduce { name, .. } => write!(f, "Introduce({name})"),
            ToPhone::Outcome { result, detail } => write!(f, "Outcome({result:?}, {detail})"),
        }
    }
}

impl fmt::Debug for ToComputer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ToComputer::Callback { .. } => "Callback",
            ToComputer::Deny => "Deny",
            ToComputer::Introduced => "Introduced",
        })
    }
}

/// A sign-in request as the phone must treat it: the phone reads the URL itself with
/// the same rule the computer used, and trusts nothing else about where it leads.
#[derive(Debug, Clone)]
pub struct SignInRequest {
    pub login: LoginRequest,
    pub cli: String,
    pub expires_in_seconds: u64,
}

impl SignInRequest {
    pub fn read(authorize_url: &str, cli: &str, expires_in_seconds: u64) -> Result<Self, NotALogin> {
        Ok(Self { login: LoginRequest::parse(authorize_url)?, cli: cli.to_owned(), expires_in_seconds })
    }

    /// Whether a URL the phone's browser reached is this login's callback. The phone
    /// sends back only what passes, because a wrong one would end the login on the computer.
    pub fn is_callback(&self, url: &str) -> Result<(), CallbackRejected> {
        check_callback(&self.login.redirect, &self.login.state, url).map(|_| ())
    }
}

// MARK: Envelopes

/// Names one session, and with it one login attempt.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId(pub [u8; ID_LEN]);

impl SessionId {
    pub fn random() -> Self {
        Self(random())
    }

    pub fn parse(text: &str) -> Option<Self> {
        unhex(text).map(Self)
    }
}

impl fmt::Display for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

impl fmt::Debug for SessionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SessionId({self})")
    }
}

/// The session an envelope belongs to and whether it opens one, readable without any key.
/// The phone uses this to route what it collects from its mailbox.
pub fn peek(envelope: &[u8]) -> Option<(SessionId, bool)> {
    let id = envelope.get(1..HEADER_LEN)?.try_into().ok()?;
    matches!(envelope[0], SESSION_HELLO | SESSION_WELCOME | MESSAGE).then_some((SessionId(id), envelope[0] == SESSION_HELLO))
}

fn envelope(kind: u8, id: &[u8; ID_LEN], body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(HEADER_LEN + body.len());
    bytes.push(kind);
    bytes.extend_from_slice(id);
    bytes.extend_from_slice(body);
    bytes
}

fn open_envelope(bytes: &[u8], kind: u8) -> Result<(&[u8; ID_LEN], &[u8]), LinkError> {
    if bytes.len() > MAX_ENVELOPE_LEN {
        return Err(LinkError::TooLarge);
    }
    if bytes.len() < HEADER_LEN || bytes[0] != kind {
        return Err(LinkError::Unexpected);
    }
    Ok((bytes[1..HEADER_LEN].try_into().expect("sixteen bytes"), &bytes[HEADER_LEN..]))
}

/// Length, then the bytes, then zeros up to the next padding step.
fn pad(plain: &[u8]) -> Result<Vec<u8>, LinkError> {
    let padded_len = (4 + plain.len()).div_ceil(PADDING_STEP) * PADDING_STEP;
    if HEADER_LEN + 8 + padded_len + TAG_LEN > MAX_ENVELOPE_LEN {
        return Err(LinkError::TooLarge);
    }
    let mut padded = Vec::with_capacity(padded_len);
    padded.extend_from_slice(&(plain.len() as u32).to_be_bytes());
    padded.extend_from_slice(plain);
    padded.resize(padded_len, 0);
    Ok(padded)
}

fn unpad(padded: &[u8]) -> Result<&[u8], LinkError> {
    let len = u32::from_be_bytes(padded.get(..4).ok_or(LinkError::Unreadable)?.try_into().expect("four bytes")) as usize;
    padded.get(4..4 + len).ok_or(LinkError::Unreadable)
}

/// The two-way sealed channel a finished session handshake leaves behind.
struct Channel {
    id: SessionId,
    transport: StatelessTransportState,
    sent: u64,
    highest_received: Option<u64>,
}

impl Channel {
    fn seal<T: Serialize>(&mut self, message: &T) -> Result<Vec<u8>, LinkError> {
        let mut json = serde_json::to_vec(message).map_err(|_| LinkError::Unreadable)?;
        let padded = pad(&json);
        json.zeroize();
        let mut padded = padded?;
        let mut sealed = vec![0u8; padded.len() + TAG_LEN];
        let written = self.transport.write_message(self.sent, &padded, &mut sealed);
        padded.zeroize();
        sealed.truncate(written?);
        let mut body = self.sent.to_be_bytes().to_vec();
        body.extend_from_slice(&sealed);
        self.sent += 1;
        Ok(envelope(MESSAGE, &self.id.0, &body))
    }

    fn open<T: for<'de> Deserialize<'de>>(&mut self, bytes: &[u8]) -> Result<T, LinkError> {
        let (id, body) = open_envelope(bytes, MESSAGE)?;
        if *id != self.id.0 {
            return Err(LinkError::WrongSession);
        }
        let counter = u64::from_be_bytes(body.get(..8).ok_or(LinkError::Unexpected)?.try_into().expect("eight bytes"));
        if self.highest_received.is_some_and(|highest| counter <= highest) {
            return Err(LinkError::Replayed);
        }
        let mut padded = vec![0u8; body.len()];
        let read = self.transport.read_message(counter, &body[8..], &mut padded)?;
        // Only now is the envelope known to be genuine, so only now does the counter move.
        self.highest_received = Some(counter);
        let message = unpad(&padded[..read]).and_then(|json| serde_json::from_slice(json).map_err(|_| LinkError::Unreadable));
        padded.zeroize();
        message
    }
}

fn session_handshake(me: &Identity, peer: &[u8; 32], id: &SessionId, initiator: bool) -> Result<HandshakeState, LinkError> {
    let mut private = me.private();
    let prologue = [SESSION_PROLOGUE, &id.0].concat();
    let builder =
        Builder::new(SESSION_PATTERN.parse().expect("a valid pattern")).local_private_key(&private)?.remote_public_key(peer)?.prologue(&prologue)?;
    let handshake = if initiator { builder.build_initiator() } else { builder.build_responder() };
    private.zeroize();
    Ok(handshake?)
}

// MARK: Sessions

/// The computer's end of one login attempt's session.
pub struct ComputerSession {
    id: SessionId,
    handshake: Option<Box<HandshakeState>>,
    channel: Option<Channel>,
}

impl ComputerSession {
    /// Starts a session with the paired phone. Returns the hello envelope to leave in the
    /// phone's mailbox. Nothing about the login is in it.
    pub fn start(me: &Identity, phone: &[u8; 32], id: SessionId) -> Result<(Self, Vec<u8>), LinkError> {
        let mut handshake = session_handshake(me, phone, &id, true)?;
        let mut hello = [0u8; 256];
        let written = handshake.write_message(&[], &mut hello)?;
        Ok((Self { id, handshake: Some(Box::new(handshake)), channel: None }, envelope(SESSION_HELLO, &id.0, &hello[..written])))
    }

    pub fn id(&self) -> SessionId {
        self.id
    }

    /// True once the phone has answered the hello and messages can be sent.
    pub fn is_open(&self) -> bool {
        self.channel.is_some()
    }

    /// Takes an envelope from the phone. `None` means the phone's welcome arrived and the
    /// session is now open.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<Option<ToComputer>, LinkError> {
        if let Some(channel) = &mut self.channel {
            return channel.open(bytes).map(Some);
        }
        let (id, body) = open_envelope(bytes, SESSION_WELCOME)?;
        if *id != self.id.0 {
            return Err(LinkError::WrongSession);
        }
        // The library consumes the handshake as it reads, so a welcome that does not open
        // ends the session. Only the paired phone and the relay can leave one here, and the
        // relay can stop a session anyway by dropping its envelopes.
        let mut handshake = self.handshake.take().ok_or(LinkError::Unexpected)?;
        handshake.read_message(body, &mut [0u8; 256])?;
        let transport = handshake.into_stateless_transport_mode()?;
        self.channel = Some(Channel { id: self.id, transport, sent: 0, highest_received: None });
        Ok(None)
    }

    pub fn send(&mut self, message: &ToPhone) -> Result<Vec<u8>, LinkError> {
        self.channel.as_mut().ok_or(LinkError::Unexpected)?.seal(message)
    }
}

/// The phone's end of one login attempt's session.
pub struct PhoneSession {
    channel: Channel,
}

impl PhoneSession {
    /// Answers the computer's hello. Returns the welcome envelope to leave in the
    /// computer's mailbox.
    pub fn accept(me: &Identity, computer: &[u8; 32], hello: &[u8]) -> Result<(Self, Vec<u8>), LinkError> {
        let (id, body) = open_envelope(hello, SESSION_HELLO)?;
        let id = SessionId(*id);
        let mut handshake = session_handshake(me, computer, &id, false)?;
        handshake.read_message(body, &mut [0u8; 256])?;
        let mut welcome = [0u8; 256];
        let written = handshake.write_message(&[], &mut welcome)?;
        let transport = handshake.into_stateless_transport_mode()?;
        let channel = Channel { id, transport, sent: 0, highest_received: None };
        Ok((Self { channel }, envelope(SESSION_WELCOME, &id.0, &welcome[..written])))
    }

    pub fn id(&self) -> SessionId {
        self.channel.id
    }

    pub fn receive(&mut self, bytes: &[u8]) -> Result<ToPhone, LinkError> {
        self.channel.open(bytes)
    }

    pub fn send(&mut self, message: &ToComputer) -> Result<Vec<u8>, LinkError> {
        self.channel.seal(message)
    }
}

// MARK: Pairing

/// What both devices keep after pairing.
#[derive(Clone, Serialize, Deserialize)]
pub struct Pairing {
    /// The other device's name, for showing to the person.
    pub peer_name: String,
    peer_public: String,
    /// Known to both devices and never sent: the mailboxes are derived from it.
    root: String,
    pub relay: String,
    /// True when the relay is the computer itself, reached through a tunnel. Then the
    /// address lasts only as long as the tunnel does.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hosted: bool,
    /// On the phone, for a machine that was not paired by its own code: the name of the
    /// computer that introduced it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_by: Option<String>,
    /// On a machine set up with a setup key. Other machines may have been set up with the
    /// same key, so this one says which it is each time it asks the phone.
    #[serde(default, skip_serializing_if = "is_false")]
    pub from_key: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Pairing {
    pub fn peer_public(&self) -> [u8; 32] {
        unhex(&self.peer_public).unwrap_or([0; 32])
    }

    fn root(&self) -> [u8; 32] {
        unhex(&self.root).unwrap_or([0; 32])
    }

    /// Where the computer leaves envelopes for the phone.
    pub fn to_phone(&self) -> Mailbox {
        Mailbox::derive(&self.root(), "to phone")
    }

    /// Where the phone leaves envelopes for the computer, for one session. Every session
    /// has a mailbox of its own. Machines set up with the same setup key share everything
    /// else, and with one mailbox for all of them each would collect, and acknowledge
    /// away, the answers meant for another.
    pub fn to_computer(&self, session: &SessionId) -> Mailbox {
        Mailbox::derive(&self.root(), &format!("to computer {session}"))
    }

    /// The phone's pairing with a machine that a paired computer introduced. The machine
    /// is reached through the introducer's relay and no other: the message cannot name
    /// one. `None` when the key or the root is not 32 bytes of hex, when the name is
    /// empty, or when the introducer is its own relay behind a tunnel, whose address
    /// would not outlast it.
    pub fn introduced(name: &str, public: &str, root: &str, introducer: &Pairing) -> Option<Self> {
        let name = clean_name(name.trim());
        let (public, root) = (unhex::<32>(public)?, unhex::<32>(root)?);
        if name.is_empty() || introducer.hosted {
            return None;
        }
        Some(Self {
            peer_name: name,
            peer_public: hex(&public),
            root: hex(&root),
            relay: introducer.relay.clone(),
            hosted: false,
            added_by: Some(introducer.peer_name.clone()),
            from_key: false,
        })
    }
}

impl fmt::Debug for Pairing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Pairing({})", self.peer_name)
    }
}

/// Whether a device may connect to this relay address. The relay sees only sealed bytes,
/// but its address still decides where a device connects: encrypted, or plain only on
/// this same machine for development.
fn relay_is_acceptable(relay: &str) -> bool {
    let local = ["ws://127.0.0.1:", "ws://localhost:", "ws://[::1]:"].iter().any(|prefix| relay.starts_with(prefix));
    (relay.starts_with("wss://") || local) && relay.len() <= MAX_RELAY_LEN && relay.bytes().all(|b| b.is_ascii_graphic())
}

pub(crate) fn clean_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !c.is_control()).collect();
    let mut end = clean.len().min(MAX_NAME_LEN);
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    clean[..end].to_owned()
}

fn pairing_handshake(me: &Identity, computer: Option<&[u8; 32]>, secret: &[u8; 32]) -> Result<HandshakeState, LinkError> {
    let mut private = me.private();
    let builder =
        Builder::new(PAIRING_PATTERN.parse().expect("a valid pattern")).local_private_key(&private)?.prologue(PAIRING_PROLOGUE)?.psk(1, secret)?;
    let handshake = match computer {
        Some(computer) => builder.remote_public_key(computer)?.build_initiator(),
        None => builder.build_responder(),
    };
    private.zeroize();
    Ok(handshake?)
}

/// The computer's side of pairing: the one-time secret behind the QR code.
pub struct PairingOffer {
    secret: [u8; 32],
    hosted: bool,
}

impl PairingOffer {
    pub fn generate() -> Self {
        Self { secret: random(), hosted: false }
    }

    /// Marks the offer as one where the computer is its own relay, behind a tunnel. The
    /// phone is told, so that it can say the right thing when the address stops working.
    pub fn hosted(mut self) -> Self {
        self.hosted = true;
        self
    }

    /// The text of the QR code. It holds the secret, so it is shown and never stored.
    pub fn code(&self, relay: &str, me: &Identity, computer_name: &str) -> String {
        let encode = |text: &str| -> String {
            text.bytes()
                .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
                .collect()
        };
        let hosted = if self.hosted { "&h=1" } else { "" };
        format!(
            "farloop:pair?v=1&k={}&s={}&r={}&n={}{hosted}",
            hex(&me.public()),
            hex(&self.secret),
            encode(relay),
            encode(&clean_name(computer_name))
        )
    }

    /// Where the phone leaves its hello.
    pub fn inbox(&self) -> Mailbox {
        Mailbox::derive(&self.secret, "pairing to computer")
    }

    /// Where the computer leaves its welcome.
    pub fn outbox(&self) -> Mailbox {
        Mailbox::derive(&self.secret, "pairing to phone")
    }

    /// Takes the phone's hello. Succeeds only for a phone that knows this offer's secret
    /// and addressed this computer's key. Returns the pairing and the welcome envelope.
    pub fn accept(&self, me: &Identity, relay: &str, hello: &[u8]) -> Result<(Pairing, Vec<u8>), LinkError> {
        let (id, body) = open_envelope(hello, PAIR_HELLO)?;
        let mut handshake = pairing_handshake(me, None, &self.secret)?;
        let mut name = [0u8; 256];
        let read = handshake.read_message(body, &mut name)?;
        let phone_name = clean_name(std::str::from_utf8(&name[..read]).map_err(|_| LinkError::Unreadable)?);
        let phone_public: [u8; 32] = handshake.get_remote_static().and_then(|key| key.try_into().ok()).ok_or(LinkError::Sealed)?;
        let mut welcome = [0u8; 256];
        let written = handshake.write_message(&[], &mut welcome)?;
        let root: [u8; 32] = handshake.get_handshake_hash().try_into().map_err(|_| LinkError::Sealed)?;
        let pairing = Pairing {
            peer_name: phone_name,
            peer_public: hex(&phone_public),
            root: hex(&root),
            relay: relay.to_owned(),
            hosted: self.hosted,
            added_by: None,
            from_key: false,
        };
        Ok((pairing, envelope(PAIR_WELCOME, id, &welcome[..written])))
    }
}

/// The phone's side of pairing: what it read from the QR code.
pub struct ScannedOffer {
    pub relay: String,
    pub computer_name: String,
    /// The computer is its own relay, behind a tunnel.
    pub hosted: bool,
    computer_public: [u8; 32],
    secret: [u8; 32],
}

impl ScannedOffer {
    pub fn parse(code: &str) -> Result<Self, LinkError> {
        let query = code.strip_prefix("farloop:pair?").ok_or(LinkError::BadPairingCode("it is not a Farloop pairing code"))?;
        let pairs = query_pairs(query).ok_or(LinkError::BadPairingCode("it is not validly encoded"))?;
        let field = |name: &str| pairs.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str());
        if field("v") != Some("1") {
            return Err(LinkError::BadPairingCode("it is from another version of Farloop"));
        }
        let computer_public = field("k").and_then(unhex).ok_or(LinkError::BadPairingCode("the computer's key is missing"))?;
        let secret = field("s").and_then(unhex).ok_or(LinkError::BadPairingCode("the secret is missing"))?;
        let relay = field("r").ok_or(LinkError::BadPairingCode("the relay address is missing"))?;
        if !relay_is_acceptable(relay) {
            return Err(LinkError::BadPairingCode("the relay address is not wss://"));
        }
        Ok(Self {
            relay: relay.to_owned(),
            computer_name: clean_name(field("n").unwrap_or("a computer")),
            hosted: field("h") == Some("1"),
            computer_public,
            secret,
        })
    }

    pub fn inbox(&self) -> Mailbox {
        Mailbox::derive(&self.secret, "pairing to computer")
    }

    pub fn outbox(&self) -> Mailbox {
        Mailbox::derive(&self.secret, "pairing to phone")
    }

    /// Starts pairing. Returns the hello envelope to leave in the offer's inbox.
    pub fn hello(&self, me: &Identity, phone_name: &str) -> Result<(PendingPairing, Vec<u8>), LinkError> {
        let mut handshake = pairing_handshake(me, Some(&self.computer_public), &self.secret)?;
        let mut hello = [0u8; 512];
        let written = handshake.write_message(clean_name(phone_name).as_bytes(), &mut hello)?;
        let pending = PendingPairing {
            handshake: Box::new(handshake),
            relay: self.relay.clone(),
            hosted: self.hosted,
            computer_name: self.computer_name.clone(),
            computer_public: self.computer_public,
        };
        Ok((pending, envelope(PAIR_HELLO, &random(), &hello[..written])))
    }
}

/// A pairing the phone started and the computer has not answered yet.
pub struct PendingPairing {
    handshake: Box<HandshakeState>,
    relay: String,
    hosted: bool,
    computer_name: String,
    computer_public: [u8; 32],
}

impl PendingPairing {
    /// Takes the computer's welcome. Succeeds only if it comes from the computer whose
    /// key was in the QR code.
    pub fn finish(mut self, welcome: &[u8]) -> Result<Pairing, LinkError> {
        let (_, body) = open_envelope(welcome, PAIR_WELCOME)?;
        self.handshake.read_message(body, &mut [0u8; 256])?;
        let root: [u8; 32] = self.handshake.get_handshake_hash().try_into().map_err(|_| LinkError::Sealed)?;
        Ok(Pairing {
            peer_name: self.computer_name,
            peer_public: hex(&self.computer_public),
            root: hex(&root),
            relay: self.relay,
            hosted: self.hosted,
            added_by: None,
            from_key: false,
        })
    }
}

// MARK: Setup keys

/// A machine with no screen, being introduced to the phone by a computer the phone
/// already knows. That computer makes the machine's key pair and the root of its
/// mailboxes, tells the phone about them inside a sealed session, and, once the person
/// has agreed on the phone, hands everything to the machine as one line of text: the
/// setup key. Nothing here is stored on the computer that made it.
pub struct Introduction {
    identity: Identity,
    root: [u8; 32],
    name: String,
}

impl Introduction {
    /// `None` when the name is empty once control characters and outer spaces are gone.
    pub fn generate(name: &str) -> Option<Self> {
        let name = clean_name(name.trim());
        (!name.is_empty()).then(|| Self { identity: Identity::generate(), root: random(), name })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The machine's public key as hex: how the phone and this computer name it.
    pub fn id(&self) -> String {
        hex(&self.identity.public())
    }

    /// What the phone is asked.
    pub fn message(&self, expires_in_seconds: u64) -> ToPhone {
        ToPhone::Introduce { name: self.name.clone(), public: self.id(), root: hex(&self.root), expires_in_seconds }
    }

    /// The setup key. `with_phone` is this computer's own pairing: the machine reaches
    /// the same phone through the same relay. The text holds the machine's private key,
    /// so it is shown once and never stored.
    pub fn key(&self, with_phone: &Pairing) -> Result<String, LinkError> {
        if with_phone.hosted {
            return Err(LinkError::BadSetupKey("the relay is this computer itself"));
        }
        let mut private = self.identity.private();
        let key = seal_setup_key(&private, &with_phone.peer_public(), &self.root, &with_phone.relay, &self.name, &with_phone.peer_name);
        private.zeroize();
        key
    }
}

impl fmt::Debug for Introduction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Introduction({})", self.name)
    }
}

/// The text of a setup key: the machine's private key, the phone's public key, the root,
/// then the relay, the machine's name and the phone's name each behind a one-byte length,
/// then four bytes of a hash of all that, which catch a key cut short when it was pasted.
fn seal_setup_key(private: &[u8; 32], phone: &[u8; 32], root: &[u8; 32], relay: &str, name: &str, phone_name: &str) -> Result<String, LinkError> {
    if !relay_is_acceptable(relay) {
        return Err(LinkError::BadSetupKey("the relay address is not wss://"));
    }
    let mut body = Vec::with_capacity(3 * 32 + relay.len() + name.len() + phone_name.len() + 7);
    body.extend_from_slice(private);
    body.extend_from_slice(phone);
    body.extend_from_slice(root);
    for text in [relay, name, phone_name] {
        let length = u8::try_from(text.len()).map_err(|_| LinkError::TooLarge)?;
        body.push(length);
        body.extend_from_slice(text.as_bytes());
    }
    let check = hash(&[SETUP_KEY_CHECK, &body]);
    body.extend_from_slice(&check[..4]);
    let key = format!("{SETUP_KEY_PREFIX}{}", base64url(&body));
    body.zeroize();
    Ok(key)
}

/// What a machine reads from a setup key: who it is, and its pairing with the phone.
pub struct SetupKey {
    pub identity: Identity,
    pub pairing: Pairing,
    /// The name the machine was given when the key was made.
    pub machine_name: String,
}

impl SetupKey {
    pub fn parse(text: &str) -> Result<Self, LinkError> {
        let encoded = text.strip_prefix(SETUP_KEY_PREFIX).ok_or(LinkError::BadSetupKey("it is not a Farloop setup key"))?;
        let mut body = unbase64url(encoded).ok_or(LinkError::BadSetupKey("it is not validly encoded"))?;
        let key = Self::read(&body);
        body.zeroize();
        key
    }

    fn read(body: &[u8]) -> Result<Self, LinkError> {
        let cut = LinkError::BadSetupKey("it is cut short or altered; copy all of it again");
        if body.len() < 3 * 32 + 3 + 4 {
            return Err(cut);
        }
        let (content, check) = body.split_at(body.len() - 4);
        if hash(&[SETUP_KEY_CHECK, content])[..4] != *check {
            return Err(cut);
        }
        let key = |index: usize| -> [u8; 32] { content[32 * index..32 * (index + 1)].try_into().expect("32 bytes") };
        let (mut private, phone, root) = (key(0), key(1), key(2));
        let mut rest = &content[3 * 32..];
        let mut text = || -> Option<String> {
            let (&length, tail) = rest.split_first()?;
            let (value, tail) = tail.split_at_checked(length as usize)?;
            rest = tail;
            String::from_utf8(value.to_vec()).ok()
        };
        let (Some(relay), Some(machine_name), Some(phone_name)) = (text(), text(), text()) else {
            private.zeroize();
            return Err(cut);
        };
        let identity = Identity::from_private(&private);
        private.zeroize();
        if !rest.is_empty() {
            return Err(cut);
        }
        if !relay_is_acceptable(&relay) {
            return Err(LinkError::BadSetupKey("the relay address is not wss://"));
        }
        let identity = identity.ok_or(LinkError::Sealed)?;
        if identity.public() == phone {
            return Err(LinkError::BadSetupKey("it names the machine itself as the phone"));
        }
        let pairing = Pairing {
            peer_name: clean_name(&phone_name),
            peer_public: hex(&phone),
            root: hex(&root),
            relay,
            hosted: false,
            added_by: None,
            from_key: true,
        };
        Ok(Self { identity, pairing, machine_name: clean_name(&machine_name) })
    }
}

impl fmt::Debug for SetupKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SetupKey({})", self.machine_name)
    }
}

const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64 with the URL alphabet and no padding: a setup key is one unbroken word that
/// survives a shell, a YAML file and a double click.
fn base64url(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let bits = chunk.iter().fold(0u32, |bits, &byte| (bits << 8) | u32::from(byte)) << (8 * (3 - chunk.len()));
        for index in 0..=chunk.len() {
            text.push(BASE64URL[(bits >> (18 - 6 * index)) as usize & 63] as char);
        }
    }
    text
}

/// Reads only what [`base64url`] writes: no padding, no other alphabet, no spare bits
/// set. Every value has exactly one text.
fn unbase64url(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3 + 2);
    for chunk in text.as_bytes().chunks(4) {
        if chunk.len() == 1 {
            return None;
        }
        let mut bits = 0u32;
        for &letter in chunk {
            bits = (bits << 6) | BASE64URL.iter().position(|&known| known == letter)? as u32;
        }
        bits <<= 6 * (4 - chunk.len());
        let whole = chunk.len() - 1;
        if bits & ((1 << (8 * (3 - whole))) - 1) != 0 {
            return None;
        }
        bytes.extend_from_slice(&bits.to_be_bytes()[1..=whole]);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELAY: &str = "wss://relay.farloop.dev/v1";
    const AUTHORIZE: &str =
        "https://claude.com/cai/oauth/authorize?response_type=code&redirect_uri=http%3A%2F%2Flocalhost%3A61412%2Fcallback&state=STATE-123";

    struct Pair {
        computer: Identity,
        phone: Identity,
        on_computer: Pairing,
        on_phone: Pairing,
    }

    fn paired() -> Pair {
        let (computer, phone) = (Identity::generate(), Identity::generate());
        let offer = PairingOffer::generate();
        let scanned = ScannedOffer::parse(&offer.code(RELAY, &computer, "Sam's MacBook")).unwrap();
        let (pending, hello) = scanned.hello(&phone, "Pixel 8").unwrap();
        let (on_computer, welcome) = offer.accept(&computer, RELAY, &hello).unwrap();
        let on_phone = pending.finish(&welcome).unwrap();
        Pair { computer, phone, on_computer, on_phone }
    }

    fn session(pair: &Pair) -> (ComputerSession, PhoneSession) {
        let (mut computer, hello) = ComputerSession::start(&pair.computer, &pair.on_computer.peer_public(), SessionId::random()).unwrap();
        let (phone, welcome) = PhoneSession::accept(&pair.phone, &pair.on_phone.peer_public(), &hello).unwrap();
        assert_eq!(computer.receive(&welcome), Ok(None));
        (computer, phone)
    }

    fn request() -> ToPhone {
        ToPhone::Request { authorize_url: AUTHORIZE.into(), cli: "claude auth login".into(), expires_in_seconds: 600, from: None }
    }

    #[test]
    fn pairing_gives_both_devices_the_same_mailboxes_and_each_others_keys() {
        let pair = paired();
        assert_eq!(pair.on_computer.peer_name, "Pixel 8");
        assert_eq!(pair.on_phone.peer_name, "Sam's MacBook");
        assert_eq!(pair.on_computer.peer_public(), pair.phone.public());
        assert_eq!(pair.on_phone.peer_public(), pair.computer.public());
        assert_eq!(pair.on_computer.to_phone(), pair.on_phone.to_phone());
        // The computer's mailbox is one per session: both sides derive the same one from
        // the session's id, and no two sessions share one.
        let (session, other) = (SessionId::random(), SessionId::random());
        assert_eq!(pair.on_computer.to_computer(&session), pair.on_phone.to_computer(&session));
        assert_ne!(pair.on_computer.to_computer(&session), pair.on_computer.to_computer(&other));
        assert_ne!(pair.on_computer.to_phone(), pair.on_computer.to_computer(&session));
        assert_eq!(pair.on_phone.relay, RELAY);
    }

    #[test]
    fn a_setup_key_makes_a_machine_the_phone_can_be_told_about() {
        let pair = paired();
        let machine = Introduction::generate("  build-box\n").unwrap();
        assert_eq!(machine.name(), "build-box");
        let ToPhone::Introduce { name, public, root, expires_in_seconds: 300 } = machine.message(300) else { panic!() };
        let on_phone = Pairing::introduced(&name, &public, &root, &pair.on_phone).unwrap();
        assert_eq!((on_phone.peer_name.as_str(), on_phone.relay.as_str(), on_phone.added_by.as_deref()), ("build-box", RELAY, Some("Sam's MacBook")));

        let text = machine.key(&pair.on_computer).unwrap();
        assert!(text.starts_with("flkey1_") && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'), "{text}");
        let key = SetupKey::parse(&text).unwrap();
        assert_eq!(key.machine_name, "build-box");
        assert_eq!(hex(&key.identity.public()), machine.id());
        assert_eq!(key.identity.public(), on_phone.peer_public());
        assert_eq!((key.pairing.peer_name.as_str(), key.pairing.relay.as_str(), key.pairing.hosted), ("Pixel 8", RELAY, false));
        assert_eq!(key.pairing.peer_public(), pair.phone.public());
        // The machine and the phone derive the same mailboxes, and not the introducer's.
        assert_eq!(key.pairing.to_phone(), on_phone.to_phone());
        let session = SessionId::random();
        assert_eq!(key.pairing.to_computer(&session), on_phone.to_computer(&session));
        assert_ne!(key.pairing.to_computer(&session), pair.on_computer.to_computer(&session));
        assert!(key.pairing.from_key && !on_phone.from_key && !pair.on_computer.from_key);
        assert_ne!(key.pairing.to_phone(), pair.on_computer.to_phone());

        // A session between the machine and the phone opens with those keys.
        let (mut computer, hello) = ComputerSession::start(&key.identity, &key.pairing.peer_public(), SessionId::random()).unwrap();
        let (mut phone, welcome) = PhoneSession::accept(&pair.phone, &on_phone.peer_public(), &hello).unwrap();
        assert_eq!(computer.receive(&welcome), Ok(None));
        assert_eq!(phone.receive(&computer.send(&request()).unwrap()), Ok(request()));
        // And not with the introducer's: it made the key, but it is not the machine.
        let (_, hello) = ComputerSession::start(&pair.computer, &key.pairing.peer_public(), SessionId::random()).unwrap();
        assert!(PhoneSession::accept(&pair.phone, &on_phone.peer_public(), &hello).is_err());
    }

    #[test]
    fn every_setup_key_is_another_machine() {
        let pair = paired();
        let (first, second) = (Introduction::generate("a").unwrap(), Introduction::generate("a").unwrap());
        assert_ne!(first.id(), second.id());
        assert_ne!(first.key(&pair.on_computer).unwrap(), second.key(&pair.on_computer).unwrap());
        assert!(Introduction::generate(" \u{1b} ").is_none());
    }

    #[test]
    fn a_setup_key_that_is_cut_altered_or_padded_is_refused() {
        let pair = paired();
        let text = Introduction::generate("build-box").unwrap().key(&pair.on_computer).unwrap();
        assert!(SetupKey::parse(&text).is_ok());
        for length in 0..text.len() {
            assert!(SetupKey::parse(&text[..length]).is_err(), "cut to {length}");
        }
        // Any one letter changed.
        let letters: Vec<char> = text.chars().collect();
        for index in "flkey1_".len()..letters.len() {
            let mut altered = letters.clone();
            altered[index] = if altered[index] == 'A' { 'B' } else { 'A' };
            assert!(SetupKey::parse(&altered.iter().collect::<String>()).is_err(), "letter {index}");
        }
        for wrapped in [
            format!(" {text}"),
            format!("{text}\n"),
            format!("{text}A"),
            format!("{text}=="),
            text.replace("flkey1_", "flkey2_"),
            text.to_uppercase(),
        ] {
            assert!(SetupKey::parse(&wrapped).is_err(), "{wrapped}");
        }
        assert_eq!(SetupKey::parse("farloop:pair?v=1").err(), Some(LinkError::BadSetupKey("it is not a Farloop setup key")));
    }

    #[test]
    fn a_setup_key_names_only_a_relay_a_pairing_code_could_name() {
        let (private, phone, root) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        for relay in ["ws://relay.example/v1", "https://relay.example/v1", "wss://relay.example/v1 x", "", "wss://caf\u{e9}.example/v1"] {
            assert!(seal_setup_key(&private, &phone, &root, relay, "box", "Pixel").is_err(), "{relay}");
        }
        assert!(seal_setup_key(&private, &phone, &root, &format!("wss://{}/v1", "a".repeat(200)), "box", "Pixel").is_err());
        // A key somebody built by hand around such a relay is refused when read.
        let mut body = [private.as_slice(), &phone, &root].concat();
        for text in ["ws://relay.example/v1", "box", "Pixel"] {
            body.push(text.len() as u8);
            body.extend_from_slice(text.as_bytes());
        }
        let check = hash(&[SETUP_KEY_CHECK, &body]);
        body.extend_from_slice(&check[..4]);
        assert_eq!(SetupKey::parse(&format!("flkey1_{}", base64url(&body))).err(), Some(LinkError::BadSetupKey("the relay address is not wss://")));
        // The development relay on this same machine is allowed, as in a pairing code.
        let local = seal_setup_key(&private, &phone, &root, "ws://127.0.0.1:8787/v1", "box", "Pixel").unwrap();
        assert_eq!(SetupKey::parse(&local).unwrap().pairing.relay, "ws://127.0.0.1:8787/v1");
        // Names are cleaned when read, like every name that comes from elsewhere.
        let named = seal_setup_key(&private, &phone, &root, RELAY, "bo\u{1b}x", "Pix\nel").unwrap();
        let key = SetupKey::parse(&named).unwrap();
        assert_eq!((key.machine_name.as_str(), key.pairing.peer_name.as_str()), ("box", "Pixel"));
    }

    #[test]
    fn the_public_key_in_a_setup_key_is_computed_from_the_private_one() {
        let identity = Identity::generate();
        let again = Identity::from_private(&identity.private()).unwrap();
        assert_eq!(again.public(), identity.public());
    }

    #[test]
    fn what_is_printed_about_an_introduction_holds_no_secret() {
        let pair = paired();
        let machine = Introduction::generate("build-box").unwrap();
        let ToPhone::Introduce { root, .. } = machine.message(300) else { panic!() };
        let text = machine.key(&pair.on_computer).unwrap();
        let printed = format!("{:?} {:?} {:?}", machine, machine.message(300), SetupKey::parse(&text).unwrap());
        assert!(!printed.contains(&root) && !printed.contains(&text[10..30]), "{printed}");
        assert_eq!(printed, "Introduction(build-box) Introduce(build-box) SetupKey(build-box)");
    }

    #[test]
    fn base64_reads_back_what_it_wrote_and_nothing_else() {
        for length in 0..70usize {
            let bytes: Vec<u8> = (0..length).map(|index| (index * 37 + length * 11) as u8).collect();
            let text = base64url(&bytes);
            assert_eq!(unbase64url(&text), Some(bytes), "{text}");
        }
        // One text per value: spare bits, padding and the other alphabet are refused.
        for text in ["A", "AB", "AAB", "AA==", "AA+A", "AA/A", "AA A", "AAAAA"] {
            assert_eq!(unbase64url(text).map(|bytes| base64url(&bytes)).filter(|again| again != text), None, "{text}");
        }
        assert_eq!(unbase64url("AB"), None);
        assert_eq!(unbase64url("AA"), Some(vec![0]));
    }

    #[test]
    fn every_pairing_has_its_own_mailboxes() {
        assert_ne!(paired().on_computer.to_phone(), paired().on_computer.to_phone());
    }

    #[test]
    fn a_read_token_opens_exactly_its_mailbox() {
        let mailbox = paired().on_computer.to_phone();
        assert_eq!(mailbox_id_for(&mailbox.read_token), Some(mailbox.id.clone()));
        assert_ne!(mailbox_id_for(&mailbox.id), Some(mailbox.id.clone()), "the ID does not work as a token");
        assert_eq!(mailbox_id_for("not hex"), None);
    }

    #[test]
    fn pairing_fails_without_the_secret_from_the_code() {
        let (computer, phone) = (Identity::generate(), Identity::generate());
        let offer = PairingOffer::generate();
        let another_offer = PairingOffer::generate();
        let scanned = ScannedOffer::parse(&another_offer.code(RELAY, &computer, "Mac")).unwrap();
        let (_, hello) = scanned.hello(&phone, "Pixel").unwrap();
        assert_eq!(offer.accept(&computer, RELAY, &hello).err(), Some(LinkError::Sealed));
    }

    #[test]
    fn pairing_fails_with_another_computer() {
        let (computer, impostor, phone) = (Identity::generate(), Identity::generate(), Identity::generate());
        let offer = PairingOffer::generate();
        let scanned = ScannedOffer::parse(&offer.code(RELAY, &computer, "Mac")).unwrap();
        let (pending, hello) = scanned.hello(&phone, "Pixel").unwrap();
        // Someone who learned the secret but does not hold the computer's key.
        assert_eq!(offer.accept(&impostor, RELAY, &hello).err(), Some(LinkError::Sealed));
        // And a welcome from the wrong computer does not complete the phone's side.
        let other_offer = PairingOffer { secret: offer.secret, hosted: false };
        let other_scanned = ScannedOffer::parse(&other_offer.code(RELAY, &impostor, "Mac")).unwrap();
        let (_, other_hello) = other_scanned.hello(&phone, "Pixel").unwrap();
        let (_, wrong_welcome) = other_offer.accept(&impostor, RELAY, &other_hello).unwrap();
        assert_eq!(pending.finish(&wrong_welcome).err(), Some(LinkError::Sealed));
    }

    #[test]
    fn an_altered_pairing_envelope_is_refused() {
        let (computer, phone) = (Identity::generate(), Identity::generate());
        let offer = PairingOffer::generate();
        let scanned = ScannedOffer::parse(&offer.code(RELAY, &computer, "Mac")).unwrap();
        let (_, hello) = scanned.hello(&phone, "Pixel").unwrap();
        for index in [HEADER_LEN, hello.len() / 2, hello.len() - 1] {
            let mut altered = hello.clone();
            altered[index] ^= 1;
            assert_eq!(offer.accept(&computer, RELAY, &altered).err(), Some(LinkError::Sealed), "byte {index}");
        }
        assert_eq!(offer.accept(&computer, RELAY, &hello[..10]).err(), Some(LinkError::Unexpected));
    }

    #[test]
    fn a_hosted_offer_tells_the_phone_that_the_computer_is_its_own_relay() {
        let computer = Identity::generate();
        let phone = Identity::generate();
        const TUNNEL: &str = "wss://quiet-river-example.trycloudflare.com/v1";

        let offer = PairingOffer::generate().hosted();
        let code = offer.code(TUNNEL, &computer, "Mac");
        assert!(code.ends_with("&h=1"), "{code}");
        let scanned = ScannedOffer::parse(&code).unwrap();
        assert!(scanned.hosted);
        let (pending, hello) = scanned.hello(&phone, "Pixel").unwrap();
        let (on_computer, welcome) = offer.accept(&computer, TUNNEL, &hello).unwrap();
        let on_phone = pending.finish(&welcome).unwrap();
        assert!(on_computer.hosted && on_phone.hosted);
        assert_eq!(on_phone.relay, TUNNEL);

        // An ordinary offer says nothing, and a pairing saved before this existed reads as not hosted.
        let plain = PairingOffer::generate().code(RELAY, &computer, "Mac");
        assert!(!plain.contains("&h="));
        assert!(!ScannedOffer::parse(&plain).unwrap().hosted);
        let saved = serde_json::to_string(&on_phone).unwrap().replace(",\"hosted\":true", "");
        assert!(!saved.contains("hosted"));
        assert!(!serde_json::from_str::<Pairing>(&saved).unwrap().hosted);
    }

    #[test]
    fn pairing_codes_are_read_strictly() {
        let computer = Identity::generate();
        let code = PairingOffer::generate().code(RELAY, &computer, "Sam's Mac & more");
        let scanned = ScannedOffer::parse(&code).unwrap();
        assert_eq!(scanned.relay, RELAY);
        assert_eq!(scanned.computer_name, "Sam's Mac & more");
        assert!(ScannedOffer::parse(&code.replace("wss%3A%2F%2Frelay.farloop.dev", "ws%3A%2F%2F127.0.0.1%3A8787")).is_ok());

        for bad in [
            code.replace("farloop:pair?", "https://evil.example/pair?"),
            code.replace("v=1", "v=2"),
            code.replace("wss%3A", "ws%3A"),
            code.replace("wss%3A", "https%3A"),
            code.replace("&k=", "&k=zz"),
            code.replace("&s=", "&x="),
            String::new(),
        ] {
            assert!(matches!(ScannedOffer::parse(&bad), Err(LinkError::BadPairingCode(_))), "{bad}");
        }
    }

    #[test]
    fn a_login_travels_both_ways_through_a_session() {
        let pair = paired();
        let (mut computer, mut phone) = session(&pair);

        let sealed = computer.send(&request()).unwrap();
        assert_eq!(phone.receive(&sealed), Ok(request()));
        let callback = ToComputer::Callback { url: "http://localhost:61412/callback?code=C&state=STATE-123".into() };
        let sealed = phone.send(&callback).unwrap();
        assert_eq!(computer.receive(&sealed), Ok(Some(callback)));
        let outcome = ToPhone::Outcome { result: OutcomeKind::Accepted, detail: "the CLI's listener answered 200".into() };
        let sealed = computer.send(&outcome).unwrap();
        assert_eq!(phone.receive(&sealed), Ok(outcome));
        assert_eq!(computer.id(), phone.id());
    }

    #[test]
    fn nothing_about_the_login_is_readable_in_the_envelopes() {
        let pair = paired();
        let (mut computer, hello) = ComputerSession::start(&pair.computer, &pair.on_computer.peer_public(), SessionId::random()).unwrap();
        let (mut phone, welcome) = PhoneSession::accept(&pair.phone, &pair.on_phone.peer_public(), &hello).unwrap();
        computer.receive(&welcome).unwrap();
        let to_phone = computer.send(&request()).unwrap();
        let to_computer =
            phone.send(&ToComputer::Callback { url: "http://localhost:61412/callback?code=SECRETCODE&state=STATE-123".into() }).unwrap();
        for envelope in [&hello, &welcome, &to_phone, &to_computer] {
            let text = String::from_utf8_lossy(envelope);
            for secret in ["claude", "oauth", "STATE-123", "SECRETCODE", "localhost", "auth login"] {
                assert!(!text.contains(secret), "{secret} is visible to the relay");
            }
        }
    }

    #[test]
    fn sealed_messages_have_the_same_size_whatever_the_service() {
        let pair = paired();
        let (mut computer, mut phone) = session(&pair);
        let short = ToPhone::Request { authorize_url: AUTHORIZE.into(), cli: "gh".into(), expires_in_seconds: 600, from: None };
        let long = ToPhone::Request {
            authorize_url: format!("{AUTHORIZE}&scope={}", "a".repeat(1200)),
            cli: "claude auth login".into(),
            expires_in_seconds: 600,
            from: Some("a-machine-with-a-long-name-of-its-own".into()),
        };
        let sizes = [
            computer.send(&short).unwrap().len(),
            computer.send(&long).unwrap().len(),
            computer.send(&ToPhone::Refused { reason: "no".into(), is_final: true }).unwrap().len(),
            phone.send(&ToComputer::Deny).unwrap().len(),
            phone.send(&ToComputer::Callback { url: "http://localhost:61412/callback?code=C&state=STATE-123".into() }).unwrap().len(),
        ];
        assert!(sizes.iter().all(|size| *size == sizes[0]), "{sizes:?}");
        let huge = ToPhone::Request { authorize_url: "a".repeat(MAX_ENVELOPE_LEN), cli: String::new(), expires_in_seconds: 0, from: None };
        assert_eq!(computer.send(&huge).err(), Some(LinkError::TooLarge));
    }

    #[test]
    fn a_repeated_or_reordered_envelope_is_refused() {
        let pair = paired();
        let (mut computer, mut phone) = session(&pair);
        let first = computer.send(&request()).unwrap();
        let second = computer.send(&ToPhone::Refused { reason: "x".into(), is_final: false }).unwrap();

        assert!(phone.receive(&second).is_ok());
        assert_eq!(phone.receive(&first), Err(LinkError::Replayed), "an older envelope after a newer one");
        assert_eq!(phone.receive(&second), Err(LinkError::Replayed), "the same envelope twice");
    }

    #[test]
    fn an_altered_envelope_is_refused_and_does_not_block_the_real_one() {
        let pair = paired();
        let (mut computer, mut phone) = session(&pair);
        let sealed = computer.send(&request()).unwrap();
        for index in [HEADER_LEN, HEADER_LEN + 7, HEADER_LEN + 8, sealed.len() - 1] {
            let mut altered = sealed.clone();
            altered[index] ^= 1;
            assert!(matches!(phone.receive(&altered), Err(LinkError::Sealed | LinkError::Replayed)), "byte {index}");
        }
        // A forged counter far ahead must not make the genuine envelope look old.
        let mut ahead = sealed.clone();
        ahead[HEADER_LEN + 7] = 200;
        assert_eq!(phone.receive(&ahead), Err(LinkError::Sealed));
        assert_eq!(phone.receive(&sealed), Ok(request()));
    }

    #[test]
    fn a_session_only_works_between_the_paired_devices() {
        let pair = paired();
        let stranger = Identity::generate();
        let (_, hello) = ComputerSession::start(&pair.computer, &pair.on_computer.peer_public(), SessionId::random()).unwrap();
        // Another phone cannot answer a hello meant for the paired one in a way the
        // computer accepts.
        let (computer, hello_again) = ComputerSession::start(&pair.computer, &pair.on_computer.peer_public(), SessionId::random()).unwrap();
        let stranger_answer = PhoneSession::accept(&stranger, &pair.computer.public(), &hello_again);
        assert!(stranger_answer.is_err(), "the hello is bound to the paired phone's key");
        // And the paired phone refuses a hello from a computer it is not paired with.
        let (_, foreign_hello) = ComputerSession::start(&stranger, &pair.phone.public(), SessionId::random()).unwrap();
        assert!(PhoneSession::accept(&pair.phone, &pair.on_phone.peer_public(), &foreign_hello).is_err());
        assert!(PhoneSession::accept(&pair.phone, &pair.on_phone.peer_public(), &hello).is_ok());
        assert!(!computer.is_open());
    }

    #[test]
    fn envelopes_from_another_session_are_refused() {
        let pair = paired();
        let (mut first_computer, mut first_phone) = session(&pair);
        let (mut second_computer, mut second_phone) = session(&pair);
        let for_first = first_computer.send(&request()).unwrap();
        assert_eq!(second_phone.receive(&for_first), Err(LinkError::WrongSession));
        let from_second = second_phone.send(&ToComputer::Deny).unwrap();
        assert_eq!(first_computer.receive(&from_second), Err(LinkError::WrongSession));
        // Rewriting the session ID in the clear does not help: the keys differ.
        let mut relabelled = for_first.clone();
        relabelled[1..HEADER_LEN].copy_from_slice(&second_phone.id().0);
        assert_eq!(second_phone.receive(&relabelled), Err(LinkError::Sealed));
        assert!(first_phone.receive(&for_first).is_ok());
        assert!(second_computer.receive(&from_second).is_ok());
    }

    #[test]
    fn nothing_can_be_sent_before_the_phone_has_answered() {
        let pair = paired();
        let (mut computer, hello) = ComputerSession::start(&pair.computer, &pair.on_computer.peer_public(), SessionId::random()).unwrap();
        assert_eq!(computer.send(&request()).err(), Some(LinkError::Unexpected));
        assert_eq!(computer.receive(&hello).err(), Some(LinkError::Unexpected));
        assert_eq!(peek(&hello), Some((computer.id(), true)));
    }

    #[test]
    fn the_phone_reads_the_login_itself() {
        let request = SignInRequest::read(AUTHORIZE, "claude auth login", 600).unwrap();
        assert_eq!(request.login.sign_in_host, "claude.com");
        assert_eq!(request.login.redirect.port, 61412);
        assert!(request.is_callback("http://localhost:61412/callback?code=C&state=STATE-123").is_ok());
        assert!(request.is_callback("http://localhost:61412/callback?code=C&state=other").is_err());
        assert!(request.is_callback("http://localhost:61412/favicon.ico").is_err());
        // A computer cannot make the phone open something that is not a loopback login.
        assert!(SignInRequest::read("https://evil.example/phish", "x", 600).is_err());
        assert!(SignInRequest::read("https://id.example/a?response_type=code&redirect_uri=https://evil.example/cb&state=s", "x", 600).is_err());
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("Pixel\u{0}\n8"), "Pixel8");
        assert_eq!(clean_name(&"é".repeat(100)).len(), 64);
    }
}
