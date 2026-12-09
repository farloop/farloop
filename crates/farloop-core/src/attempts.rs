//! Rule two, the stateful part: the login attempts Farloop saw start, and the single
//! replay each of them may get.

use std::collections::HashMap;
use std::fmt;

use crate::callback::{CallbackRejected, ReplayRequest, check_callback};
use crate::login::LoginRequest;

/// Names one attempt between the computer and the phone. Random, chosen by the caller.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AttemptId(pub String);

impl fmt::Display for AttemptId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which process is listening on the redirect port. A process ID alone can be reused, so
/// the start time is part of the identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListenerIdentity {
    pub pid: u32,
    pub started_at: u64,
}

/// How an attempt ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The callback was replayed and the CLI's listener answered with this status,
    /// below 400.
    Accepted {
        status: u16,
    },
    /// The callback was replayed and the listener answered with an error status.
    Rejected {
        status: u16,
    },
    /// The replay was attempted and no answer could be read. It is not tried again.
    Failed {
        reason: String,
    },
    /// The person said no on the phone.
    Denied,
    Expired,
    /// The CLI stopped listening before a callback arrived: it finished through the local
    /// browser, or it gave up.
    ListenerGone,
}

/// Why a callback was not replayed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No such attempt: Farloop did not see this login start.
    UnknownAttempt,
    /// This attempt already had its one replay, or has ended.
    AlreadyUsed,
    Expired,
    /// Nothing is listening on the redirect port any more.
    ListenerGone,
    /// Something is listening, but not the process that was there when the attempt began.
    ListenerChanged,
    Callback(CallbackRejected),
}

impl Refusal {
    /// True when the attempt is over and no later callback could succeed either.
    pub fn is_final(&self) -> bool {
        !matches!(self, Refusal::Callback(_))
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::UnknownAttempt => f.write_str("this is not a login that was started here"),
            Refusal::AlreadyUsed => f.write_str("this login already had its one callback"),
            Refusal::Expired => f.write_str("this login has expired"),
            Refusal::ListenerGone => f.write_str("the CLI is no longer waiting for this login"),
            Refusal::ListenerChanged => f.write_str("another process now holds the port this login used"),
            Refusal::Callback(reason) => write!(f, "the callback does not match: {reason}"),
        }
    }
}

#[derive(Debug)]
enum Stage {
    Open,
    /// Claimed for replay. Set before the request leaves, so nothing can cause a second one.
    Used,
    Ended,
}

#[derive(Debug)]
struct Attempt {
    request: LoginRequest,
    listener: ListenerIdentity,
    opened_at: u64,
    stage: Stage,
}

/// What may be shown or sent about an open attempt.
#[derive(Debug, Clone)]
pub struct AttemptView {
    pub id: AttemptId,
    pub request: LoginRequest,
    pub listener: ListenerIdentity,
    pub opened_at: u64,
}

/// The attempts Farloop saw start. Held in memory only. Times are milliseconds on any
/// clock that only moves forward; the caller supplies them.
#[derive(Debug)]
pub struct Attempts {
    lifetime_ms: u64,
    attempts: HashMap<AttemptId, Attempt>,
}

impl Attempts {
    pub fn new(lifetime_ms: u64) -> Self {
        Self { lifetime_ms, attempts: HashMap::new() }
    }

    /// Records a login that was seen starting. If the same login is already open (a CLI
    /// may hand the same URL over twice), the existing attempt's ID is returned and
    /// `id` is not used.
    pub fn open(&mut self, id: AttemptId, request: LoginRequest, listener: ListenerIdentity, now: u64) -> AttemptId {
        let existing = self.attempts.iter().find(|(_, attempt)| {
            matches!(attempt.stage, Stage::Open)
                && attempt.listener == listener
                && attempt.request.redirect == request.redirect
                && attempt.request.state == request.state
        });
        if let Some((existing_id, _)) = existing {
            return existing_id.clone();
        }
        self.attempts.insert(id.clone(), Attempt { request, listener, opened_at: now, stage: Stage::Open });
        id
    }

    /// Decides whether a callback may be replayed, and if so uses up the attempt.
    ///
    /// `listener_now` is who listens on the redirect port at this moment, as the caller
    /// just read it from the OS. A callback that does not match leaves the attempt open,
    /// so a stray request cannot burn a login; every other refusal is final.
    pub fn claim_replay(
        &mut self,
        id: &AttemptId,
        callback_url: &str,
        listener_now: Option<ListenerIdentity>,
        now: u64,
    ) -> Result<ReplayRequest, Refusal> {
        let lifetime_ms = self.lifetime_ms;
        let attempt = self.attempts.get_mut(id).ok_or(Refusal::UnknownAttempt)?;
        if !matches!(attempt.stage, Stage::Open) {
            return Err(Refusal::AlreadyUsed);
        }
        if now.saturating_sub(attempt.opened_at) >= lifetime_ms {
            attempt.stage = Stage::Ended;
            return Err(Refusal::Expired);
        }
        let request = check_callback(&attempt.request.redirect, &attempt.request.state, callback_url).map_err(Refusal::Callback)?;
        match listener_now {
            None => {
                attempt.stage = Stage::Ended;
                Err(Refusal::ListenerGone)
            }
            Some(listener) if listener != attempt.listener => {
                attempt.stage = Stage::Ended;
                Err(Refusal::ListenerChanged)
            }
            Some(_) => {
                attempt.stage = Stage::Used;
                Ok(request)
            }
        }
    }

    /// Ends an attempt that has not been replayed (denied, listener gone). Returns false
    /// when it was not open, in which case nothing changes.
    pub fn close(&mut self, id: &AttemptId) -> bool {
        match self.attempts.get_mut(id) {
            Some(attempt) if matches!(attempt.stage, Stage::Open) => {
                attempt.stage = Stage::Ended;
                true
            }
            _ => false,
        }
    }

    /// Ends every open attempt older than the lifetime and returns their IDs.
    pub fn expire(&mut self, now: u64) -> Vec<AttemptId> {
        let lifetime_ms = self.lifetime_ms;
        let mut expired = Vec::new();
        for (id, attempt) in &mut self.attempts {
            if matches!(attempt.stage, Stage::Open) && now.saturating_sub(attempt.opened_at) >= lifetime_ms {
                attempt.stage = Stage::Ended;
                expired.push(id.clone());
            }
        }
        // Ended attempts are kept for one more lifetime so a late callback is refused as
        // used or expired, then forgotten.
        self.attempts.retain(|_, attempt| matches!(attempt.stage, Stage::Open) || now.saturating_sub(attempt.opened_at) < 2 * lifetime_ms);
        expired
    }

    /// The attempts still waiting for a callback.
    pub fn open_attempts(&self) -> Vec<AttemptView> {
        let mut views: Vec<AttemptView> = self
            .attempts
            .iter()
            .filter(|(_, attempt)| matches!(attempt.stage, Stage::Open))
            .map(|(id, attempt)| AttemptView {
                id: id.clone(),
                request: attempt.request.clone(),
                listener: attempt.listener,
                opened_at: attempt.opened_at,
            })
            .collect();
        views.sort_by_key(|view| view.opened_at);
        views
    }

    pub fn is_open(&self, id: &AttemptId) -> bool {
        self.attempts.get(id).is_some_and(|attempt| matches!(attempt.stage, Stage::Open))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIFETIME: u64 = 600_000;
    const AUTHORIZE: &str = "https://id.example/authorize?response_type=code&redirect_uri=http://localhost:5000/cb&state=S1";
    const CALLBACK: &str = "http://localhost:5000/cb?code=C1&state=S1";
    const CLI: ListenerIdentity = ListenerIdentity { pid: 100, started_at: 7 };

    fn id(text: &str) -> AttemptId {
        AttemptId(text.to_owned())
    }

    fn opened() -> (Attempts, AttemptId) {
        let mut attempts = Attempts::new(LIFETIME);
        let id = attempts.open(id("a1"), LoginRequest::parse(AUTHORIZE).unwrap(), CLI, 1_000);
        (attempts, id)
    }

    #[test]
    fn a_matching_callback_is_replayed_once() {
        let (mut attempts, id) = opened();
        let request = attempts.claim_replay(&id, CALLBACK, Some(CLI), 2_000).unwrap();
        assert_eq!(request.target, "/cb?code=C1&state=S1");
        assert_eq!(attempts.claim_replay(&id, CALLBACK, Some(CLI), 2_001), Err(Refusal::AlreadyUsed));
        assert!(!attempts.is_open(&id));
    }

    #[test]
    fn a_callback_for_a_login_never_seen_is_refused() {
        let (mut attempts, _) = opened();
        assert_eq!(attempts.claim_replay(&id("other"), CALLBACK, Some(CLI), 2_000), Err(Refusal::UnknownAttempt));
        let mut empty = Attempts::new(LIFETIME);
        assert_eq!(empty.claim_replay(&id("a1"), CALLBACK, Some(CLI), 2_000), Err(Refusal::UnknownAttempt));
    }

    #[test]
    fn a_callback_cannot_be_used_for_another_attempt() {
        let mut attempts = Attempts::new(LIFETIME);
        let first = attempts.open(id("a1"), LoginRequest::parse(AUTHORIZE).unwrap(), CLI, 0);
        let other_login = AUTHORIZE.replace("5000", "6000").replace("S1", "S2");
        let other_cli = ListenerIdentity { pid: 200, started_at: 9 };
        let second = attempts.open(id("a2"), LoginRequest::parse(&other_login).unwrap(), other_cli, 0);

        assert_eq!(attempts.claim_replay(&second, CALLBACK, Some(other_cli), 1), Err(Refusal::Callback(CallbackRejected::WrongOrigin)));
        assert_eq!(
            attempts.claim_replay(&second, "http://localhost:6000/cb?code=C1&state=S1", Some(other_cli), 1),
            Err(Refusal::Callback(CallbackRejected::StateMismatch))
        );
        assert!(attempts.claim_replay(&first, CALLBACK, Some(CLI), 1).is_ok());
        assert!(attempts.claim_replay(&second, "http://localhost:6000/cb?code=C2&state=S2", Some(other_cli), 1).is_ok());
    }

    #[test]
    fn a_wrong_callback_leaves_the_attempt_open_for_the_right_one() {
        let (mut attempts, id) = opened();
        let wrong = attempts.claim_replay(&id, "http://localhost:5000/cb?code=C1&state=WRONG", Some(CLI), 2_000);
        assert_eq!(wrong, Err(Refusal::Callback(CallbackRejected::StateMismatch)));
        assert!(!wrong.unwrap_err().is_final());
        assert!(attempts.is_open(&id));
        assert!(attempts.claim_replay(&id, CALLBACK, Some(CLI), 2_001).is_ok());
    }

    #[test]
    fn nothing_is_replayed_when_the_listener_is_gone_or_replaced() {
        let (mut attempts, id) = opened();
        assert_eq!(attempts.claim_replay(&id, CALLBACK, None, 2_000), Err(Refusal::ListenerGone));
        // Final: the attempt does not come back even if a listener reappears.
        assert_eq!(attempts.claim_replay(&id, CALLBACK, Some(CLI), 2_001), Err(Refusal::AlreadyUsed));

        let (mut attempts, id) = opened();
        let same_pid_restarted = ListenerIdentity { pid: CLI.pid, started_at: CLI.started_at + 1 };
        assert_eq!(attempts.claim_replay(&id, CALLBACK, Some(same_pid_restarted), 2_000), Err(Refusal::ListenerChanged));

        let (mut attempts, id) = opened();
        let another_process = ListenerIdentity { pid: 999, started_at: CLI.started_at };
        assert_eq!(attempts.claim_replay(&id, CALLBACK, Some(another_process), 2_000), Err(Refusal::ListenerChanged));
    }

    #[test]
    fn a_wrong_callback_is_refused_before_the_listener_matters() {
        // The listener check must not turn a mismatching callback into a final refusal.
        let (mut attempts, id) = opened();
        let wrong = attempts.claim_replay(&id, "http://localhost:5000/cb?code=C1&state=WRONG", None, 2_000);
        assert_eq!(wrong, Err(Refusal::Callback(CallbackRejected::StateMismatch)));
        assert!(attempts.is_open(&id));
    }

    #[test]
    fn attempts_expire() {
        let (mut attempts, id) = opened();
        assert_eq!(attempts.claim_replay(&id, CALLBACK, Some(CLI), 1_000 + LIFETIME), Err(Refusal::Expired));
        assert_eq!(attempts.claim_replay(&id, CALLBACK, Some(CLI), 1_500), Err(Refusal::AlreadyUsed));

        let (mut attempts, id) = opened();
        assert!(attempts.expire(1_000 + LIFETIME - 1).is_empty());
        assert_eq!(attempts.expire(1_000 + LIFETIME), vec![id.clone()]);
        assert_eq!(attempts.claim_replay(&id, CALLBACK, Some(CLI), 1_000 + LIFETIME + 1), Err(Refusal::AlreadyUsed));
        // Forgotten after a second lifetime.
        attempts.expire(1_000 + 2 * LIFETIME);
        assert_eq!(attempts.claim_replay(&id, CALLBACK, Some(CLI), 1_000 + 2 * LIFETIME), Err(Refusal::UnknownAttempt));
    }

    #[test]
    fn a_closed_attempt_is_not_replayed() {
        let (mut attempts, id) = opened();
        assert!(attempts.close(&id));
        assert!(!attempts.close(&id));
        assert_eq!(attempts.claim_replay(&id, CALLBACK, Some(CLI), 2_000), Err(Refusal::AlreadyUsed));
    }

    #[test]
    fn a_used_attempt_cannot_be_closed_or_reopened() {
        let (mut attempts, id) = opened();
        attempts.claim_replay(&id, CALLBACK, Some(CLI), 2_000).unwrap();
        assert!(!attempts.close(&id));
        // Seeing the same URL again after the replay starts a new attempt; it does not
        // revive the used one.
        let again = attempts.open(AttemptId("a2".into()), LoginRequest::parse(AUTHORIZE).unwrap(), CLI, 3_000);
        assert_eq!(again, AttemptId("a2".into()));
        assert_eq!(attempts.claim_replay(&id, CALLBACK, Some(CLI), 3_001), Err(Refusal::AlreadyUsed));
    }

    #[test]
    fn the_same_login_seen_twice_is_one_attempt() {
        let (mut attempts, first) = opened();
        let second = attempts.open(id("a2"), LoginRequest::parse(AUTHORIZE).unwrap(), CLI, 1_500);
        assert_eq!(second, first);
        assert_eq!(attempts.open_attempts().len(), 1);

        // The same URL from a different process is a different login.
        let other = attempts.open(id("a3"), LoginRequest::parse(AUTHORIZE).unwrap(), ListenerIdentity { pid: 5, started_at: 5 }, 1_600);
        assert_eq!(other, id("a3"));
        assert_eq!(attempts.open_attempts().len(), 2);
    }
}
