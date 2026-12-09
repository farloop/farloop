//! The calls into Windows behind `browser`: the registry, the default browser, Settings,
//! and handing a link to a browser.
//!
//! A desktop app calls the functions here. `farloop browser …` runs the same ones from a
//! terminal, and `farloop-open.exe` is `handle_link`.

use std::io::{self, Write};
use std::mem::zeroed;
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::time::Instant;

use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx};
use windows_sys::Win32::System::Environment::GetCommandLineW;
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::Shell::{
    ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_IS_PROTOCOL, ASSOCSTR, ASSOCSTR_EXECUTABLE, ASSOCSTR_FRIENDLYAPPNAME, ASSOCSTR_PROGID, AssocQueryStringW,
    SEE_MASK_CLASSNAME, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, SHELLEXECUTEINFOW,
    SHLoadIndirectString, ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};

use super::{
    APP_NAME, Browser, DAEMON_FILE, DECISION_PATIENCE, First, HANDLER_FILE, ORDINARY, OWN_KEY, PREVIOUS_VALUE, REGISTERED_KEY, REMOVED_KEYS,
    RegistryValue, Verdict, acceptable, after_answer, choose, first_look, host_of, is_farloop, link_in, registration, settings_uri, web_url,
};
use crate::client::Connection;
use crate::ipc::{Event, Request};
use crate::paths::Paths;
use crate::win::registry::{Key, Root, remove_tree};
use crate::win::{text_at, text_in, wide};

// MARK: Asking Windows about handlers

/// One thing Windows knows about a handler or a scheme, such as the program behind it.
fn association(flags: u32, what: ASSOCSTR, of: &str) -> Option<String> {
    let of = wide(of).ok()?;
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: `of` is zero-ended, and the buffer is `length` units long and writable.
    let found = unsafe { AssocQueryStringW(flags, what, of.as_ptr(), null(), buffer.as_mut_ptr(), &mut length) };
    (found == 0).then(|| text_in(&buffer)).filter(|text| !text.is_empty())
}

/// The handler that is the default for `http` or `https` right now, by its registry name.
pub fn default_for(scheme: &str) -> Option<String> {
    association(ASSOCF_IS_PROTOCOL, ASSOCSTR_PROGID, scheme)
}

/// Whether Farloop is the default for `http`, and for `https`. Windows keeps the two apart.
pub fn is_default() -> (bool, bool) {
    let farloop = |scheme: &str| default_for(scheme).is_some_and(|id| is_farloop(&id));
    (farloop("http"), farloop("https"))
}

/// True when a handler of this name is registered and can open something.
fn is_handler(id: &str) -> bool {
    let key = format!(r"Software\Classes\{id}\shell\open");
    Key::open(Root::User, &key).is_some() || Key::open(Root::Machine, &key).is_some()
}

/// The name of the program behind a handler, to show a person.
fn name_of(id: &str) -> String {
    association(ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_FRIENDLYAPPNAME, id).unwrap_or_else(|| id.to_owned())
}

/// Where `farloop-open.exe` is: next to the program that is running.
pub fn handler_path() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name(HANDLER_FILE))
}

fn same_file(one: &Path, other: &Path) -> bool {
    let spelled = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().to_lowercase();
    spelled(one) == spelled(other)
}

/// True when handing a link to this handler would bring it back to Farloop: the handler
/// is Farloop's by name, or the program behind it is Farloop's link handler, under
/// whatever name it was registered.
fn leads_back_here(id: &str) -> bool {
    if is_farloop(id) {
        return true;
    }
    let Some(program) = association(ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_EXECUTABLE, id).map(PathBuf::from) else { return false };
    let named_like_ours = program.file_name().is_some_and(|name| name.eq_ignore_ascii_case(HANDLER_FILE));
    named_like_ours || handler_path().is_ok_and(|own| same_file(&program, &own))
}

// MARK: Registering

/// Offers Farloop to Windows as a browser, for this account. Doing it again changes nothing.
///
/// This does not make Farloop the default. Windows lets only the person do that, in
/// Settings: see `open_settings`.
pub fn register() -> io::Result<()> {
    let handler = handler_path()?;
    if !handler.is_file() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is not there. It belongs next to {DAEMON_FILE}", handler.display())));
    }
    let values = handler.to_str().and_then(registration).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} cannot be written to the registry: a path with \" or % in it would be misread", handler.display()),
        )
    })?;
    remember_previous();
    write("", &values)?;
    tell_windows();
    Ok(())
}

/// Writes the values under the current user's settings. `under` is empty, except in tests,
/// which write below a key of their own and leave the real registration alone.
fn write(under: &str, values: &[RegistryValue]) -> io::Result<()> {
    values.iter().try_for_each(|value| Key::create(&format!("{under}{}", value.key))?.set_text(value.name, &value.data))
}

/// True when every one of the values is there as written.
fn present(under: &str, values: &[RegistryValue]) -> bool {
    let read = |value: &RegistryValue| Key::open(Root::User, &format!("{under}{}", value.key)).and_then(|key| key.text(value.name));
    values.iter().all(|value| read(value).is_some_and(|data| data == value.data))
}

/// Removes everything `write` wrote, and Farloop's own notes.
fn remove(under: &str) -> io::Result<()> {
    let listed = format!("{under}{REGISTERED_KEY}");
    if Key::open(Root::User, &listed).is_some() {
        Key::create(&listed)?.remove(APP_NAME)?;
    }
    REMOVED_KEYS.iter().try_for_each(|key| remove_tree(&format!("{under}{key}")))
}

/// Takes Farloop out of the list of browsers again. If it was the default, Windows goes
/// back to asking the person which browser to use.
pub fn unregister() -> io::Result<()> {
    remove("")?;
    tell_windows();
    Ok(())
}

/// True when everything `register` writes is there, for the handler next to this program.
pub fn is_registered() -> bool {
    handler_path().ok().and_then(|handler| registration(handler.to_str()?)).is_some_and(|values| present("", &values))
}

/// Windows is told that the list of handlers changed, so that Settings shows the change.
fn tell_windows() {
    // SAFETY: this notice takes no items.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) };
}

/// Notes which browser is the default now, while that is still another one, so that
/// ordinary links keep going there once Farloop is chosen.
fn remember_previous() {
    if let Some(current) = default_for("http").filter(|id| acceptable(id))
        && let Ok(notes) = Key::create(OWN_KEY)
    {
        let _ = notes.set_text(PREVIOUS_VALUE, &current);
    }
}

/// The browser that was the default before Farloop, if it was noted and is still installed.
pub fn previous_default() -> Option<Browser> {
    let id = Key::open(Root::User, OWN_KEY)?.text(PREVIOUS_VALUE)?;
    (acceptable(&id) && is_handler(&id)).then(|| Browser { name: name_of(&id), id })
}

// MARK: The browsers on this computer

/// A name Windows stores as a reference into a program's resources, read out.
fn shown(name: &str) -> String {
    if !name.starts_with('@') {
        return name.to_owned();
    }
    let Ok(reference) = wide(name) else { return String::new() };
    let mut buffer = [0u16; 512];
    // SAFETY: `reference` is zero-ended, and the buffer is as long as it is said to be.
    let read = unsafe { SHLoadIndirectString(reference.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32, null()) };
    if read == 0 { text_in(&buffer) } else { String::new() }
}

/// The browsers installed for this account or for the computer, Farloop left out: every
/// application that tells Windows it opens `https` (or `http`) links.
pub fn installed() -> Vec<Browser> {
    let mut browsers: Vec<Browser> = Vec::new();
    for root in [Root::User, Root::Machine] {
        let Some(listed) = Key::open(root, REGISTERED_KEY) else { continue };
        for (_, path) in listed.texts() {
            // Each line of the list points at what one application says it can open.
            let Some(capabilities) = Key::open(root, &path) else { continue };
            let Some(schemes) = Key::open(root, &format!(r"{path}\URLAssociations")) else { continue };
            let Some(id) = schemes.text("https").or_else(|| schemes.text("http")) else { continue };
            if !acceptable(&id) || !is_handler(&id) || leads_back_here(&id) || browsers.iter().any(|known| known.id.eq_ignore_ascii_case(&id)) {
                continue;
            }
            let name = capabilities.text("ApplicationName").map(|name| shown(&name)).filter(|name| !name.is_empty());
            browsers.push(Browser { name: name.unwrap_or_else(|| name_of(&id)), id });
        }
    }
    // Internet Explorer is still listed on Windows 10 and no longer opens pages itself.
    browsers.sort_by_key(|browser| browser.id.to_ascii_uppercase().starts_with("IE."));
    browsers
}

/// What the person chose with `farloop set browser`, read from the daemon's settings file.
/// The link handler reads it itself: most links never go near the daemon.
pub fn chosen() -> Option<String> {
    let settings = std::fs::read(Paths::locate().ok()?.config).ok()?;
    let settings: serde_json::Value = serde_json::from_slice(&settings).ok()?;
    settings.get("browser")?.as_str().map(str::to_owned)
}

/// The browser ordinary links go to. See `browser::choose` for the order.
pub fn target(named: Option<&str>) -> Option<String> {
    let candidates = std::iter::once_with(|| named.map(str::to_owned))
        .chain(std::iter::once_with(chosen))
        .chain(std::iter::once_with(|| default_for("https")))
        .chain(std::iter::once_with(|| Key::open(Root::User, OWN_KEY)?.text(PREVIOUS_VALUE)));
    choose(candidates, |id| is_handler(id) && !leads_back_here(id)).or_else(|| installed().into_iter().next().map(|browser| browser.id))
}

// MARK: Opening

/// Has the Windows shell open something. With a handler's name, that handler opens it,
/// whatever the default is; the shell builds the handler's command, as it does for every
/// link the person clicks.
fn shell_open(what: &str, handler: Option<&str>) -> io::Result<()> {
    let what = wide(what)?;
    let handler = handler.map(wide).transpose()?;
    // SAFETY: every text passed is zero-ended and outlives the call, and the structure
    // says its own size.
    unsafe {
        // The shell may hand the work to a component that needs this. A second call on
        // the same thread is harmless.
        CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        // This program was started by the click, so it may put a window in front. The
        // browser it starts is given the same right.
        AllowSetForegroundWindow(ASFW_ANY);
        let mut request: SHELLEXECUTEINFOW = zeroed();
        request.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        // Finished before returning, because this program may end right after; and no
        // error boxes, because nobody asked this program anything.
        request.fMask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | if handler.is_some() { SEE_MASK_CLASSNAME } else { 0 };
        request.lpFile = what.as_ptr();
        request.lpClass = handler.as_ref().map_or(null(), |handler| handler.as_ptr());
        request.nShow = SW_SHOWNORMAL;
        if ShellExecuteExW(&mut request) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Opens a link in one browser, named by its handler. Refuses anything that is not an
/// `http` or `https` link, and any handler that leads back to Farloop.
pub fn open_in(id: &str, url: &str) -> io::Result<()> {
    let refused = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, why.to_owned());
    let url = web_url(url).ok_or_else(|| refused("only http and https links are opened"))?;
    if !acceptable(id) || leads_back_here(id) {
        return Err(refused("that would hand the link back to Farloop, or is not a browser's name"));
    }
    if !is_handler(id) {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("no browser is registered as {id}")));
    }
    shell_open(url, Some(id))
}

/// Opens an ordinary link in the person's own browser. `named` is a browser the caller
/// already knows of. Returns the handler it went to.
pub fn forward(url: &str, named: Option<&str>) -> io::Result<String> {
    if web_url(url).is_none() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "only http and https links are opened"));
    }
    let id = target(named).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no browser to open links with"))?;
    open_in(&id, url).map(|()| id)
}

/// The build of Windows this is, such as 19045 or 26100.
fn windows_build() -> u32 {
    // SAFETY: an all-zero block is valid here, and its size is set before the call.
    unsafe {
        let mut version: OSVERSIONINFOW = zeroed();
        version.dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32;
        RtlGetVersion(&mut version);
        version.dwBuildNumber
    }
}

/// Opens Windows Settings where the person makes Farloop the default browser.
pub fn open_settings() -> io::Result<()> {
    // Noted here as well: this is the last moment before the default changes.
    remember_previous();
    shell_open(&settings_uri(windows_build()), None)
}

/// Opens Windows Settings on the list of default apps, where the person gives the choice
/// of browser back to another one. A program cannot make that choice for them.
pub fn open_default_apps() -> io::Result<()> {
    shell_open("ms-settings:defaultapps", None)
}

// MARK: The link handler

/// Where the handler notes what it did, when it is being tested: with `FARLOOP_OPEN_TRACE`
/// set to a file, each decision is added to the file and no browser is opened. A line
/// holds the site and the reason, never the link.
struct Trace(Option<PathBuf>);

impl Trace {
    fn note(&self, line: &str) {
        let Some(file) = &self.0 else { return };
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// Asks the daemon about a link that might be a login. The whole exchange gets
/// `DECISION_PATIENCE` and no more. Also says whether there is a daemon at all.
fn ask(url: &str) -> (Option<Event>, bool) {
    let deadline = Instant::now() + DECISION_PATIENCE;
    let Ok(paths) = Paths::locate() else { return (None, false) };
    let mut connection = match Connection::connect_within(&paths, DECISION_PATIENCE) {
        Ok(connection) => connection,
        Err(error) => return (None, error.kind() != io::ErrorKind::NotFound),
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() || connection.set_read_timeout(Some(left)).is_err() {
        return (None, true);
    }
    (connection.ask(&Request::Open { url: url.to_owned(), route: None, wait: false }).ok(), true)
}

/// `farloop-open.exe`: does what is to be done with the one link Windows started it with,
/// and returns the exit code.
pub fn handle_link() -> u8 {
    // SAFETY: Windows keeps the command line in place for as long as the program runs.
    let command_line = unsafe { text_at(GetCommandLineW()) };
    let trace = Trace(std::env::var_os("FARLOOP_OPEN_TRACE").map(PathBuf::from));
    let to_browser = |url: &str, named: Option<&str>, why: &str| -> u8 {
        let Some(id) = target(named) else {
            trace.note(&format!("nowhere {} (no browser to open links with)", host_of(url)));
            return 3;
        };
        trace.note(&format!("browser {} in {id} ({why})", host_of(url)));
        if trace.0.is_some() || open_in(&id, url).is_ok() { 0 } else { 3 }
    };
    match first_look(link_in(&command_line)) {
        First::Refuse(why) => {
            trace.note(&format!("refused ({why})"));
            2
        }
        First::Forward(url) => to_browser(url, None, ORDINARY),
        First::Ask(url) => {
            let (answer, daemon_is_there) = ask(url);
            let code = match after_answer(answer) {
                Verdict::Phone { why } => {
                    trace.note(&format!("phone {} ({why})", host_of(url)));
                    0
                }
                Verdict::Browser { why, browser } => to_browser(url, browser.as_deref(), &why),
            };
            // The link is on its way. A daemon that was not running is started now, so
            // that the next login is seen: the Mac app does the same.
            if !daemon_is_there
                && trace.0.is_none()
                && let Ok(daemon) = std::env::current_exe().map(|own| own.with_file_name(DAEMON_FILE))
                && daemon.is_file()
            {
                let _ = crate::platform::start_detached(&daemon, &["daemon"]);
            }
            code
        }
    }
}

// MARK: `farloop browser …`

fn failed(what: &str, error: io::Error) -> u8 {
    eprintln!("farloop: {what}: {error}");
    1
}

/// `farloop browser register | unregister | status | list | settings | open`.
pub fn command(arguments: &[String]) -> u8 {
    let has = |flag: &str| arguments.iter().any(|argument| argument == flag);
    let json = has("--json");
    match arguments.first().map(String::as_str) {
        Some("register") => match register() {
            Ok(()) => {
                println!("Farloop is now one of the browsers Windows offers for your account.");
                println!("To choose it, run `farloop browser settings` and pick Farloop for HTTP and HTTPS.");
                0
            }
            Err(error) => failed("could not register", error),
        },
        Some("unregister") => match unregister() {
            Ok(()) => {
                println!("Farloop is no longer offered as a browser.");
                0
            }
            Err(error) => failed("could not unregister", error),
        },
        Some("settings") => match open_settings() {
            Ok(()) => 0,
            Err(error) => failed("could not open Windows Settings", error),
        },
        Some("list") => {
            let browsers = installed();
            if json {
                println!("{}", serde_json::to_string_pretty(&browsers).unwrap_or_default());
            } else {
                browsers.iter().for_each(|browser| println!("{}  {}", browser.id, browser.name));
            }
            0
        }
        Some("status") => {
            let ((http, https), registered) = (is_default(), is_registered());
            let previous = previous_default();
            let goes_to = target(None).map(|id| Browser { name: name_of(&id), id });
            if json {
                let status = serde_json::json!({
                    "registered": registered, "default_http": http, "default_https": https,
                    "handler": handler_path().ok().map(|path| path.display().to_string()),
                    "previous": previous, "ordinary_links": goes_to,
                });
                println!("{}", serde_json::to_string_pretty(&status).unwrap_or_default());
                return 0;
            }
            println!("Offered to Windows as a browser: {}", if registered { "yes" } else { "no. Run: farloop browser register" });
            println!(
                "Default for http links: {}",
                if http { "Farloop".to_owned() } else { default_for("http").map_or("nothing".to_owned(), |id| name_of(&id)) }
            );
            println!(
                "Default for https links: {}",
                if https { "Farloop".to_owned() } else { default_for("https").map_or("nothing".to_owned(), |id| name_of(&id)) }
            );
            if registered && !(http && https) {
                println!("To choose Farloop, run: farloop browser settings");
            }
            if let Some(previous) = previous {
                println!("The default before Farloop: {} ({})", previous.name, previous.id);
            }
            match goes_to {
                Some(browser) => println!("Ordinary links open in: {} ({})", browser.name, browser.id),
                None => println!("Ordinary links open in: nothing. No other browser was found"),
            }
            0
        }
        Some("open") => {
            let named = arguments.iter().position(|argument| argument == "--in").and_then(|flag| arguments.get(flag + 1));
            let url = arguments.iter().skip(1).find(|argument| !argument.starts_with("--") && Some(*argument) != named);
            let Some(url) = url else {
                eprintln!("usage: farloop browser open <url> [--in <browser-id>]");
                return 1;
            };
            let opened = match named {
                Some(id) => open_in(id, url).map(|()| id.clone()),
                None => forward(url, None),
            };
            match opened {
                Ok(id) => {
                    println!("Opened in {} ({id}).", name_of(&id));
                    0
                }
                Err(error) => failed("not opened", error),
            }
        }
        _ => {
            eprintln!("usage: farloop browser register | unregister | status [--json] | list [--json] | settings | open <url> [--in <browser-id>]");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_that_are_not_web_links_are_refused_before_anything_is_started() {
        for bad in ["file:///C:/Windows/System32/calc.exe", r"C:\Windows\System32\calc.exe", "calc.exe", "ms-settings:defaultapps", "--version", ""] {
            let refused = open_in("MSEdgeHTM", bad).expect_err(bad);
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{bad}");
        }
    }

    #[test]
    fn a_link_is_never_handed_to_farloop_or_to_the_default() {
        for back in ["FarloopURL", "farloopurl", "http", "https", "", r"FarloopURL\shell", ".html"] {
            let refused = open_in(back, "https://example.com/").expect_err(back);
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{back}");
        }
        // A handler nobody registered is not started either.
        assert_eq!(open_in("NoSuchBrowserHTML", "https://example.com/").unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn the_target_for_ordinary_links_is_never_farloop() {
        for named in [None, Some("FarloopURL"), Some("http"), Some("NoSuchBrowserHTML")] {
            if let Some(id) = target(named) {
                assert!(acceptable(&id) && !leads_back_here(&id), "{named:?} gave {id}");
            }
        }
        for browser in installed() {
            assert!(!is_farloop(&browser.id) && !browser.name.is_empty(), "{browser:?}");
            assert!(is_handler(&browser.id));
        }
    }

    /// A key of this test's own, so that the real registration is never touched.
    fn scratch_key() -> String {
        let mut bytes = [0u8; 6];
        getrandom::fill(&mut bytes).unwrap();
        format!(r"Software\FarloopTest-{}", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>())
    }

    #[test]
    fn registering_writes_every_value_and_unregistering_leaves_nothing() {
        let root = scratch_key();
        let under = format!(r"{root}\");
        let values = registration(r"C:\Program Files\Farloop\farloop-open.exe").unwrap();
        assert!(!present(&under, &values));

        write(&under, &values).unwrap();
        assert!(present(&under, &values));
        // Written again, nothing changes.
        write(&under, &values).unwrap();
        assert!(present(&under, &values));
        let command = Key::open(Root::User, &format!(r"{under}Software\Classes\FarloopURL\shell\open\command")).unwrap();
        assert_eq!(command.text("").unwrap(), r#""C:\Program Files\Farloop\farloop-open.exe" --single-argument %1"#);

        // A registration for a program somewhere else is not this one.
        let moved = registration(r"D:\Elsewhere\farloop-open.exe").unwrap();
        assert!(!present(&under, &moved));
        // Another application's line in the list is left alone.
        let listed = format!(r"{under}{REGISTERED_KEY}");
        Key::create(&listed).unwrap().set_text("Some Browser", r"Software\Clients\StartMenuInternet\Some Browser\Capabilities").unwrap();

        remove(&under).unwrap();
        assert!(!present(&under, &values));
        for key in REMOVED_KEYS {
            assert!(Key::open(Root::User, &format!("{under}{key}")).is_none(), "{key} is left behind");
        }
        let left = Key::open(Root::User, &listed).unwrap().texts();
        assert_eq!(left.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["Some Browser"]);
        // Removing what is not there is fine.
        remove(&under).unwrap();
        remove_tree(&root).unwrap();
        assert!(Key::open(Root::User, &root).is_none());
    }

    #[test]
    fn the_default_browser_can_be_asked_about() {
        // Which browser it is depends on the computer. Asking must work and must agree
        // with itself.
        let (http, https) = is_default();
        assert_eq!(http, default_for("http").is_some_and(|id| is_farloop(&id)));
        assert_eq!(https, default_for("https").is_some_and(|id| is_farloop(&id)));
        assert!(windows_build() >= 17_763, "Windows 10 version 1809 or later");
        assert!(handler_path().unwrap().ends_with(HANDLER_FILE));
    }
}
