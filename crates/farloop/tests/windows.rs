//! Windows only: the real `farloop.exe` and `farloop-open.exe`, started the way Windows
//! and a person start them.
//!
//! These cannot run anywhere else, so they are compiled only for Windows. The build
//! server runs them on each push. Nothing here changes which browser is the default, and
//! nothing opens a browser: the link handler is told to write down what it would do.
#![cfg(windows)]

use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use farloop::browser::{DECISION_PATIENCE, SINGLE_ARGUMENT};
use farloop::daemon::Daemon;
use farloop::ipc::{Event, Request};
use farloop::local;
use farloop::machine::{Listener, Machine};
use farloop::paths::Paths;
use farloop::simphone::{PhoneEvent, SimPhone};
use farloop_core::{ListenerIdentity, Presence};
use farloop_relay::{NoPush, serve_with};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::time::timeout;

const FARLOOP: &str = env!("CARGO_BIN_EXE_farloop");
const FARLOOP_OPEN: &str = env!("CARGO_BIN_EXE_farloop-open");
const AWAY: Presence = Presence { has_desktop_session: true, screen_locked: true, display_asleep: false, idle_seconds: Some(900.0) };
const AT_DESK: Presence = Presence { has_desktop_session: true, screen_locked: false, display_asleep: false, idle_seconds: Some(2.0) };

/// A machine that says one program listens on every port, and that the person is where
/// the test puts them.
struct FakeMachine {
    listeners: Mutex<HashMap<u16, u32>>,
    presence: Presence,
}

impl Machine for FakeMachine {
    fn listener_on(&self, port: u16) -> Option<Listener> {
        let pid = *self.listeners.lock().unwrap().get(&port)?;
        Some(Listener { identity: ListenerIdentity { pid, started_at: 1 }, command: "fakecli auth login".into(), on_ipv4: true, on_ipv6: false })
    }

    fn presence(&self) -> Presence {
        self.presence
    }
}

fn scratch(name: &str) -> PathBuf {
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).unwrap();
    std::env::temp_dir().join(format!("fl-{name}-{}", bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>()))
}

/// One request to the daemon, and its first answer.
async fn ask(paths: &Paths, request: &Request) -> (Event, impl Sized) {
    let (reader, mut writer) = tokio::io::split(local::connect_async(paths).await.unwrap());
    let mut lines = BufReader::new(reader).lines();
    writer.write_all((serde_json::to_string(request).unwrap() + "\n").as_bytes()).await.unwrap();
    let line = timeout(Duration::from_secs(5), lines.next_line()).await.expect("an answer within five seconds").unwrap().unwrap();
    (serde_json::from_str(&line).unwrap(), (lines, writer))
}

/// A relay and a daemon in this process, with a phone paired, and a login the fake
/// machine says a program is waiting for.
struct Stage {
    paths: Paths,
    phone: SimPhone,
    login: String,
}

async fn stage(presence: Presence) -> Stage {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let relay = format!("ws://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(serve_with(listener, Arc::new(NoPush), Duration::from_secs(600)));
    let paths = Paths::in_directory(scratch("open")).unwrap();
    std::fs::write(&paths.config, format!(r#"{{"policy":"auto","relay":"{relay}"}}"#)).unwrap();
    let machine = Arc::new(FakeMachine { listeners: Mutex::new(HashMap::from([(8085, 100)])), presence });
    let daemon = Daemon::bind_with(paths.clone(), machine, Duration::from_millis(40)).await.unwrap();
    tokio::spawn(daemon.run());

    let (code, pairing) = ask(&paths, &Request::Pair { tunnel: false }).await;
    let Event::PairingCode { code, .. } = code else { panic!("no pairing code") };
    let phone = SimPhone::pair(&code, "Test phone").await.unwrap();
    drop(pairing);
    let login = "https://id.example/authorize?client_id=x&response_type=code&redirect_uri=http%3A%2F%2F127.0.0.1%3A8085%2Fcb&state=S1".to_owned();
    Stage { paths, phone, login }
}

/// Starts the link handler as Windows does: its path, the marker, and the link put in as
/// it is. Nothing opens: the handler writes what it would do to a file, read back here.
async fn click(home: &Path, link: &str) -> (i32, String, Duration) {
    let trace = scratch("trace");
    let mut command = Command::new(FARLOOP_OPEN);
    command.raw_arg(format!("{SINGLE_ARGUMENT} {link}")).env("FARLOOP_HOME", home).env("FARLOOP_OPEN_TRACE", &trace);
    let started = Instant::now();
    let status = tokio::task::spawn_blocking(move || command.status().unwrap()).await.unwrap();
    let took = started.elapsed();
    let noted = std::fs::read_to_string(&trace).unwrap_or_default();
    let _ = std::fs::remove_file(&trace);
    (status.code().unwrap(), noted, took)
}

/// The handler it names, in a line such as `browser example.com in MSEdgeHTM (ordinary link)`.
fn browser_in(noted: &str) -> Option<&str> {
    noted.split_once(" in ")?.1.split(' ').next()
}

#[tokio::test]
async fn a_login_clicked_while_away_goes_to_the_phone_and_opens_nothing() {
    let mut stage = stage(AWAY).await;
    let (code, noted, _) = click(&stage.paths.directory, &stage.login).await;
    assert_eq!(code, 0);
    assert!(noted.starts_with("phone id.example ("), "{noted}");
    assert!(!noted.contains("browser"), "{noted}");
    let heard = timeout(Duration::from_secs(5), stage.phone.next()).await.expect("the phone hears of it").unwrap();
    let PhoneEvent::Request { attempt, sign_in_host, .. } = heard else { panic!("{heard:?}") };
    assert_eq!(sign_in_host, "id.example");
    assert_eq!(stage.phone.sign_in(&attempt).unwrap().authorize_url, stage.login, "the link arrived whole");
    // What the handler wrote down names the site and never the link.
    assert!(!noted.contains("state=") && !noted.contains("redirect_uri") && !noted.contains("authorize"), "{noted}");
    let _ = std::fs::remove_dir_all(&stage.paths.directory);
}

#[tokio::test]
async fn a_login_clicked_at_the_computer_opens_in_the_browser() {
    let mut stage = stage(AT_DESK).await;
    let (code, noted, _) = click(&stage.paths.directory, &stage.login).await;
    // With no browser at all on the computer there is nowhere to open it, and it says so.
    assert!(noted.starts_with("browser id.example in ") || noted.starts_with("nowhere id.example"), "{noted}");
    assert!(noted.contains("you are at the computer") || noted.starts_with("nowhere"), "{noted}");
    assert_eq!(code, if noted.starts_with("browser") { 0 } else { 3 });
    assert!(timeout(Duration::from_millis(300), stage.phone.next()).await.is_err(), "the phone heard of it");
    let _ = std::fs::remove_dir_all(&stage.paths.directory);
}

#[tokio::test]
async fn an_ordinary_link_goes_to_the_browser_without_asking_the_daemon() {
    let mut stage = stage(AWAY).await;
    let before = std::fs::read_to_string(&stage.paths.log).unwrap();
    let odd = "https://example.com/a path?q=\"quoted\"&x=%22#frag";
    for link in ["https://example.com/news?page=2", "http://example.com/", odd] {
        let (_, noted, _) = click(&stage.paths.directory, link).await;
        assert!(noted.starts_with("browser example.com in ") || noted.starts_with("nowhere example.com"), "{link}: {noted}");
        if let Some(browser) = browser_in(&noted) {
            assert!(!browser.eq_ignore_ascii_case("FarloopURL") && !browser.is_empty(), "{noted}");
            assert!(noted.contains("(ordinary link)"), "{noted}");
        }
    }
    // The daemon was never told of these, and the phone neither.
    assert_eq!(std::fs::read_to_string(&stage.paths.log).unwrap(), before);
    assert!(timeout(Duration::from_millis(300), stage.phone.next()).await.is_err());
    let _ = std::fs::remove_dir_all(&stage.paths.directory);
}

#[tokio::test]
async fn what_is_not_a_web_link_is_dropped() {
    let stage = stage(AWAY).await;
    for link in [
        "file:///C:/Windows/System32/calc.exe",
        r"C:\Windows\System32\calc.exe",
        "calc.exe",
        "ms-settings:defaultapps",
        "javascript:alert(1)",
        "--no-sandbox https://example.com/",
        "\"https://example.com/\" --switch",
        "ftp://example.com/",
    ] {
        let (code, noted, _) = click(&stage.paths.directory, link).await;
        assert_eq!(code, 2, "{link}");
        assert_eq!(noted.trim_end(), "refused (not an http or https link)", "{link}");
    }
    // Started with nothing at all, as a shortcut to it would.
    let nothing = Command::new(FARLOOP_OPEN).env("FARLOOP_OPEN_TRACE", scratch("unused")).status().unwrap();
    assert_eq!(nothing.code(), Some(2));
    let _ = std::fs::remove_dir_all(&stage.paths.directory);
}

#[tokio::test]
async fn with_no_daemon_a_link_still_opens_and_quickly() {
    // A directory that never had a daemon, and one that does not even exist.
    let never = Paths::in_directory(scratch("nodaemon")).unwrap();
    let login = "https://id.example/authorize?response_type=code&redirect_uri=http%3A%2F%2F127.0.0.1%3A8085%2Fcb&state=S1";
    for home in [never.directory.clone(), scratch("missing")] {
        for link in [login, "https://example.com/"] {
            let (code, noted, took) = click(&home, link).await;
            assert!(noted.starts_with("browser ") || noted.starts_with("nowhere "), "{noted}");
            assert_eq!(code, if noted.starts_with("browser") { 0 } else { 3 });
            // Starting a program is slow on a busy build server; waiting for a daemon
            // that is not there would be slower still, and is what this rules out.
            assert!(took < Duration::from_secs(10), "{took:?}");
        }
        let (_, noted, _) = click(&home, login).await;
        assert!(noted.contains("(the daemon did not answer)"), "{noted}");
    }
    assert!(!local::is_bound(&never), "with the trace on, no daemon is started");
    let _ = std::fs::remove_dir_all(&never.directory);
}

#[tokio::test]
async fn a_daemon_that_does_not_answer_holds_a_link_for_a_moment_only() {
    // Something holds the pipe and never answers.
    let paths = Paths::in_directory(scratch("silent")).unwrap();
    let mut silent = local::Listener::bind(&paths).await.unwrap();
    let held = tokio::spawn(async move {
        let mut kept = Vec::new();
        loop {
            if let Ok(stream) = silent.accept().await {
                kept.push(stream);
            }
        }
    });
    let login = "https://id.example/authorize?response_type=code&redirect_uri=http%3A%2F%2F127.0.0.1%3A8085%2Fcb&state=S1";
    let (_, ordinary, quick) = click(&paths.directory, "https://example.com/").await;
    let (_, noted, took) = click(&paths.directory, login).await;
    assert!(noted.contains("(the daemon did not answer)") && !noted.starts_with("phone"), "{noted}");
    assert!(ordinary.contains("(ordinary link)"), "{ordinary}");
    // The wait is the patience and not much more, on top of what starting the program costs.
    assert!(took < quick + DECISION_PATIENCE + Duration::from_secs(3), "{took:?} against {quick:?}");
    held.abort();
    let _ = std::fs::remove_dir_all(&paths.directory);
}

fn farloop(home: &Path, arguments: &[&str]) -> Output {
    Command::new(FARLOOP).args(arguments).env("FARLOOP_HOME", home).stdin(Stdio::null()).output().unwrap()
}

/// Stops the daemon a test started and removes its directory, however the test ends.
struct StopsTheDaemon(PathBuf);

impl Drop for StopsTheDaemon {
    fn drop(&mut self) {
        farloop(&self.0, &["stop"]);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_command_starts_the_daemon_by_itself_and_stops_it() {
    let home = scratch("cli");
    let paths = Paths::in_directory(home.clone()).unwrap();
    let _stopped_at_the_end = StopsTheDaemon(home.clone());
    let not_running = farloop(&home, &["status"]);
    assert_eq!(not_running.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&not_running.stderr).contains("the daemon is not running"));

    // Any command that needs the daemon starts it, detached and without a window.
    let set = farloop(&home, &["set", "policy", "local"]);
    assert!(set.status.success(), "{}", String::from_utf8_lossy(&set.stderr));
    assert!(local::is_bound(&paths));
    let status = farloop(&home, &["status"]);
    let said = String::from_utf8_lossy(&status.stdout).into_owned();
    assert!(status.status.success() && said.contains("is running.") && said.contains("always this computer"), "{said}");
    // It is its own program by now: the command that started it has long ended.
    let json = farloop(&home, &["status", "--json"]);
    assert!(matches!(serde_json::from_slice::<Event>(&json.stdout), Ok(Event::Status { .. })));

    let stop = farloop(&home, &["stop"]);
    assert!(stop.status.success());
    let stopped = (0..200).any(|_| {
        std::thread::sleep(Duration::from_millis(25));
        !local::is_bound(&paths)
    });
    assert!(stopped, "the daemon is still there");
    assert!(String::from_utf8_lossy(&farloop(&home, &["stop"]).stderr).contains("was not running"));
}

#[test]
fn a_daemon_started_for_an_app_ends_when_the_app_does() {
    let home = scratch("parent");
    let paths = Paths::in_directory(home.clone()).unwrap();
    // The shell stands for the app: it starts the daemon and waits for it.
    let mut app = Command::new("cmd")
        .args(["/d", "/c"])
        .raw_arg(format!("\"\"{FARLOOP}\" daemon --exit-with-parent\""))
        .env("FARLOOP_HOME", &home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let up = (0..400).any(|_| {
        std::thread::sleep(Duration::from_millis(25));
        local::is_bound(&paths)
    });
    assert!(up, "the daemon did not start");

    // The app is killed outright, with no chance to tell the daemon.
    app.kill().unwrap();
    let _ = app.wait();
    let gone = (0..400).any(|_| {
        std::thread::sleep(Duration::from_millis(25));
        !local::is_bound(&paths)
    });
    if !gone {
        farloop(&home, &["stop"]);
    }
    assert!(gone, "the daemon outlived the program that started it");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn farloop_run_passes_a_command_through_with_its_exit_code() {
    let home = scratch("run");
    let ran = farloop(&home, &["run", "--local", "--", "cmd", "/d", "/c", "echo out& 1>&2 echo err& exit 7"]);
    assert_eq!(ran.status.code(), Some(7));
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "out\r\n");
    assert!(String::from_utf8_lossy(&ran.stderr).contains("err\r\n"));
    // The command was given Farloop as its BROWSER, under a name of its own.
    let browser = farloop(&home, &["run", "--", "cmd", "/d", "/c", "echo %BROWSER%"]);
    let named = String::from_utf8_lossy(&browser.stdout).trim().to_owned();
    assert!(named.ends_with(r"\bin\farloop-browser.exe") && Path::new(&named).is_file(), "{named}");
    // A program that does not exist is said so, and is not success.
    let missing = farloop(&home, &["run", "--", "farloop-no-such-program"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("could not run farloop-no-such-program"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_browser_commands_answer_without_changing_anything() {
    let home = scratch("browser");
    let list = farloop(&home, &["browser", "list", "--json"]);
    assert!(list.status.success());
    let browsers: Vec<serde_json::Value> = serde_json::from_slice(&list.stdout).unwrap();
    for browser in &browsers {
        let id = browser["id"].as_str().unwrap();
        assert!(!id.is_empty() && !id.eq_ignore_ascii_case("FarloopURL") && !browser["name"].as_str().unwrap().is_empty(), "{browser}");
    }

    let status = farloop(&home, &["browser", "status", "--json"]);
    assert!(status.status.success());
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    for answer in ["registered", "default_http", "default_https"] {
        assert!(status[answer].is_boolean(), "{status}");
    }
    assert!(status["handler"].as_str().unwrap().ends_with(r"\farloop-open.exe"), "{status}");
    if let Some(target) = status["ordinary_links"]["id"].as_str() {
        assert!(!target.eq_ignore_ascii_case("FarloopURL"), "{status}");
    }
    assert!(farloop(&home, &["browser", "status"]).status.success());

    // Nothing but a web link is opened, and never in Farloop itself.
    for (arguments, why) in [
        (vec!["browser", "open", "file:///C:/Windows/win.ini"], "only http and https links are opened"),
        (vec!["browser", "open", "calc.exe"], "only http and https links are opened"),
        (vec!["browser", "open", "https://example.com/", "--in", "FarloopURL"], "back to Farloop"),
        (vec!["browser", "open", "https://example.com/", "--in", "https"], "back to Farloop"),
        (vec!["browser", "open", "https://example.com/", "--in", "NoSuchBrowserHTML"], "no browser is registered as NoSuchBrowserHTML"),
    ] {
        let refused = farloop(&home, &arguments);
        assert_eq!(refused.status.code(), Some(1), "{arguments:?}");
        assert!(String::from_utf8_lossy(&refused.stderr).contains(why), "{arguments:?}: {}", String::from_utf8_lossy(&refused.stderr));
    }
    assert_eq!(farloop(&home, &["browser"]).status.code(), Some(1));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn the_pairing_code_is_printed_where_the_output_is_not_a_console() {
    use std::io::Read;

    // The code as text when asked, and as a drawing otherwise: both must come out of a
    // pipe unharmed. A code is shown only once the relay has answered, so a relay runs
    // here for as long as the test does.
    let relay_runs = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let relay = relay_runs.block_on(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = format!("ws://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(serve_with(listener, Arc::new(NoPush), Duration::from_secs(600)));
        relay
    });
    let home = scratch("pair");
    let paths = Paths::in_directory(home.clone()).unwrap();
    std::fs::write(&paths.config, format!(r#"{{"relay":"{relay}"}}"#)).unwrap();
    let _stopped_at_the_end = StopsTheDaemon(home.clone());
    for arguments in [vec!["pair", "--text"], vec!["pair"]] {
        let mut pairing = Command::new(FARLOOP)
            .args(&arguments)
            .env("FARLOOP_HOME", &home)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // The command stays until a phone pairs, so what it printed is read as it comes.
        let mut output = pairing.stdout.take().unwrap();
        let printed = Arc::new(Mutex::new(Vec::new()));
        let reading = std::thread::spawn({
            let printed = printed.clone();
            move || {
                let mut chunk = [0u8; 4096];
                while let Ok(count @ 1..) = output.read(&mut chunk) {
                    printed.lock().unwrap().extend_from_slice(&chunk[..count]);
                }
            }
        });
        let so_far = || String::from_utf8(printed.lock().unwrap().clone()).expect("what is printed is text");
        let shown = (0..800).any(|_| {
            std::thread::sleep(Duration::from_millis(25));
            so_far().contains("Scan this with the Farloop app")
        });
        pairing.kill().unwrap();
        let _ = pairing.wait();
        reading.join().unwrap();
        let printed = so_far();
        assert!(shown, "no code was shown: {printed}");
        if arguments.contains(&"--text") {
            assert!(printed.starts_with("farloop:pair?"), "{printed}");
        } else {
            assert!(printed.contains('\u{2588}') && printed.contains("\x1b[30;47m"), "the drawing: {printed}");
        }
    }
}
