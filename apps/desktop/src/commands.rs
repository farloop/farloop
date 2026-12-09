//! What the window may ask for. Each function here is one command; `build.rs` and
//! `capabilities/main.json` list them, and nothing else can be called from the page.
//!
//! Two things are kept away from the page on purpose. A pairing code is turned into the
//! squares of its QR code before it leaves this file. A setup key stays here: the page
//! gets a shortened form to show, and copying is done from this side.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use farloop::ipc::{Event, Request};
use farloop::paths::Paths;
use farloop::tunnel::host_of;
use serde::Serialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_clipboard_manager::ClipboardExt as _;
use zeroize::Zeroizing;

use crate::daemon::{self, Keeper, Link};
use crate::default_browser::{self, Browser};
use crate::{command_line, qr, store};

/// How long the daemon gets to answer a plain question.
const SOON: Duration = Duration::from_millis(1500);
/// The longest wait for the next thing the daemon says while pairing.
const PAIRING: Duration = Duration::from_secs(150);
const DOWNLOAD_PAGE: &str = "https://farloop.dev/#download";
const INSTALL_LINE: &str = "curl -fsSL https://farloop.dev/install.sh | sh";

/// What the commands share.
#[derive(Default)]
pub struct Shared {
    pub keeper: Arc<Keeper>,
    /// Started at login: the window stays away until it is asked for.
    pub background: AtomicBool,
    /// Whether a tray icon is shown. Without one the window offers `Quit Farloop`.
    pub tray: AtomicBool,
    /// Counts the pairing and remote-machine flows, so that a late answer to one that
    /// was given up is not shown.
    rounds: AtomicU64,
    pairing: Mutex<Option<Arc<AtomicBool>>>,
    remote: Mutex<RemoteFlow>,
}

#[derive(Default)]
struct RemoteFlow {
    cancelled: Option<Arc<AtomicBool>>,
    /// The setup key, from the daemon's answer until `Done`. Wiped when dropped.
    key: Option<Zeroizing<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Runs something that waits (for the daemon, for a system tool) off the window's thread.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|error| error.to_string())
}

/// A request to the daemon, checked against `farloop::ipc` on its way out.
fn request(shape: Value) -> Result<Request, String> {
    serde_json::from_value(shape).map_err(|error| error.to_string())
}

/// Sends a request the daemon answers with `done`.
fn change(shape: Value) -> Result<(), String> {
    match daemon::ask(&request(shape)?, SOON) {
        Ok(Event::Done) => Ok(()),
        Ok(Event::Error { message, .. }) => Err(sentence(&message)),
        _ => Err("Farloop did not answer.".to_owned()),
    }
}

/// The daemon's messages begin in lower case and have no full stop.
fn sentence(message: &str) -> String {
    let mut characters = message.trim().chars();
    let Some(first) = characters.next() else { return String::new() };
    let text: String = first.to_uppercase().chain(characters).collect();
    if text.ends_with(['.', '!', '?', ':']) { text } else { text + "." }
}

// MARK: The app itself

#[derive(Serialize)]
pub struct About {
    /// `windows`, `linux` or `macos`.
    system: &'static str,
    /// What the loop's near station is called: "This PC", "This computer".
    computer: &'static str,
    /// The same inside a sentence: "this PC".
    this_computer: &'static str,
    version: &'static str,
    /// How far first run got. Asked for at once, so that the window can open on the
    /// right screen without waiting for anything slow.
    first_run: FirstRun,
}

pub fn this_computer() -> &'static str {
    if cfg!(windows) {
        "this PC"
    } else if cfg!(target_os = "macos") {
        "this Mac"
    } else {
        "this computer"
    }
}

#[tauri::command]
pub fn about() -> About {
    let computer = if cfg!(windows) {
        "This PC"
    } else if cfg!(target_os = "macos") {
        "This Mac"
    } else {
        "This computer"
    };
    let stored = store::load();
    About {
        system: std::env::consts::OS,
        computer,
        this_computer: this_computer(),
        version: env!("CARGO_PKG_VERSION"),
        first_run: FirstRun { done: stored.first_run_done, step: stored.first_run_step },
    }
}

/// The page has drawn itself: the window can be shown without a flash of nothing.
#[tauri::command]
pub fn ui_ready(app: AppHandle, shared: State<'_, Shared>) {
    if !shared.background.load(Ordering::Relaxed) {
        crate::app::show(&app, None);
    }
}

#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

// MARK: How things stand

/// The daemon's `status` answer as it is, with `remotes`. `null` when no daemon answers.
#[tauri::command]
pub async fn status() -> Result<Option<Value>, String> {
    blocking(|| {
        let status = daemon::status(Duration::from_millis(600))?;
        let mut answer = serde_json::to_value(&status.event).ok()?;
        answer["remotes"] = serde_json::to_value(&status.remotes).ok()?;
        Some(answer)
    })
    .await
}

#[tauri::command]
pub async fn start_daemon(shared: State<'_, Shared>) -> Result<(), String> {
    let keeper = Arc::clone(&shared.keeper);
    blocking(move || keeper.ensure_running()).await
}

#[tauri::command]
pub async fn set_policy(policy: String) -> Result<(), String> {
    blocking(move || change(json!({ "op": "set", "policy": policy }))).await?
}

// MARK: Pairing

/// What the window is told while pairing, as `pairing` events.
#[derive(Clone, Serialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
enum Pairing {
    Preparing { round: u64, message: String },
    Code { round: u64, squares: qr::Squares, host: String, hosted: bool, seconds: u64 },
    Paired { round: u64, phone: String, hosted: bool },
    Failed { round: u64, message: String },
}

/// Asks the daemon for a pairing code and follows the pairing to its end. With `tunnel`,
/// pairing is first switched to a tunnel from this computer. Returns the round, which
/// every `pairing` event of this attempt carries.
#[tauri::command]
pub fn pair_start(app: AppHandle, shared: State<'_, Shared>, tunnel: bool) -> u64 {
    let (round, cancelled) = begin_pairing(&shared);
    std::thread::spawn(move || pair(&app, round, &cancelled, tunnel));
    round
}

/// Sets the relay pairing goes through, then asks for a code.
#[tauri::command]
pub fn pair_with_relay(app: AppHandle, shared: State<'_, Shared>, address: String) -> u64 {
    let (round, cancelled) = begin_pairing(&shared);
    std::thread::spawn(move || match change(json!({ "op": "set", "relay": address.trim() })) {
        Ok(()) => pair(&app, round, &cancelled, false),
        Err(message) => tell(&app, &cancelled, Pairing::Failed { round, message }),
    });
    round
}

/// Abandons the code on screen: a late answer for it is ignored from now on, and the
/// daemon sees the connection close.
#[tauri::command]
pub fn pair_cancel(shared: State<'_, Shared>) {
    if let Some(cancelled) = lock(&shared.pairing).take() {
        cancelled.store(true, Ordering::Relaxed);
    }
}

fn begin_pairing(shared: &Shared) -> (u64, Arc<AtomicBool>) {
    let cancelled = Arc::new(AtomicBool::new(false));
    if let Some(before) = lock(&shared.pairing).replace(Arc::clone(&cancelled)) {
        before.store(true, Ordering::Relaxed);
    }
    (shared.rounds.fetch_add(1, Ordering::Relaxed) + 1, cancelled)
}

fn tell(app: &AppHandle, cancelled: &AtomicBool, event: Pairing) {
    if !cancelled.load(Ordering::Relaxed) {
        let _ = app.emit("pairing", event);
    }
}

fn pair(app: &AppHandle, round: u64, cancelled: &AtomicBool, tunnel: bool) {
    let failed = |message: &str| tell(app, cancelled, Pairing::Failed { round, message: message.to_owned() });
    let Ok(mut link) = Link::open() else {
        return failed("Farloop is not running. Start it from the Home tab and try again.");
    };
    let sent = request(json!({ "op": "pair", "tunnel": tunnel })).is_ok_and(|request| link.send(&request).is_ok());
    if !sent {
        return failed("Farloop did not answer.");
    }
    let mut through_tunnel = false;
    loop {
        // The daemon answers several times: that it is getting ready, the code, and
        // within two minutes how pairing ended.
        match link.next::<Event>(PAIRING, cancelled) {
            Ok(Some(Event::Preparing { message, .. })) => {
                tell(
                    app,
                    cancelled,
                    Pairing::Preparing {
                        round,
                        message: sentence(&message.replace("this computer", this_computer())).trim_end_matches('.').to_owned(),
                    },
                );
            }
            Ok(Some(Event::PairingCode { code, expires_in_seconds, relay, hosted, .. })) => {
                // The code holds a one-time secret: it becomes squares and is wiped.
                let code = Zeroizing::new(code);
                through_tunnel = hosted;
                match qr::squares(&code) {
                    Some(squares) => {
                        tell(app, cancelled, Pairing::Code { round, squares, host: host_of(&relay).to_owned(), hosted, seconds: expires_in_seconds })
                    }
                    None => return failed("The pairing code could not be drawn."),
                }
            }
            Ok(Some(Event::Paired { phone, .. })) => return tell(app, cancelled, Pairing::Paired { round, phone, hosted: through_tunnel }),
            Ok(Some(Event::Error { message, .. })) => return failed(&message),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => return failed("Farloop did not answer."),
        }
    }
}

#[tauri::command]
pub async fn unpair() -> Result<(), String> {
    blocking(|| change(json!({ "op": "unpair" }))).await?
}

// MARK: Remote machines

/// What the window is told while a remote machine is added, as `remote` events.
#[derive(Clone, Serialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
enum Remote {
    Asking {
        round: u64,
        phone: String,
        seconds: u64,
    },
    /// The key came. `shown` is the key shortened in the middle: the whole key stays
    /// on this side, and `remote_copy` puts it on the clipboard.
    Key {
        round: u64,
        name: String,
        shown: String,
        install: &'static str,
    },
    Failed {
        round: u64,
        message: String,
    },
}

/// Asks the phone to let a remote machine in. The answer arrives as `remote` events.
#[tauri::command]
pub fn remote_start(app: AppHandle, shared: State<'_, Shared>, name: String) -> Result<u64, String> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 40 {
        return Err("Give it a name of at most 40 characters.".to_owned());
    }
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let mut flow = lock(&shared.remote);
        if let Some(before) = flow.cancelled.replace(Arc::clone(&cancelled)) {
            before.store(true, Ordering::Relaxed);
        }
        flow.key = None;
    }
    let round = shared.rounds.fetch_add(1, Ordering::Relaxed) + 1;
    std::thread::spawn(move || add_remote(&app, round, &cancelled, name));
    Ok(round)
}

fn add_remote(app: &AppHandle, round: u64, cancelled: &AtomicBool, name: String) {
    use tauri::Manager as _;
    let say = |event: Remote| {
        if !cancelled.load(Ordering::Relaxed) {
            let _ = app.emit("remote", event);
        }
    };
    let failed = |message: &str| say(Remote::Failed { round, message: sentence(message) });
    let Ok(mut link) = Link::open() else { return failed("Farloop is not running") };
    if link.send(&Request::Remote { name }).is_err() {
        return failed("Farloop did not answer");
    }
    // Until the phone has been asked, the daemon answers at once. After that it waits
    // for the person, for as long as it said.
    let mut patience = Duration::from_secs(20);
    loop {
        match link.next::<Event>(patience, cancelled) {
            Ok(Some(Event::Asking { phone, expires_in_seconds })) => {
                let seconds = if expires_in_seconds == 0 { 300 } else { expires_in_seconds };
                patience = Duration::from_secs(seconds + 15);
                say(Remote::Asking { round, phone, seconds });
            }
            Ok(Some(Event::SetupKey { key, name })) => {
                let key = Zeroizing::new(key);
                let shown = shortened(&key);
                if cancelled.load(Ordering::Relaxed) {
                    return;
                }
                lock(&app.state::<Shared>().remote).key = Some(key);
                return say(Remote::Key { round, name, shown, install: INSTALL_LINE });
            }
            Ok(Some(Event::Error { message })) => return failed(&message),
            // Nothing else is said on this connection; anything else is passed over.
            Ok(Some(_)) => {}
            // Given up from the window: leaving closes the connection, which takes
            // the question back from the phone.
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => return,
            Ok(None) | Err(_) => return failed("Farloop did not answer"),
        }
    }
}

/// The key with its middle left out, for showing: its first and last characters are
/// enough to tell one key from another, and too few to use.
fn shortened(key: &str) -> String {
    let characters: Vec<char> = key.chars().collect();
    if characters.len() <= 40 {
        return "…".to_owned();
    }
    let head: String = characters[..14].iter().collect();
    let tail: String = characters[characters.len() - 6..].iter().collect();
    format!("{head}…{tail}")
}

/// Gives up the question on the phone, or forgets the key that is on screen.
#[tauri::command]
pub fn remote_cancel(shared: State<'_, Shared>) {
    let mut flow = lock(&shared.remote);
    if let Some(cancelled) = flow.cancelled.take() {
        cancelled.store(true, Ordering::Relaxed);
    }
    flow.key = None;
}

/// `Done` on the key's screen: the key is wiped from memory.
#[tauri::command]
pub fn remote_done(shared: State<'_, Shared>) {
    remote_cancel(shared);
}

/// Puts the two lines to run on the remote machine on the clipboard, whole.
#[tauri::command]
pub fn remote_copy(app: AppHandle, shared: State<'_, Shared>) -> Result<(), String> {
    let flow = lock(&shared.remote);
    let key = flow.key.as_ref().ok_or("The key is gone. Add the machine again.")?;
    let lines = Zeroizing::new(format!("{INSTALL_LINE}\nfarloop join {}", key.as_str()));
    app.clipboard().write_text(lines.as_str()).map_err(|_| "Copying did not work.".to_owned())
}

/// The whole key, for the one case where copying did not work and the person has to
/// select it by hand.
#[tauri::command]
pub fn remote_reveal(shared: State<'_, Shared>) -> Result<String, String> {
    lock(&shared.remote).key.as_ref().map(|key| key.as_str().to_owned()).ok_or_else(|| "The key is gone. Add the machine again.".to_owned())
}

#[tauri::command]
pub async fn forget_remote(id: String) -> Result<(), String> {
    blocking(move || {
        let mut link = Link::open().map_err(|_| "Farloop is not running.".to_owned())?;
        link.send(&Request::ForgetRemote { id }).map_err(|_| "Farloop did not answer.".to_owned())?;
        match link.next::<Event>(SOON, &AtomicBool::new(false)) {
            Ok(Some(Event::Done)) => Ok(()),
            Ok(Some(Event::Error { message })) => Err(sentence(&message)),
            _ => Err("Farloop did not answer.".to_owned()),
        }
    })
    .await?
}

// MARK: First run

/// The QR code of the page where the phone app is offered.
#[tauri::command]
pub fn download_code() -> Option<qr::Squares> {
    qr::squares(DOWNLOAD_PAGE)
}

/// Remembers how far first run got. `step` is the first step that is not finished.
#[tauri::command]
pub fn set_first_run(step: u8, done: bool) {
    store::update(|stored| {
        stored.first_run_step = step.clamp(1, 5);
        stored.first_run_done |= done;
    });
}

// MARK: Settings

#[derive(Serialize)]
pub struct Settings {
    browser: BrowserView,
    open_at_login: bool,
    command: CommandView,
    /// Whether a tray icon is shown. Without one, Settings offers `Quit Farloop`.
    tray: bool,
}

#[derive(Serialize)]
struct BrowserView {
    /// False where this build cannot make Farloop the default browser.
    available: bool,
    /// Whether the system knows Farloop as something that opens web links.
    registered: bool,
    is_default: bool,
    browsers: Vec<Browser>,
    /// The browser ordinary links go to: its id and its name.
    chosen: Option<String>,
    chosen_name: Option<String>,
}

#[derive(Serialize)]
struct CommandView {
    on_path: bool,
    /// What the button that puts it on the PATH says, when there is one to offer.
    offer: Option<&'static str>,
}

#[derive(Serialize)]
struct FirstRun {
    done: bool,
    step: u8,
}

/// The browser ordinary links go to: the one chosen, else whatever is the default now
/// when that is not Farloop, else the first one installed.
fn chosen_browser(browsers: &[Browser], is_default: bool) -> Option<Browser> {
    let installed = |id: &str| browsers.iter().find(|browser| browser.id == id).cloned();
    if let Some(browser) = store::load().browser.as_deref().and_then(installed) {
        return Some(browser);
    }
    if !is_default && let Some(browser) = default_browser::current().as_deref().and_then(installed) {
        return Some(browser);
    }
    browsers.first().cloned()
}

fn browser_view() -> BrowserView {
    let browsers = default_browser::list_browsers();
    let is_default = default_browser::is_default();
    let chosen = chosen_browser(&browsers, is_default);
    BrowserView {
        available: default_browser::available(),
        registered: default_browser::is_registered(),
        is_default,
        chosen: chosen.as_ref().map(|browser| browser.id.clone()),
        chosen_name: chosen.map(|browser| browser.name),
        browsers,
    }
}

/// The `farloop` command opens links too, and must not send them back to Farloop while
/// Farloop is the default browser: the daemon is told which browser to use then, and
/// told nothing when the system's own default is the right one.
fn tell_daemon_the_browser(view: &BrowserView) {
    let wanted = if view.is_default { view.chosen.clone().unwrap_or_default() } else { String::new() };
    let Some(status) = daemon::status(Duration::from_millis(600)) else { return };
    let Event::Status { browser, .. } = status.event else { return };
    if browser.unwrap_or_default() != wanted {
        let _ = change(json!({ "op": "set", "browser": wanted }));
    }
}

fn read_settings(app: &AppHandle, shared: &Shared) -> Settings {
    let browser = browser_view();
    tell_daemon_the_browser(&browser);
    Settings {
        browser,
        open_at_login: app.autolaunch().is_enabled().unwrap_or(false),
        command: CommandView { on_path: command_line::on_path().is_some(), offer: command_line::offer() },
        tray: shared.tray.load(Ordering::Relaxed),
    }
}

#[tauri::command]
pub async fn settings(app: AppHandle) -> Result<Settings, String> {
    blocking(move || {
        use tauri::Manager as _;
        read_settings(&app, &app.state::<Shared>())
    })
    .await
}

/// Makes Farloop the default browser. Where links went before is remembered first, so
/// that they keep going there.
#[tauri::command]
pub async fn make_default_browser(app: AppHandle) -> Result<Settings, String> {
    blocking(move || {
        use tauri::Manager as _;
        let before = browser_view();
        if let Some(browser) = before.chosen.filter(|_| !before.is_default) {
            store::update(|stored| stored.browser = Some(browser));
        }
        default_browser::make_default()?;
        Ok(read_settings(&app, &app.state::<Shared>()))
    })
    .await?
}

/// Makes the browser ordinary links go to the default again.
#[tauri::command]
pub async fn give_back_default_browser(app: AppHandle) -> Result<Settings, String> {
    blocking(move || {
        use tauri::Manager as _;
        let browser = browser_view().chosen.ok_or("No other browser is installed.")?;
        default_browser::give_back(&browser)?;
        Ok(read_settings(&app, &app.state::<Shared>()))
    })
    .await?
}

/// Chooses the browser ordinary links go to.
#[tauri::command]
pub async fn choose_browser(app: AppHandle, id: String) -> Result<Settings, String> {
    blocking(move || {
        use tauri::Manager as _;
        if !default_browser::list_browsers().iter().any(|browser| browser.id == id) {
            return Err("That browser is not installed.".to_owned());
        }
        store::update(|stored| stored.browser = Some(id));
        Ok(read_settings(&app, &app.state::<Shared>()))
    })
    .await?
}

/// Farloop only sees a sign-in while it runs, so most people want it started with the
/// computer. It then starts in the background, without its window.
#[tauri::command]
pub fn set_open_at_login(app: AppHandle, on: bool) -> Result<bool, String> {
    let launcher = app.autolaunch();
    let changed = if on { launcher.enable() } else { launcher.disable() };
    changed.map_err(|error| format!("That could not be changed: {error}."))?;
    Ok(launcher.is_enabled().unwrap_or(on))
}

/// Puts the `farloop` command where a terminal finds it.
#[tauri::command]
pub async fn install_command() -> Result<String, String> {
    blocking(command_line::install).await?
}

/// Copies one of the few fixed lines the window offers to copy. The page cannot put
/// anything else on the clipboard.
#[tauri::command]
pub fn copy_hint(app: AppHandle, what: String) -> Result<(), String> {
    let text = match what.as_str() {
        "cloudflared" => cloudflared_line().ok_or("There is nothing to copy.")?,
        _ => return Err("There is nothing to copy.".to_owned()),
    };
    app.clipboard().write_text(text).map_err(|_| "Copying did not work.".to_owned())
}

/// The command that installs Cloudflare's tunnel program, where one command does it.
pub fn cloudflared_line() -> Option<&'static str> {
    if cfg!(windows) {
        Some("winget install --id Cloudflare.cloudflared")
    } else if cfg!(target_os = "macos") {
        Some("brew install cloudflared")
    } else {
        None
    }
}

#[tauri::command]
pub fn cloudflared_hint() -> Option<&'static str> {
    cloudflared_line()
}

/// Opens the daemon's log in whatever the system opens text files with.
#[tauri::command]
pub fn show_log() -> Result<(), String> {
    let log = Paths::for_user().map_err(|error| error.to_string())?.log;
    if !log.exists() {
        return Err("There is no log yet.".to_owned());
    }
    let mut command = if cfg!(windows) {
        let mut command = daemon::quiet("cmd");
        command.args(["/C", "start", ""]);
        command
    } else if cfg!(target_os = "macos") {
        daemon::quiet("open")
    } else {
        daemon::quiet("xdg-open")
    };
    command.arg(&log).spawn().map(|_| ()).map_err(|error| format!("The log could not be opened: {error}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_checked_against_the_daemons_own_types() {
        assert!(matches!(request(json!({ "op": "set", "policy": "phone" })), Ok(Request::Set { .. })));
        assert!(matches!(request(json!({ "op": "pair", "tunnel": true })), Ok(Request::Pair { tunnel: true })));
        assert!(matches!(request(json!({ "op": "unpair" })), Ok(Request::Unpair)));
        assert!(request(json!({ "op": "set", "policy": "sometimes" })).is_err());
        assert!(request(json!({ "op": "no-such-thing" })).is_err());
    }

    #[test]
    fn the_daemons_words_become_a_sentence() {
        assert_eq!(sentence("no phone is paired"), "No phone is paired.");
        assert_eq!(sentence("It was declined."), "It was declined.");
        assert_eq!(sentence(""), "");
    }

    #[test]
    fn a_key_is_shown_without_its_middle() {
        let key = format!("flkey1_{}", "Ab3".repeat(91));
        let shown = shortened(&key);
        assert_eq!(shown.chars().count(), 21);
        assert!(shown.starts_with("flkey1_Ab3Ab3A") && shown.ends_with("b3Ab3") && shown.contains('…'));
        // Too short to leave a middle out of: nothing of it is shown.
        assert_eq!(shortened("flkey1_short"), "…");
    }

    #[test]
    fn the_browser_for_ordinary_links_is_the_first_one_when_nothing_else_says() {
        let browsers = vec![Browser { id: "a.desktop".into(), name: "A".into() }, Browser { id: "b.desktop".into(), name: "B".into() }];
        // Nothing stored here (the test has no Farloop folder of its own with a choice in it).
        assert_eq!(chosen_browser(&[], true), None);
        assert!(chosen_browser(&browsers, true).is_some());
    }
}
