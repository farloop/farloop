//! What travels over the daemon's local socket: one JSON object per line, in each direction.
//!
//! The menu bar app and the `farloop` command speak this. The phone does not: it reaches
//! the daemon through the relay, in sealed envelopes.

use std::fmt;

use farloop_core::{Policy, Route};
use serde::{Deserialize, Serialize};

pub use farloop_core::OutcomeKind as ResultName;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyName {
    Auto,
    Phone,
    Local,
}

impl From<PolicyName> for Policy {
    fn from(name: PolicyName) -> Self {
        match name {
            PolicyName::Auto => Policy::Auto,
            PolicyName::Phone => Policy::Phone,
            PolicyName::Local => Policy::Local,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteName {
    Local,
    Phone,
    Both,
}

impl RouteName {
    /// True when whoever asked should also open the URL in the local browser.
    pub fn opens_locally(self) -> bool {
        matches!(self, RouteName::Local | RouteName::Both)
    }
}

impl From<Route> for RouteName {
    fn from(route: Route) -> Self {
        match route {
            Route::Local => RouteName::Local,
            Route::Phone => RouteName::Phone,
            Route::Both => RouteName::Both,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// A URL some program wants opened. The daemon answers with a `decision`; with `wait`
    /// it keeps the connection and later sends the `outcome`.
    Open {
        url: String,
        /// Overrides the configured policy for this one URL.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<PolicyName>,
        #[serde(default)]
        wait: bool,
    },
    Status,
    /// Changes settings. `browser` is the app that opens ordinary links while Farloop is
    /// the default browser; an empty string clears it. `relay` is where pairing happens.
    Set {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        policy: Option<PolicyName>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relay: Option<String>,
        /// The program that opens the tunnel, with `{port}` for the relay's local port.
        /// `default` for a Cloudflare quick tunnel, `none` when something else opens it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tunnel_command: Option<String>,
        /// The tunnel's public address when it never changes, or `auto` to read it from
        /// what the program prints.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tunnel_address: Option<String>,
        /// The relay's local port when it has to be a known one, or `auto`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tunnel_port: Option<String>,
    },
    /// Starts pairing. With a tunnel, the daemon first sends `preparing` while the tunnel
    /// comes up. Then it answers with a `pairing_code` to show as a QR code, keeps the
    /// connection, and sends `paired` or an `error` when it ends. `tunnel` switches
    /// pairing to the tunnel first, as `set relay tunnel` would.
    Pair {
        #[serde(default)]
        tunnel: bool,
    },
    Unpair,
    /// Asks the paired phone to take on a machine that has no screen to show a pairing
    /// code on: a server, a cloud machine. The daemon answers `asking`, keeps the
    /// connection, and sends `setup_key` once the person has agreed on the phone, or an
    /// `error`. Closing the connection before that withdraws the question.
    Remote {
        name: String,
    },
    /// Takes a machine off this computer's list of machines it introduced. The phone is
    /// not told: the machine stays paired with it until it is forgotten there.
    ForgetRemote {
        id: String,
    },
    /// On the machine with no screen: takes the place a setup key was made for. The
    /// daemon answers `paired` or an `error`. `replace` gives up a pairing it already has.
    Join {
        key: String,
        #[serde(default)]
        replace: bool,
    },
    /// From `farloop run`: the command it runs printed a device code. The daemon answers
    /// with a `decision`. The connection then stays open until the command ends.
    Code {
        url: String,
        code: String,
        command: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route: Option<PolicyName>,
    },
    /// On the same connection as `code`: how the command ended.
    Ended {
        success: bool,
    },
    Stop,
}

impl fmt::Debug for Request {
    /// URLs are left out: they carry `state` values and authorization codes. So is a
    /// setup key: it holds a machine's private key.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Request::Open { .. } => "open",
            Request::Status => "status",
            Request::Set { .. } => "set",
            Request::Pair { .. } => "pair",
            Request::Unpair => "unpair",
            Request::Remote { .. } => "remote",
            Request::ForgetRemote { .. } => "forget_remote",
            Request::Join { .. } => "join",
            Request::Code { .. } => "code",
            Request::Ended { .. } => "ended",
            Request::Stop => "stop",
        })
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Decision {
        route: RouteName,
        /// Set when the login was offered to the phone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attempt: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sign_in_host: Option<String>,
        reason: String,
        /// The app to open the URL with when the route says to open it locally.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser: Option<String>,
    },
    Outcome {
        attempt: String,
        result: ResultName,
        detail: String,
    },
    /// Pairing is getting ready: the tunnel is coming up. A code follows.
    Preparing {
        message: String,
    },
    /// The text to show as a QR code. It holds a one-time secret: show it, never store it.
    PairingCode {
        code: String,
        expires_in_seconds: u64,
        /// The address the phone will connect to.
        #[serde(default)]
        relay: String,
        /// That address is a tunnel to this computer.
        #[serde(default)]
        hosted: bool,
    },
    Paired {
        phone: String,
    },
    /// The phone has been asked to add a machine. A `setup_key` or an `error` follows.
    Asking {
        phone: String,
        expires_in_seconds: u64,
    },
    /// The line to give the new machine. It holds that machine's private key: show it
    /// once, never store it.
    SetupKey {
        key: String,
        /// The machine's name, as the phone shows it.
        name: String,
    },
    Status {
        version: String,
        policy: PolicyName,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        relay: Option<String>,
        /// That relay is Farloop's own, the one used when the person chose nothing else.
        #[serde(default)]
        relay_is_default: bool,
        /// Set when this computer is its own relay behind a tunnel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tunnel: Option<TunnelStatus>,
        /// The paired phone's name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phone: Option<String>,
        /// Why the paired phone cannot reach this computer right now, when it cannot.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phone_problem: Option<String>,
        waiting: Vec<Waiting>,
        recent: Vec<Recent>,
        /// The machines this computer introduced to the phone.
        #[serde(default)]
        remotes: Vec<Remote>,
    },
    Done,
    Error {
        message: String,
    },
}

impl fmt::Debug for Event {
    /// The pairing code and the setup key are left out: they hold secrets.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Event::Decision { route, reason, .. } => write!(f, "decision({route:?}, {reason})"),
            Event::Outcome { result, detail, .. } => write!(f, "outcome({result:?}, {detail})"),
            Event::Preparing { message } => write!(f, "preparing({message})"),
            Event::PairingCode { .. } => f.write_str("pairing_code"),
            Event::Paired { phone } => write!(f, "paired({phone})"),
            Event::Asking { phone, .. } => write!(f, "asking({phone})"),
            Event::SetupKey { name, .. } => write!(f, "setup_key({name})"),
            Event::Status { .. } => f.write_str("status"),
            Event::Done => f.write_str("done"),
            Event::Error { message } => write!(f, "error({message})"),
        }
    }
}

/// The tunnel in front of this computer's own relay, as shown in status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TunnelStatus {
    /// `waiting` (it starts when a phone is paired), `starting`, `up` or `failed`.
    pub state: String,
    /// The address a phone connects to, while the tunnel is up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// A machine this computer introduced to the phone, as shown in status. Never holds a key
/// that opens anything: `id` is the machine's public key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Remote {
    pub id: String,
    pub name: String,
    /// When it was added, written like `at` in `Recent`.
    pub added: String,
}

/// A login waiting for its callback, as shown in status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    pub sign_in_host: String,
    pub cli: String,
    pub seconds: u64,
}

/// A finished login, as shown in status. Never holds a URL.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub at: String,
    pub sign_in_host: String,
    pub cli: String,
    pub result: ResultName,
    pub detail: String,
}
