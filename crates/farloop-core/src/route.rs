//! Who signs in: the person at the computer, or the person holding the phone.

/// What the person asked for. `Auto` decides from presence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Policy {
    #[default]
    Auto,
    Phone,
    Local,
}

/// What the computer can tell about whether someone is sitting at it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Presence {
    /// False on a headless machine or outside a desktop session (over SSH, for example).
    pub has_desktop_session: bool,
    pub screen_locked: bool,
    pub display_asleep: bool,
    /// Seconds since the last key press or pointer movement, when known.
    pub idle_seconds: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The local browser handles the login, as it would without Farloop.
    Local,
    Phone,
    /// Open it locally and offer it to the phone; the first to finish wins.
    Both,
}

/// Input within this many seconds means someone is at the computer.
pub const PRESENT_WITHIN_SECONDS: f64 = 60.0;

/// Idle time alone cannot tell "reading the screen" from "gone", so the doubtful case
/// offers both.
pub fn route(policy: Policy, presence: Presence, phone_available: bool) -> Route {
    if !phone_available {
        return Route::Local;
    }
    match policy {
        Policy::Local => Route::Local,
        Policy::Phone => Route::Phone,
        Policy::Auto => {
            if !presence.has_desktop_session || presence.screen_locked || presence.display_asleep {
                Route::Phone
            } else if presence.idle_seconds.is_some_and(|idle| idle < PRESENT_WITHIN_SECONDS) {
                Route::Local
            } else {
                Route::Both
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT_DESK: Presence = Presence { has_desktop_session: true, screen_locked: false, display_asleep: false, idle_seconds: Some(3.0) };

    #[test]
    fn without_a_phone_everything_stays_local() {
        for policy in [Policy::Auto, Policy::Phone, Policy::Local] {
            assert_eq!(route(policy, Presence { screen_locked: true, ..AT_DESK }, false), Route::Local);
        }
    }

    #[test]
    fn an_explicit_choice_wins() {
        assert_eq!(route(Policy::Phone, AT_DESK, true), Route::Phone);
        assert_eq!(route(Policy::Local, Presence { screen_locked: true, ..AT_DESK }, true), Route::Local);
    }

    #[test]
    fn automatic_follows_presence() {
        assert_eq!(route(Policy::Auto, AT_DESK, true), Route::Local);
        assert_eq!(route(Policy::Auto, Presence { screen_locked: true, ..AT_DESK }, true), Route::Phone);
        assert_eq!(route(Policy::Auto, Presence { display_asleep: true, ..AT_DESK }, true), Route::Phone);
        assert_eq!(route(Policy::Auto, Presence { has_desktop_session: false, ..AT_DESK }, true), Route::Phone);
        assert_eq!(route(Policy::Auto, Presence { idle_seconds: Some(59.0), ..AT_DESK }, true), Route::Local);
        assert_eq!(route(Policy::Auto, Presence { idle_seconds: Some(60.0), ..AT_DESK }, true), Route::Both);
        assert_eq!(route(Policy::Auto, Presence { idle_seconds: Some(3600.0), ..AT_DESK }, true), Route::Both);
        assert_eq!(route(Policy::Auto, Presence { idle_seconds: None, ..AT_DESK }, true), Route::Both);
    }
}
