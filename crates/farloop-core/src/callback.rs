//! Rule two, the part that depends on the URL alone: does this callback URL belong to
//! this login?

use std::fmt;

use subtle::ConstantTimeEq;

use crate::login::LoopbackRedirect;
use crate::text::{MAX_URL_LEN, is_plain, query_pairs, values};

/// What to send to the CLI's listener: the request target exactly as the phone's browser
/// asked for it, and the `Host` header that browser sent.
#[derive(Clone, PartialEq, Eq)]
pub struct ReplayRequest {
    /// Path and query, starting with `/`.
    pub target: String,
    pub host_header: String,
}

impl fmt::Debug for ReplayRequest {
    /// The target carries the authorization code, so it is never printed.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReplayRequest").field("host_header", &self.host_header).finish_non_exhaustive()
    }
}

/// Why a callback URL does not belong to a login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallbackRejected {
    TooLong,
    NotPlainAscii,
    HasFragment,
    /// Not `http://` on the same host spelling and port as the login's redirect.
    WrongOrigin,
    WrongPath,
    NoQuery,
    BadEncoding,
    /// `state` is missing or appears more than once.
    StateCount,
    StateMismatch,
    /// Neither a `code` nor an `error`, or one of them twice.
    NoResult,
}

impl fmt::Display for CallbackRejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            CallbackRejected::TooLong => "it is too long",
            CallbackRejected::NotPlainAscii => "it has characters outside plain ASCII",
            CallbackRejected::HasFragment => "it has a fragment",
            CallbackRejected::WrongOrigin => "it does not point at the address this login listens on",
            CallbackRejected::WrongPath => "its path is not the login's callback path",
            CallbackRejected::NoQuery => "it has no query",
            CallbackRejected::BadEncoding => "its query is not validly encoded",
            CallbackRejected::StateCount => "it does not have exactly one state",
            CallbackRejected::StateMismatch => "its state is not the one this login started with",
            CallbackRejected::NoResult => "it carries neither one code nor one error",
        })
    }
}

/// Checks a callback URL against the redirect and `state` of the login it claims to
/// answer. Everything must match exactly; nothing is normalised.
pub fn check_callback(redirect: &LoopbackRedirect, state: &str, callback_url: &str) -> Result<ReplayRequest, CallbackRejected> {
    if callback_url.len() > MAX_URL_LEN {
        return Err(CallbackRejected::TooLong);
    }
    if !is_plain(callback_url) {
        return Err(CallbackRejected::NotPlainAscii);
    }
    if callback_url.contains('#') {
        return Err(CallbackRejected::HasFragment);
    }
    // The origin is compared as text. `http://localhost:5000@evil.example/` and
    // `http://localhost:50001/` both start with the right origin, so the very next
    // character must begin the path.
    let target = callback_url.strip_prefix(&redirect.origin()).ok_or(CallbackRejected::WrongOrigin)?;
    if !target.starts_with('/') {
        return Err(CallbackRejected::WrongOrigin);
    }
    let (path, query) = target.split_once('?').ok_or(CallbackRejected::NoQuery)?;
    if path != redirect.path {
        return Err(CallbackRejected::WrongPath);
    }
    if query.is_empty() {
        return Err(CallbackRejected::NoQuery);
    }
    let pairs = query_pairs(query).ok_or(CallbackRejected::BadEncoding)?;

    let [returned_state] = values(&pairs, "state")[..] else {
        return Err(CallbackRejected::StateCount);
    };
    if !bool::from(returned_state.as_bytes().ct_eq(state.as_bytes())) {
        return Err(CallbackRejected::StateMismatch);
    }
    let codes = values(&pairs, "code").len();
    let errors = values(&pairs, "error").len();
    if codes > 1 || errors > 1 || codes + errors == 0 {
        return Err(CallbackRejected::NoResult);
    }

    Ok(ReplayRequest { target: target.to_owned(), host_header: redirect.host_header() })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::login::LoopbackHost;

    const STATE: &str = "xYz_0123-state";

    fn redirect() -> LoopbackRedirect {
        LoopbackRedirect { host: LoopbackHost::Localhost, port: 61412, path: "/callback".into() }
    }

    fn check(url: &str) -> Result<ReplayRequest, CallbackRejected> {
        check_callback(&redirect(), STATE, url)
    }

    const GOOD: &str = "http://localhost:61412/callback?code=AUTHCODE123&state=xYz_0123-state";

    #[test]
    fn accepts_the_matching_callback_unchanged() {
        let request = check(GOOD).unwrap();
        assert_eq!(request.target, "/callback?code=AUTHCODE123&state=xYz_0123-state");
        assert_eq!(request.host_header, "localhost:61412");
    }

    #[test]
    fn accepts_an_error_callback_and_extra_parameters() {
        assert!(check("http://localhost:61412/callback?error=access_denied&error_description=no+thanks&state=xYz_0123-state").is_ok());
        assert!(check("http://localhost:61412/callback?state=xYz_0123-state&code=A&scope=a+b&iss=https%3A%2F%2Fid.example").is_ok());
    }

    #[test]
    fn state_may_be_encoded_differently_but_must_decode_equal() {
        let redirect = redirect();
        assert!(check_callback(&redirect, "a b/c", "http://localhost:61412/callback?code=A&state=a+b%2Fc").is_ok());
        assert!(check_callback(&redirect, "a b/c", "http://localhost:61412/callback?code=A&state=a%20b/c").is_ok());
        assert_eq!(check_callback(&redirect, "a b/c", "http://localhost:61412/callback?code=A&state=a_b/c"), Err(CallbackRejected::StateMismatch));
    }

    #[test]
    fn refuses_another_origin() {
        for url in [
            "https://localhost:61412/callback?code=A&state=xYz_0123-state",
            "http://127.0.0.1:61412/callback?code=A&state=xYz_0123-state",
            "http://[::1]:61412/callback?code=A&state=xYz_0123-state",
            "http://LOCALHOST:61412/callback?code=A&state=xYz_0123-state",
            "http://localhost:61413/callback?code=A&state=xYz_0123-state",
            "http://localhost:614120/callback?code=A&state=xYz_0123-state",
            "http://localhost:6141/callback?code=A&state=xYz_0123-state",
            "http://localhost:061412/callback?code=A&state=xYz_0123-state",
            "http://localhost/callback?code=A&state=xYz_0123-state",
            "http://localhost:61412@evil.example/callback?code=A&state=xYz_0123-state",
            "http://user@localhost:61412/callback?code=A&state=xYz_0123-state",
            "http://localhost:61412.evil.example/callback?code=A&state=xYz_0123-state",
            "http://evil.example/callback?code=A&state=xYz_0123-state",
            "http://evil.example/http://localhost:61412/callback?code=A&state=xYz_0123-state",
            "http://localhost:61412?code=A&state=xYz_0123-state",
            "//localhost:61412/callback?code=A&state=xYz_0123-state",
            "localhost:61412/callback?code=A&state=xYz_0123-state",
            "",
        ] {
            assert_eq!(check(url), Err(CallbackRejected::WrongOrigin), "{url}");
        }
    }

    #[test]
    fn refuses_another_path() {
        for url in [
            "http://localhost:61412/?code=A&state=xYz_0123-state",
            "http://localhost:61412/callback/?code=A&state=xYz_0123-state",
            "http://localhost:61412/callback/../cancel?code=A&state=xYz_0123-state",
            "http://localhost:61412//callback?code=A&state=xYz_0123-state",
            "http://localhost:61412/Callback?code=A&state=xYz_0123-state",
            "http://localhost:61412/cancel?code=A&state=xYz_0123-state",
            "http://localhost:61412/%63allback?code=A&state=xYz_0123-state",
            "http://localhost:61412/callback;x?code=A&state=xYz_0123-state",
        ] {
            assert_eq!(check(url), Err(CallbackRejected::WrongPath), "{url}");
        }
    }

    #[test]
    fn refuses_a_wrong_missing_or_repeated_state() {
        assert_eq!(check("http://localhost:61412/callback?code=A&state=other"), Err(CallbackRejected::StateMismatch));
        assert_eq!(check("http://localhost:61412/callback?code=A&state="), Err(CallbackRejected::StateMismatch));
        assert_eq!(check("http://localhost:61412/callback?code=A&state=xYz_0123-stat"), Err(CallbackRejected::StateMismatch));
        assert_eq!(check("http://localhost:61412/callback?code=A&state=xYz_0123-state2"), Err(CallbackRejected::StateMismatch));
        assert_eq!(check("http://localhost:61412/callback?code=A"), Err(CallbackRejected::StateCount));
        assert_eq!(check("http://localhost:61412/callback?code=A&State=xYz_0123-state"), Err(CallbackRejected::StateCount));
        assert_eq!(check("http://localhost:61412/callback?code=A&state=xYz_0123-state&state=xYz_0123-state"), Err(CallbackRejected::StateCount));
        assert_eq!(check("http://localhost:61412/callback?code=A&state=xYz_0123-state&%73tate=other"), Err(CallbackRejected::StateCount));
    }

    #[test]
    fn refuses_a_callback_without_exactly_one_result() {
        assert_eq!(check("http://localhost:61412/callback?state=xYz_0123-state"), Err(CallbackRejected::NoResult));
        assert_eq!(check("http://localhost:61412/callback?code=A&code=B&state=xYz_0123-state"), Err(CallbackRejected::NoResult));
        assert_eq!(check("http://localhost:61412/callback?error=a&error=b&state=xYz_0123-state"), Err(CallbackRejected::NoResult));
    }

    #[test]
    fn refuses_malformed_urls() {
        assert_eq!(check("http://localhost:61412/callback"), Err(CallbackRejected::NoQuery));
        assert_eq!(check("http://localhost:61412/callback?"), Err(CallbackRejected::NoQuery));
        assert_eq!(check("http://localhost:61412/callback?code=A&state=xYz_0123-state#x"), Err(CallbackRejected::HasFragment));
        assert_eq!(check("http://localhost:61412/callback?code=%zz&state=xYz_0123-state"), Err(CallbackRejected::BadEncoding));
        for url in [
            "http://localhost:61412/callback?code=A&state=xYz_0123-state\r\nX-Injected: 1",
            "http://localhost:61412/callback?code=A B&state=xYz_0123-state",
            "http://localhost:61412/callback?code=A\u{0}&state=xYz_0123-state",
            "http://localhost:61412/callback?code=é&state=xYz_0123-state",
            " http://localhost:61412/callback?code=A&state=xYz_0123-state",
            "http://localhost:61412\\callback?code=A&state=xYz_0123-state",
        ] {
            assert_eq!(check(url), Err(CallbackRejected::NotPlainAscii), "{url:?}");
        }
        let long = format!("{GOOD}&pad={}", "a".repeat(MAX_URL_LEN));
        assert_eq!(check(&long), Err(CallbackRejected::TooLong));
    }

    #[test]
    fn every_loopback_spelling_only_matches_itself() {
        let spellings = [LoopbackHost::Localhost, LoopbackHost::V4, LoopbackHost::V6];
        for expected in spellings {
            let redirect = LoopbackRedirect { host: expected, port: 5000, path: "/cb".into() };
            for actual in spellings {
                let url = format!("http://{}:5000/cb?code=A&state=s", actual.as_str());
                assert_eq!(check_callback(&redirect, "s", &url).is_ok(), expected == actual, "{expected:?} vs {actual:?}");
            }
        }
    }

    #[test]
    fn debug_output_hides_the_code() {
        let text = format!("{:?}", check(GOOD).unwrap());
        assert!(!text.contains("AUTHCODE123"), "{text}");
    }

    proptest! {
        /// Whatever arrives, an accepted callback starts with the login's own origin and
        /// path and carries the login's state. Nothing else gets through.
        #[test]
        fn accepted_callbacks_always_match_the_login(url in "\\PC{0,200}") {
            if let Ok(request) = check(&url) {
                prop_assert!(url.starts_with("http://localhost:61412/callback?"));
                prop_assert_eq!(format!("http://localhost:61412{}", request.target), url);
                prop_assert!(request.target.contains("state="));
            }
        }

        /// Changing any single byte of a good callback's origin or path, or of its state,
        /// gets it refused.
        #[test]
        fn one_changed_byte_in_origin_path_or_state_is_refused(index in 0usize..GOOD.len(), byte in 0x21u8..0x7f) {
            let mut bytes = GOOD.as_bytes().to_vec();
            let state_start = GOOD.find("state=").unwrap() + "state=".len();
            let guarded = index < "http://localhost:61412/callback?".len() || index >= state_start;
            prop_assume!(guarded && bytes[index] != byte);
            bytes[index] = byte;
            let mutated = String::from_utf8(bytes).unwrap();
            // `+` and `%` inside the state could in principle decode back to the same text;
            // with this state they cannot, since it holds neither a space nor an escape.
            prop_assert!(check(&mutated).is_err(), "{}", mutated);
        }

        /// A state that differs in any way is refused, even when everything else is right.
        #[test]
        fn any_other_state_is_refused(other in "[A-Za-z0-9_-]{1,40}") {
            prop_assume!(other != STATE);
            let url = format!("http://localhost:61412/callback?code=A&state={other}");
            prop_assert_eq!(check(&url), Err(CallbackRejected::StateMismatch));
        }
    }
}
