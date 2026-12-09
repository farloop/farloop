//! The phone's engine, as the iOS and Android apps see it.
//!
//! This is a thin layer over `farloop_core::PhoneEngine` and decides nothing itself. The
//! apps keep one `Phone`, move text frames between it and a WebSocket, show the events it
//! returns, and store what `save` gives them in the Keychain or behind the Keystore.

use std::fmt;
use std::sync::{Arc, Mutex};

use farloop_core::{OutcomeKind, PhoneEngine, PushAddress};

uniffi::setup_scaffolding!();

/// A text frame to send on the WebSocket to this relay.
#[derive(uniffi::Record)]
pub struct Outgoing {
    pub relay: String,
    pub frame: String,
}

/// A paired computer.
#[derive(uniffi::Record)]
pub struct Computer {
    pub id: String,
    pub name: String,
    /// The address this phone reaches the computer through.
    pub relay: String,
    /// The computer is its own relay, behind a tunnel: `relay` is the tunnel's address
    /// and can stop working when the computer restarts. Scanning a new code fixes it.
    pub hosted: bool,
    /// For a machine that showed no code of its own (a server, a cloud machine): the name
    /// of the paired computer that introduced it. `None` for a computer paired by its code.
    pub added_by: Option<String>,
}

/// What the capture step needs: the page to open in the system auth browser, and the
/// loopback address its last redirect will go to, where the app must listen meanwhile.
#[derive(uniffi::Record)]
pub struct SignIn {
    pub authorize_url: String,
    pub sign_in_host: String,
    /// `localhost`, `127.0.0.1` or `[::1]`.
    pub redirect_host: String,
    pub redirect_port: u16,
    pub redirect_path: String,
}

#[derive(uniffi::Enum)]
pub enum Outcome {
    /// The CLI's listener took the callback.
    Accepted,
    /// The CLI's listener answered the callback with an error.
    Rejected,
    /// It did not go through; the detail says why.
    Failed,
    Denied,
    Expired,
    /// The CLI stopped waiting: it finished on the computer, or gave up.
    ListenerGone,
}

#[derive(uniffi::Enum)]
pub enum PhoneEvent {
    Paired {
        computer: String,
    },
    PairingFailed {
        reason: String,
    },
    /// A browser login to approve. `Phone::sign_in` has what to open.
    Request {
        attempt: String,
        computer: String,
        sign_in_host: String,
        cli: String,
        expires_in_seconds: u64,
    },
    /// A device-code login: show the code, open the page, the person types it there.
    Code {
        attempt: String,
        computer: String,
        host: String,
        user_code: String,
        verification_url: String,
        cli: String,
        expires_in_seconds: u64,
    },
    /// The callback this phone sent was not replayed.
    Refused {
        attempt: String,
        reason: String,
        is_final: bool,
    },
    /// A paired computer asks to add a machine that has no screen to show a code on.
    /// Show who asks (`computer`) and the machine's `name`; answer with
    /// `Phone::accept_introduction` or `Phone::deny`. An `Outcome` for the same attempt
    /// follows: `Accepted` when the machine was added, anything else when it was not.
    Introduction {
        attempt: String,
        computer: String,
        name: String,
        expires_in_seconds: u64,
    },
    Outcome {
        attempt: String,
        result: Outcome,
        detail: String,
    },
}

#[derive(Debug, uniffi::Error)]
pub enum PhoneError {
    Refused { reason: String },
}

impl fmt::Display for PhoneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let PhoneError::Refused { reason } = self;
        f.write_str(reason)
    }
}

impl std::error::Error for PhoneError {}

fn refused(reason: String) -> PhoneError {
    PhoneError::Refused { reason }
}

#[derive(uniffi::Object)]
pub struct Phone {
    engine: Mutex<PhoneEngine>,
}

#[uniffi::export]
impl Phone {
    /// Starts from what `save` returned earlier, or as a new phone when there is nothing.
    #[uniffi::constructor]
    pub fn new(saved: Option<String>) -> Arc<Self> {
        Arc::new(Self { engine: Mutex::new(PhoneEngine::new(saved.as_deref())) })
    }

    /// The state to store. It holds this phone's private key. Call after pairing,
    /// forgetting a computer, or a new push address.
    pub fn save(&self) -> String {
        self.engine.lock().unwrap().save()
    }

    pub fn computers(&self) -> Vec<Computer> {
        let computers = self.engine.lock().unwrap().computers();
        computers
            .into_iter()
            .map(|computer| Computer {
                id: computer.id,
                name: computer.name,
                relay: computer.relay,
                hosted: computer.hosted,
                added_by: computer.added_by,
            })
            .collect()
    }

    pub fn forget(&self, computer_id: String) {
        self.engine.lock().unwrap().forget(&computer_id);
    }

    /// Starts pairing from the text of a scanned QR code. Returns the computer's name.
    /// `Paired` or `PairingFailed` follows from `received`.
    pub fn begin_pairing(&self, code: String, phone_name: String) -> Result<String, PhoneError> {
        self.engine.lock().unwrap().begin_pairing(&code, &phone_name).map_err(refused)
    }

    /// The name of the computer a pairing is waiting on, if one is.
    pub fn pairing_with(&self) -> Option<String> {
        self.engine.lock().unwrap().pairing_with()
    }

    /// Gives up a pairing the computer has not answered yet. Then send what
    /// `take_outgoing` returns, as after every call.
    pub fn cancel_pairing(&self) {
        self.engine.lock().unwrap().cancel_pairing();
    }

    /// The relays to hold a WebSocket to while the app is in use.
    pub fn relays(&self) -> Vec<String> {
        self.engine.lock().unwrap().relays()
    }

    /// Call each time a WebSocket to this relay opens, then send what `take_outgoing` returns.
    pub fn connected(&self, relay: String) {
        self.engine.lock().unwrap().connected(&relay);
    }

    /// `platform` is `apns` or `fcm`.
    pub fn set_push(&self, platform: String, device_token: String, sandbox: bool) {
        self.engine.lock().unwrap().set_push(PushAddress { platform, device_token, sandbox });
    }

    /// The frames to send now, in order. Call after every other call that may queue some.
    pub fn take_outgoing(&self) -> Vec<Outgoing> {
        let outgoing = self.engine.lock().unwrap().take_outgoing();
        outgoing.into_iter().map(|outgoing| Outgoing { relay: outgoing.relay, frame: outgoing.frame }).collect()
    }

    /// A text frame arrived from this relay.
    pub fn received(&self, relay: String, frame: String) -> Vec<PhoneEvent> {
        let events = self.engine.lock().unwrap().received(&relay, &frame);
        events.into_iter().map(PhoneEvent::from).collect()
    }

    pub fn sign_in(&self, attempt: String) -> Option<SignIn> {
        let sign_in = self.engine.lock().unwrap().sign_in(&attempt)?;
        Some(SignIn {
            authorize_url: sign_in.authorize_url,
            sign_in_host: sign_in.sign_in_host,
            redirect_host: sign_in.redirect_host,
            redirect_port: sign_in.redirect_port,
            redirect_path: sign_in.redirect_path,
        })
    }

    /// Why an address the browser asked the app's listener for is not this login's
    /// callback, or nothing when it is. The listener ignores every request that has a problem.
    pub fn callback_problem(&self, attempt: String, url: String) -> Option<String> {
        self.engine.lock().unwrap().callback_problem(&attempt, &url)
    }

    /// Sends the captured callback to the computer. It is checked again here and refused
    /// if it is not this login's.
    pub fn send_callback(&self, attempt: String, url: String) -> Result<(), PhoneError> {
        self.engine.lock().unwrap().send_callback(&attempt, &url).map_err(refused)
    }

    /// Says no to a sign-in, a device code or a machine a computer asked to add.
    pub fn deny(&self, attempt: String) -> Result<(), PhoneError> {
        self.engine.lock().unwrap().deny(&attempt).map_err(refused)
    }

    /// The person agreed to add the machine an `Introduction` named. Returns its name.
    /// The machine is a computer of this phone from now on: call `save` and store the
    /// result, and send what `take_outgoing` returns. Store `save` again after the
    /// `Outcome` that follows: when it is not `Accepted`, the computer made no key for the
    /// machine and the engine has forgotten it again.
    pub fn accept_introduction(&self, attempt: String) -> Result<String, PhoneError> {
        self.engine.lock().unwrap().accept_introduction(&attempt).map_err(refused)
    }
}

impl From<farloop_core::PhoneEvent> for PhoneEvent {
    fn from(event: farloop_core::PhoneEvent) -> Self {
        use farloop_core::PhoneEvent as Core;
        match event {
            Core::Paired { computer } => PhoneEvent::Paired { computer },
            Core::PairingFailed { reason } => PhoneEvent::PairingFailed { reason },
            Core::Request { attempt, computer, sign_in_host, cli, expires_in_seconds } => {
                PhoneEvent::Request { attempt, computer, sign_in_host, cli, expires_in_seconds }
            }
            Core::Code { attempt, computer, host, user_code, verification_url, cli, expires_in_seconds } => {
                PhoneEvent::Code { attempt, computer, host, user_code, verification_url, cli, expires_in_seconds }
            }
            Core::Refused { attempt, reason, is_final } => PhoneEvent::Refused { attempt, reason, is_final },
            Core::Introduction { attempt, computer, name, expires_in_seconds } => {
                PhoneEvent::Introduction { attempt, computer, name, expires_in_seconds }
            }
            Core::Outcome { attempt, result, detail } => PhoneEvent::Outcome {
                attempt,
                result: match result {
                    OutcomeKind::Accepted => Outcome::Accepted,
                    OutcomeKind::Rejected => Outcome::Rejected,
                    OutcomeKind::Failed => Outcome::Failed,
                    OutcomeKind::Denied => Outcome::Denied,
                    OutcomeKind::Expired => Outcome::Expired,
                    OutcomeKind::ListenerGone => Outcome::ListenerGone,
                },
                detail,
            },
        }
    }
}
