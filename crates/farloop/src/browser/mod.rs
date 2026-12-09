//! Farloop as the default browser on Windows: what it does with a link it is handed, and
//! what it writes to the registry to be offered as a browser.
//!
//! Windows starts `farloop-open.exe` with one link each time the person clicks one. That
//! program does what the Mac app does: a link that cannot be a login goes to the person's
//! real browser at once, and one that might be is shown to the daemon first, for a short
//! moment only.
//!
//! This file holds the decisions and the exact text, with no call into Windows, so that
//! they are tested on every system. The calls are in `windows.rs`.
//!
//! Three rules matter most:
//!
//! - **Only `http` and `https` links are opened.** Anything else is dropped.
//! - **A link is never handed back to Farloop.** That would loop for ever.
//! - **The link reaches the browser as it arrived.** It is never rewritten, and never
//!   pasted into a command line by this code.

use std::time::Duration;

use serde::Serialize;

use crate::ipc::{Event, RouteName};

#[cfg(windows)]
pub mod windows;

/// The name of Farloop's handler in the registry. Windows files the choice of default
/// browser under such a name.
pub const PROG_ID: &str = "FarloopURL";
/// The name under which Farloop is listed as an application, and shown in Settings.
pub const APP_NAME: &str = "Farloop";
/// The program Windows starts with a link.
pub const HANDLER_FILE: &str = "farloop-open.exe";
/// The daemon and the command, next to it.
pub const DAEMON_FILE: &str = "farloop.exe";
/// What comes before the link on the handler's command line. Everything after it is the
/// link, whatever it holds: nothing in a link can end it and add something of its own.
pub const SINGLE_ARGUMENT: &str = "--single-argument";
const DESCRIPTION: &str = "Sends command-line sign-ins to your phone and passes every other link to your browser.";

/// How long a possible login may wait for the daemon's decision. Past this the link
/// opens in the browser as if Farloop were not there. The Mac app waits as long.
pub const DECISION_PATIENCE: Duration = Duration::from_millis(300);
/// Why a link that cannot be a login goes to the browser.
pub const ORDINARY: &str = "ordinary link";
/// Windows cannot start a program with more than this on its command line.
const LONGEST_LINK: usize = 32_000;

// MARK: The link

fn after_prefix<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len()).filter(|start| start.eq_ignore_ascii_case(prefix)).map(|_| &text[prefix.len()..])
}

/// The link, if it is one Farloop opens: `http://` or `https://`, then a host. The text
/// is returned as it is, less the spaces around it. Nothing else is ever opened: not a
/// file, not another scheme, not a program's switch.
pub fn web_url(text: &str) -> Option<&str> {
    let text = text.trim_matches(' ');
    let rest = after_prefix(text, "https://").or_else(|| after_prefix(text, "http://"))?;
    let names_a_host = rest.chars().next().is_some_and(|first| !matches!(first, '/' | '\\' | '?' | '#' | ' '));
    (names_a_host && text.len() <= LONGEST_LINK && !text.chars().any(char::is_control)).then_some(text)
}

/// Nearly every link is an ordinary one and must not wait on anything. Only a URL that
/// mentions a redirect can be a login; the daemon applies the real rule. A miss here
/// opens the link in the browser, which is what happens without Farloop.
pub fn might_be_login(url: &str) -> bool {
    url.to_ascii_lowercase().contains("redirect")
}

/// The link on the handler's command line, as Windows wrote it.
///
/// Windows starts the handler as `"…\farloop-open.exe" --single-argument <link>`, with
/// the link put in as it is. A link can hold quotes and spaces, so the line is not cut
/// into arguments: everything after the marker is the link. A line with no marker is one
/// typed by hand, and then it must hold exactly one argument, which is the link.
pub fn link_in(command_line: &str) -> Option<&str> {
    let blank = [' ', '\t'];
    let line = command_line.trim_start_matches(blank);
    // The program's own name comes first, in quotes when it holds spaces.
    let rest = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').map_or("", |(_, rest)| rest),
        None => line.split_once(blank).map_or("", |(_, rest)| rest),
    };
    let rest = rest.trim_start_matches(blank);
    let link = match rest.strip_prefix(SINGLE_ARGUMENT) {
        Some(link) if link.starts_with(' ') => link,
        Some(_) => return None,
        None => {
            let typed = rest.trim_end_matches(blank);
            match typed.strip_prefix('"').and_then(|inner| inner.strip_suffix('"')) {
                Some(inner) if !inner.contains('"') => inner,
                None if !typed.contains(blank) && !typed.contains('"') => typed,
                _ => return None,
            }
        }
    };
    let link = link.trim_matches(' ');
    (!link.is_empty()).then_some(link)
}

/// The host a link names, for a line in a log. Never the rest of the link.
pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or(rest);
    let host = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()) => name,
        _ => host,
    }
}

// MARK: What to do with it

/// What the handler does with a link before it has asked anyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum First<'a> {
    /// Not something Farloop opens. It is dropped.
    Refuse(&'static str),
    /// An ordinary link: straight to the browser.
    Forward(&'a str),
    /// It might be a login: the daemon is asked first.
    Ask(&'a str),
}

pub fn first_look(link: Option<&str>) -> First<'_> {
    let Some(link) = link else { return First::Refuse("no link was given") };
    match web_url(link) {
        None => First::Refuse("not an http or https link"),
        Some(url) if might_be_login(url) => First::Ask(url),
        Some(url) => First::Forward(url),
    }
}

/// What the handler does once the daemon has answered, or has not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Open it in the browser. `browser` is the one the daemon named, if it named one.
    Browser { why: String, browser: Option<String> },
    /// The phone has it. Nothing opens here.
    Phone { why: String },
}

/// Only a clear "the phone has it" keeps a link out of the browser. No answer, a late
/// answer or an answer that is not a decision all open the link, so a broken Farloop
/// never swallows one.
pub fn after_answer(answer: Option<Event>) -> Verdict {
    match answer {
        Some(Event::Decision { route: RouteName::Phone, reason, .. }) => Verdict::Phone { why: reason },
        Some(Event::Decision { reason, browser, .. }) => Verdict::Browser { why: reason, browser },
        _ => Verdict::Browser { why: "the daemon did not answer".to_owned(), browser: None },
    }
}

// MARK: Which browser

/// A browser installed on this computer, as offered for "Open ordinary links in".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Browser {
    /// The name its handler has in the registry, such as `ChromeHTML`. This is what
    /// `farloop set browser` takes, and it stays the same across updates of the browser.
    pub id: String,
    /// The name to show a person.
    pub name: String,
}

/// True for Farloop's own handler, however it is spelled.
pub fn is_farloop(id: &str) -> bool {
    id.eq_ignore_ascii_case(PROG_ID)
}

/// True for a name that can stand for a browser to hand a link to.
///
/// Farloop's own name is refused, and so are `http` and `https`: to Windows those mean
/// "whatever is the default", which is Farloop. A name with a `\` in it is a path into
/// the registry and not a handler's name.
pub fn acceptable(id: &str) -> bool {
    let plain = id.chars().all(|c| !c.is_control() && !c.is_whitespace() && !matches!(c, '\\' | '/' | '"'));
    let a_scheme = ["http", "https"].iter().any(|scheme| id.eq_ignore_ascii_case(scheme));
    !id.is_empty() && id.len() <= 200 && plain && !a_scheme && !id.starts_with('.') && !is_farloop(id)
}

/// The browser ordinary links go to: the first of the candidates that may be used and
/// that `usable` finds on this computer. The candidates are, in order: the one the person
/// chose, the default if that is not Farloop, the one that was the default before, and
/// then any browser at all. Each is only looked at when the ones before it failed.
pub fn choose(candidates: impl IntoIterator<Item = Option<String>>, usable: impl Fn(&str) -> bool) -> Option<String> {
    candidates.into_iter().flatten().find(|id| acceptable(id) && usable(id))
}

// MARK: The registry

/// One text value Farloop writes under the current user's part of the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryValue {
    pub key: String,
    /// Empty for the key's own value.
    pub name: &'static str,
    pub data: String,
}

/// The handler: what Windows runs for a link once Farloop is the default.
pub const CLASS_KEY: &str = r"Software\Classes\FarloopURL";
/// Farloop among the browsers.
pub const CLIENT_KEY: &str = r"Software\Clients\StartMenuInternet\Farloop";
/// What Farloop says it can open. `RegisteredApplications` points here.
pub const CAPABILITIES_KEY: &str = r"Software\Clients\StartMenuInternet\Farloop\Capabilities";
/// The list in which Windows looks for applications that can be made a default.
pub const REGISTERED_KEY: &str = r"Software\RegisteredApplications";
/// Farloop's own notes: the browser that was the default before it.
pub const OWN_KEY: &str = r"Software\Farloop";
pub const PREVIOUS_VALUE: &str = "PreviousBrowser";
/// Everything `unregister` removes, with what is under it. It also removes Farloop's line
/// from `REGISTERED_KEY`.
pub const REMOVED_KEYS: [&str; 3] = [CLASS_KEY, CLIENT_KEY, OWN_KEY];

/// The command Windows runs for a link. The path is in quotes, and the link comes last
/// and unquoted after the marker: see `link_in`. `None` for a path that cannot be written
/// this way, because it holds a quote or a `%`, which Windows would read as its own.
pub fn open_command(handler: &str) -> Option<String> {
    let bytes = handler.as_bytes();
    let on_a_drive = bytes.len() > 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    let plain = !handler.chars().any(|c| c.is_control() || matches!(c, '"' | '%'));
    ((on_a_drive || handler.starts_with(r"\\")) && plain).then(|| format!("\"{handler}\" {SINGLE_ARGUMENT} %1"))
}

/// Everything Farloop writes to be offered as a browser, for the handler at this path.
///
/// This is the layout Microsoft documents for "Default Programs": a handler with its
/// command, the application's capabilities with the two schemes it takes, and a line in
/// `RegisteredApplications` that points at them. It makes Farloop a choice in Settings.
/// It does not make Farloop the default: only the person can do that, in Settings.
pub fn registration(handler: &str) -> Option<Vec<RegistryValue>> {
    let command = open_command(handler)?;
    let value = |key: &str, name: &'static str, data: &str| RegistryValue { key: key.to_owned(), name, data: data.to_owned() };
    let icon = format!("{handler},0");
    Some(vec![
        value(CLASS_KEY, "", "Farloop link"),
        value(CLASS_KEY, "URL Protocol", ""),
        value(&format!(r"{CLASS_KEY}\DefaultIcon"), "", &icon),
        value(&format!(r"{CLASS_KEY}\Application"), "ApplicationName", APP_NAME),
        value(&format!(r"{CLASS_KEY}\Application"), "ApplicationDescription", DESCRIPTION),
        value(&format!(r"{CLASS_KEY}\shell\open\command"), "", &command),
        value(CLIENT_KEY, "", APP_NAME),
        value(&format!(r"{CLIENT_KEY}\DefaultIcon"), "", &icon),
        value(&format!(r"{CLIENT_KEY}\shell\open\command"), "", &format!("\"{handler}\"")),
        value(CAPABILITIES_KEY, "ApplicationName", APP_NAME),
        value(CAPABILITIES_KEY, "ApplicationDescription", DESCRIPTION),
        value(&format!(r"{CAPABILITIES_KEY}\StartMenu"), "StartMenuInternet", APP_NAME),
        value(&format!(r"{CAPABILITIES_KEY}\URLAssociations"), "http", PROG_ID),
        value(&format!(r"{CAPABILITIES_KEY}\URLAssociations"), "https", PROG_ID),
        value(REGISTERED_KEY, APP_NAME, CAPABILITIES_KEY),
    ])
}

/// The address that opens Windows Settings where the default browser is chosen. Windows
/// 11 (build 22000 and later) can open the page of one application; Windows 10 opens the
/// list of defaults, where the person picks "Web browser".
pub fn settings_uri(build: u32) -> String {
    if build >= 22_000 { format!("ms-settings:defaultapps?registeredAppUser={APP_NAME}") } else { "ms-settings:defaultapps".to_owned() }
}

/// `farloop browser …`. Returns the exit code.
pub fn command(arguments: &[String]) -> u8 {
    #[cfg(windows)]
    {
        windows::command(arguments)
    }
    #[cfg(not(windows))]
    {
        let _ = arguments;
        eprintln!("farloop: `farloop browser` is for Windows. On a Mac the Farloop app does this; on Linux see packaging/linux/farloop.desktop");
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGIN: &str = "https://id.example/authorize?response_type=code&redirect_uri=http%3A%2F%2F127.0.0.1%3A8085%2Fcb&state=S1";
    const HANDLER: &str = r"C:\Program Files\Farloop\farloop-open.exe";

    fn decision(route: RouteName, browser: Option<&str>) -> Event {
        Event::Decision { route, attempt: None, sign_in_host: None, reason: "because".to_owned(), browser: browser.map(str::to_owned) }
    }

    #[test]
    fn only_http_and_https_links_are_opened() {
        for good in [
            "https://example.com/",
            "http://example.com",
            "HTTPS://EXAMPLE.COM/a?b=c#d",
            "Http://localhost:3000/",
            "https://example.com/a b\"c'd<e>%20&f=|g",
            "https://user:pass@example.com:8443/x",
            "http://[::1]:8080/",
            LOGIN,
        ] {
            assert_eq!(web_url(good), Some(good), "{good}");
        }
        // The spaces around a link are not part of it.
        assert_eq!(web_url("  https://example.com/  "), Some("https://example.com/"));

        for bad in [
            "",
            " ",
            "example.com",
            "www.example.com/path",
            "file:///C:/Windows/System32/calc.exe",
            "FILE://server/share/run.bat",
            r"C:\Windows\System32\calc.exe",
            r"\\server\share\run.exe",
            "calc.exe",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "ms-settings:defaultapps",
            "mailto:someone@example.com",
            "ftp://example.com/",
            "about:blank",
            "chrome://settings",
            "--no-sandbox",
            "--single-argument https://example.com/",
            "-url https://example.com/",
            "\"https://example.com/\"",
            "https:",
            "https:/",
            "https://",
            "https:///example.com",
            "http://?x",
            "http://#x",
            r"https://\example.com",
            "https:// example.com",
            "https//example.com",
            "httpss://example.com",
            "xhttps://example.com",
            "https://example.com/\r\nX-Injected: 1",
            "https://example.com/\u{0}",
            "https://example.com/\tx",
            "https://example.com/\u{7f}",
            "htt\u{e9}ps://example.com",
        ] {
            assert_eq!(web_url(bad), None, "{bad:?}");
        }
        assert_eq!(web_url(&format!("https://example.com/{}", "a".repeat(LONGEST_LINK))), None, "longer than Windows can pass on");
    }

    #[test]
    fn a_link_reaches_the_browser_as_it_arrived() {
        // Nothing is decoded, encoded, lowercased or cut.
        let odd = "HTTPS://Example.COM:443/A%2fB/../c?q=\"1\"&r=%00&s=a+b c#Frag";
        assert_eq!(web_url(odd), Some(odd));
        assert_eq!(first_look(Some(odd)), First::Forward(odd));
    }

    #[test]
    fn only_a_link_that_mentions_a_redirect_is_shown_to_the_daemon() {
        assert_eq!(first_look(Some("https://example.com/news")), First::Forward("https://example.com/news"));
        assert_eq!(first_look(Some(LOGIN)), First::Ask(LOGIN));
        assert_eq!(first_look(Some("https://example.com/?REDIRECT=1")), First::Ask("https://example.com/?REDIRECT=1"));
        assert!(matches!(first_look(Some("file:///C:/redirect.html")), First::Refuse(_)));
        assert!(matches!(first_look(Some("calc.exe?redirect_uri=x")), First::Refuse(_)));
        assert!(matches!(first_look(None), First::Refuse(_)));
    }

    #[test]
    fn only_a_clear_answer_keeps_a_link_out_of_the_browser() {
        assert_eq!(after_answer(Some(decision(RouteName::Phone, None))), Verdict::Phone { why: "because".into() });
        assert_eq!(
            after_answer(Some(decision(RouteName::Local, Some("ChromeHTML")))),
            Verdict::Browser { why: "because".into(), browser: Some("ChromeHTML".into()) }
        );
        // Offered to both: it opens here as well.
        assert!(matches!(after_answer(Some(decision(RouteName::Both, None))), Verdict::Browser { .. }));
        // The daemon is not running, is slow, or says something else: the link opens.
        for no_decision in [None, Some(Event::Error { message: "not a request".into() }), Some(Event::Done)] {
            assert_eq!(after_answer(no_decision), Verdict::Browser { why: "the daemon did not answer".into(), browser: None });
        }
    }

    #[test]
    fn the_link_is_everything_after_the_marker() {
        let line = |link: &str| format!("\"{HANDLER}\" {SINGLE_ARGUMENT} {link}");
        assert_eq!(link_in(&line("https://example.com/")), Some("https://example.com/"));
        assert_eq!(link_in(&line(LOGIN)), Some(LOGIN));
        // Quotes and spaces in a link do not end it, and cannot add an argument.
        let hostile = "https://example.com/\" --in \"FarloopURL\" \"file:///C:/x";
        assert_eq!(link_in(&line(hostile)), Some(hostile));
        let second_marker = "https://example.com/ --single-argument file:///C:/x";
        assert_eq!(link_in(&line(second_marker)), Some(second_marker));
        // A program path without spaces is not quoted.
        assert_eq!(link_in(r"C:\Farloop\farloop-open.exe --single-argument https://example.com/"), Some("https://example.com/"));
        // Something that is not a link is still returned whole, and refused afterwards.
        assert_eq!(link_in(&line("calc.exe")), Some("calc.exe"));
        assert!(matches!(first_look(link_in(&line("calc.exe"))), First::Refuse(_)));
        assert!(matches!(first_look(link_in(&line(hostile))), First::Forward(_)));

        for nothing in [
            "",
            "farloop-open.exe",
            &format!("\"{HANDLER}\""),
            &format!("\"{HANDLER}\" {SINGLE_ARGUMENT}"),
            &format!("\"{HANDLER}\" {SINGLE_ARGUMENT}   "),
            &format!("\"{HANDLER}\" {SINGLE_ARGUMENT}https://example.com/"),
            "\"unfinished",
        ] {
            assert_eq!(link_in(nothing), None, "{nothing:?}");
        }
    }

    #[test]
    fn a_link_typed_by_hand_is_the_one_argument() {
        assert_eq!(link_in("farloop-open.exe https://example.com/"), Some("https://example.com/"));
        assert_eq!(link_in(&format!("\"{HANDLER}\"  \"https://example.com/a b\" ")), Some("https://example.com/a b"));
        // Two arguments are not a link, and are not glued into one.
        assert_eq!(link_in("farloop-open.exe https://example.com/ file:///C:/x"), None);
        assert_eq!(link_in("farloop-open.exe \"https://example.com/\" \"file:///C:/x\""), None);
        assert!(matches!(first_look(link_in("farloop-open.exe --help")), First::Refuse(_)));
    }

    #[test]
    fn a_log_line_names_the_host_and_nothing_more() {
        assert_eq!(host_of(LOGIN), "id.example");
        assert_eq!(host_of("https://user:secret@example.com:8443/path?token=1"), "example.com");
        assert_eq!(host_of("http://[::1]:8080/cb?code=1"), "[::1]");
        assert_eq!(host_of("https://example.com"), "example.com");
        assert_eq!(host_of("https://example.com?code=SECRET"), "example.com");
        assert_eq!(host_of("https://example.com#code=SECRET"), "example.com");
    }

    #[test]
    fn a_link_is_never_handed_back_to_farloop() {
        for own in ["FarloopURL", "farloopurl", "FARLOOPURL"] {
            assert!(is_farloop(own) && !acceptable(own), "{own}");
        }
        // To Windows these mean "the default browser", which is Farloop.
        for scheme in ["http", "https", "HTTP", "Https"] {
            assert!(!acceptable(scheme), "{scheme}");
        }
        for not_a_name in ["", ".html", r"Applications\farloop-open.exe", r"FarloopURL\shell", "Chrome HTML", "a\"b", "a/b", "a\nb", &"x".repeat(201)]
        {
            assert!(!acceptable(not_a_name), "{not_a_name:?}");
        }
        for browser in
            ["ChromeHTML", "MSEdgeHTM", "FirefoxURL-308046B0AF4A39CB", "BraveHTML", "ChromeHTML.ABC123", "AppXq0fevzme2pys62n3e0fbqa7peapykr8v"]
        {
            assert!(acceptable(browser), "{browser}");
        }

        let installed = |id: &str| ["ChromeHTML", "MSEdgeHTM", "FarloopURL", "http"].contains(&id);
        let some = |id: &str| Some(id.to_owned());
        // Whatever is put first, Farloop is passed over.
        assert_eq!(choose([some("FarloopURL"), some("farloopurl"), some("http"), some("MSEdgeHTM")], installed).as_deref(), Some("MSEdgeHTM"));
        assert_eq!(choose([some("FarloopURL"), some("https"), None], installed), None);
        // With nothing else installed, nothing is opened. Farloop is not a fallback.
        assert_eq!(choose([some("FarloopURL"), some("ChromeHTML")], |id| id == "FarloopURL"), None);
    }

    #[test]
    fn ordinary_links_go_to_the_chosen_browser_then_the_one_before_then_any() {
        let installed = |id: &str| ["ChromeHTML", "MSEdgeHTM", "FirefoxURL-308046B0AF4A39CB"].contains(&id);
        let some = |id: &str| Some(id.to_owned());
        assert_eq!(choose([some("ChromeHTML"), some("MSEdgeHTM")], installed).as_deref(), Some("ChromeHTML"));
        // The chosen one was uninstalled: the next in line.
        assert_eq!(choose([some("OperaStable"), some("MSEdgeHTM")], installed).as_deref(), Some("MSEdgeHTM"));
        assert_eq!(choose([None, None, some("FirefoxURL-308046B0AF4A39CB")], installed).as_deref(), Some("FirefoxURL-308046B0AF4A39CB"));
        assert_eq!(choose([None, some("")], installed), None);
        assert_eq!(choose(Vec::new(), installed), None);

        // A later candidate is not even looked at once an earlier one will do.
        let mut looked = false;
        let later = std::iter::once_with(|| {
            looked = true;
            some("MSEdgeHTM")
        });
        assert_eq!(choose(std::iter::once(some("ChromeHTML")).chain(later), installed).as_deref(), Some("ChromeHTML"));
        assert!(!looked);
    }

    #[test]
    fn the_command_windows_runs_keeps_the_link_last_and_whole() {
        assert_eq!(open_command(HANDLER).unwrap(), r#""C:\Program Files\Farloop\farloop-open.exe" --single-argument %1"#);
        assert_eq!(open_command(r"\\server\tools\farloop-open.exe").unwrap(), r#""\\server\tools\farloop-open.exe" --single-argument %1"#);
        // What Windows would read as its own, or could not find, is not written.
        for bad in [
            "",
            "farloop-open.exe",
            r"bin\farloop-open.exe",
            r"C:farloop-open.exe",
            "C:/Farloop/farloop-open.exe",
            r#"C:\Far"loop\farloop-open.exe"#,
            r"C:\100%\farloop-open.exe",
            r"C:\%1\farloop-open.exe",
            "C:\\Farloop\n\\farloop-open.exe",
        ] {
            assert_eq!(open_command(bad), None, "{bad:?}");
            assert_eq!(registration(bad), None, "{bad:?}");
        }
        // The command and the reader agree: what Windows puts in for %1 comes out again.
        let link = "https://example.com/a b\"c";
        assert_eq!(link_in(&open_command(HANDLER).unwrap().replace("%1", link)), Some(link));
    }

    #[test]
    fn the_registry_values_are_exactly_these() {
        let written: Vec<(String, &str, String)> =
            registration(HANDLER).unwrap().into_iter().map(|value| (value.key, value.name, value.data)).collect();
        let expected: Vec<(&str, &str, &str)> = vec![
            (r"Software\Classes\FarloopURL", "", "Farloop link"),
            (r"Software\Classes\FarloopURL", "URL Protocol", ""),
            (r"Software\Classes\FarloopURL\DefaultIcon", "", r"C:\Program Files\Farloop\farloop-open.exe,0"),
            (r"Software\Classes\FarloopURL\Application", "ApplicationName", "Farloop"),
            (r"Software\Classes\FarloopURL\Application", "ApplicationDescription", DESCRIPTION),
            (r"Software\Classes\FarloopURL\shell\open\command", "", r#""C:\Program Files\Farloop\farloop-open.exe" --single-argument %1"#),
            (r"Software\Clients\StartMenuInternet\Farloop", "", "Farloop"),
            (r"Software\Clients\StartMenuInternet\Farloop\DefaultIcon", "", r"C:\Program Files\Farloop\farloop-open.exe,0"),
            (r"Software\Clients\StartMenuInternet\Farloop\shell\open\command", "", r#""C:\Program Files\Farloop\farloop-open.exe""#),
            (r"Software\Clients\StartMenuInternet\Farloop\Capabilities", "ApplicationName", "Farloop"),
            (r"Software\Clients\StartMenuInternet\Farloop\Capabilities", "ApplicationDescription", DESCRIPTION),
            (r"Software\Clients\StartMenuInternet\Farloop\Capabilities\StartMenu", "StartMenuInternet", "Farloop"),
            (r"Software\Clients\StartMenuInternet\Farloop\Capabilities\URLAssociations", "http", "FarloopURL"),
            (r"Software\Clients\StartMenuInternet\Farloop\Capabilities\URLAssociations", "https", "FarloopURL"),
            (r"Software\RegisteredApplications", "Farloop", r"Software\Clients\StartMenuInternet\Farloop\Capabilities"),
        ];
        assert_eq!(written, expected.into_iter().map(|(key, name, data)| (key.to_owned(), name, data.to_owned())).collect::<Vec<_>>());
    }

    #[test]
    fn farloop_claims_web_links_and_nothing_else() {
        let values = registration(HANDLER).unwrap();
        let claimed: Vec<&str> = values.iter().filter(|value| value.key.ends_with(r"\URLAssociations")).map(|value| value.name).collect();
        assert_eq!(claimed, ["http", "https"]);
        // No file types: a page saved on disk still opens in the browser.
        assert!(!values.iter().any(|value| value.key.contains("FileAssociations") || value.key.contains("MIMEAssociations")));
        // The name in the list of applications is the name of the capabilities' application.
        let listed = values.iter().find(|value| value.key == REGISTERED_KEY).unwrap();
        assert_eq!((listed.name, listed.data.as_str()), (APP_NAME, CAPABILITIES_KEY));
        // Everything is under the current user, in keys that unregistering removes.
        for value in &values {
            assert!(value.key.starts_with(r"Software\"), "{}", value.key);
            let removed = REMOVED_KEYS.iter().any(|key| value.key == *key || value.key.starts_with(&format!(r"{key}\")));
            assert!(removed || (value.key == REGISTERED_KEY && value.name == APP_NAME), "{} is left behind", value.key);
        }
    }

    #[test]
    fn settings_open_at_farloop_where_windows_can() {
        assert_eq!(settings_uri(26_100), "ms-settings:defaultapps?registeredAppUser=Farloop");
        assert_eq!(settings_uri(22_000), "ms-settings:defaultapps?registeredAppUser=Farloop");
        assert_eq!(settings_uri(19_045), "ms-settings:defaultapps");
        assert_eq!(settings_uri(17_763), "ms-settings:defaultapps");
    }
}
