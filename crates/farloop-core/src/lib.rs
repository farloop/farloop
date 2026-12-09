//! The security boundary of Farloop, with no I/O in it.
//!
//! Two questions are answered here and nowhere else:
//!
//! * [`LoginRequest::parse`]: is this URL a login a CLI on this computer is waiting for,
//!   in a shape Farloop can carry to a phone?
//! * [`Attempts::claim_replay`]: may this callback URL, sent back by the phone, be
//!   replayed against the CLI's listener?
//!
//! Both refuse anything unusual instead of normalising it. A refused URL goes to the local
//! browser, which is what happens without Farloop, so strictness costs coverage and never
//! safety. A refused callback is dropped.

mod attempts;
mod callback;
mod device_code;
mod link;
mod login;
mod phone;
mod route;
mod text;

pub use attempts::{AttemptId, AttemptView, Attempts, ListenerIdentity, Outcome, Refusal};
pub use callback::{CallbackRejected, ReplayRequest, check_callback};
pub use device_code::{DeviceCode, NotADeviceCode};
pub use link::{
    ComputerSession, Identity, Introduction, LinkError, MAX_ENVELOPE_LEN, Mailbox, OutcomeKind, Pairing, PairingOffer, PendingPairing, PhoneSession,
    ScannedOffer, SessionId, SetupKey, SignInRequest, ToComputer, ToPhone, hex, mailbox_id_for, peek, unhex, unhex_bytes,
};
pub use login::{LoginRequest, LoopbackHost, LoopbackRedirect, NotALogin};
pub use phone::{Computer, Outgoing, PhoneEngine, PhoneEvent, PushAddress, SignIn};
pub use route::{Policy, Presence, Route, route};
pub use text::MAX_URL_LEN;
