//! The `farloop` command.

use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex};

use farloop::client::Connection;
use farloop::daemon::Daemon;
use farloop::ipc::{Event, PolicyName, Request, ResultName, RouteName};
use farloop::machine::ThisMachine;
use farloop::paths::Paths;
use farloop::platform;
use farloop::simphone::{PhoneEvent, SimPhone};
use farloop::tunnel::host_of;
use farloop_core::DeviceCode;
use std::io::BufRead;
use tokio::io::AsyncBufReadExt;

const HELP: &str = "\
Finish CLI browser logins from your phone.

  farloop open <url> [--wait] [--phone|--local] [--json]
      Hand over a URL a program wants opened. A login that a local CLI is waiting
      for may go to the phone; anything else opens in the browser as usual.
      --wait   stay until the login ends; exit 0 only if the CLI took the callback
      --phone  send this one to the phone even if you are at the computer
      --local  keep this one on the computer

  farloop run [--phone|--local] [--codes] -- <command…>
      Run a command with BROWSER pointing at Farloop, so its login goes through
      Farloop even where Farloop is not the default browser. When the output is
      not a terminal (or with --codes), a device code the command prints, as
      `gh auth login` does, is sent to the phone too.

  farloop pair [--tunnel] [--text]
      Show a code for the phone to scan (or as text). With --tunnel, this
      computer opens a tunnel to itself and the phone connects through that:
      nothing has to be hosted anywhere. It needs cloudflared installed.
  farloop unpair                 forget the paired phone

  farloop remote add <name> [--key-only]
      Make a setup key for machines that have no screen to scan a code from:
      servers, cloud machines, the boxes agents run in. Your phone asks you to
      agree; then this prints the key and the two lines to run on a machine. One
      key sets up as many machines as you like: they all reach your phone under
      this name. The key is shown once. It does not work while this computer
      reaches the phone through its own tunnel.
  farloop remote list            the setup keys made on this computer, by name
  farloop remote forget <name>   take one off that list (forget it on the phone too)
  farloop join [<setup key>] [--replace]
      On a remote machine: pair it with the key. With no key given it is read
      from FARLOOP_SETUP_KEY, or asked for. A daemon that starts with
      FARLOOP_SETUP_KEY set and no phone paired joins by itself, so a machine
      image or a template is configured once for every machine made from it.
  farloop status [--json]        what is waiting, and what happened recently
  farloop set policy <auto|phone|local>
  farloop set browser <app-id|default>
  farloop set relay <default|wss://…|tunnel>
      What pairing goes through: Farloop's relay (the default), a relay of your
      own, or this computer itself behind a tunnel.
  farloop set tunnel command <default|none|program and arguments…>
  farloop set tunnel address <auto|https://…>
  farloop set tunnel port <auto|number>
      How the tunnel is opened. The default is a Cloudflare quick tunnel. Its
      address is new each time it starts, and the phone then has to scan a new
      code. For an address that stays, give the command of a tunnel of your own
      ({port} stands for the local port) and its address.
  farloop browser register | unregister | status [--json] | list [--json] | settings
  farloop browser open <url> [--in <browser-id>]
      Windows only. Offers Farloop to Windows as a browser, so that it sees every
      program's login. `register` adds it for your account, and `settings` opens
      Windows Settings where you choose it. Links you click still open in your browser.
  farloop daemon [--exit-with-parent]
                                 run the daemon in the foreground
  farloop stop                   stop the daemon
  farloop dev phone [<pairing code>] [--no-clipboard]
      Play the phone in this terminal. With no code, it pairs with this computer.

Exit codes of `open --wait`: 0 the CLI took the callback, 2 handled on this
computer, 3 the login did not complete.
";

/// The name under which `farloop run` installs this program as the `BROWSER`.
const BROWSER_NAME: &str = "farloop-browser";

fn main() -> ExitCode {
    let mut arguments: Vec<String> = std::env::args().collect();
    let invoked_as = arguments.first().map(|path| platform::program_name(path)).unwrap_or_default();
    arguments.remove(0);
    if invoked_as == BROWSER_NAME {
        // A program asked its BROWSER to open a URL.
        let route = std::env::var("FARLOOP_ROUTE").ok().and_then(|name| policy(&name));
        return match arguments.into_iter().find(|argument| !argument.starts_with('-')) {
            Some(url) => open(url, route, false, false),
            None => fail("no URL was given"),
        };
    }

    let command = arguments.first().map(String::as_str).unwrap_or("--help");
    let rest = arguments.get(1..).unwrap_or(&[]);
    let has = |flag: &str| rest.iter().any(|argument| argument == flag);
    let forced = if has("--phone") {
        Some(PolicyName::Phone)
    } else if has("--local") {
        Some(PolicyName::Local)
    } else {
        None
    };
    match command {
        "open" => match rest.iter().find(|argument| !argument.starts_with("--")) {
            Some(url) => open(url.clone(), forced, has("--wait"), has("--json")),
            None => fail("usage: farloop open <url> [--wait] [--phone|--local] [--json]"),
        },
        "run" => match rest.iter().position(|argument| argument == "--") {
            Some(separator) if separator + 1 < rest.len() => {
                // With nobody at a terminal, the command's output is also read for a device code.
                let watch_output = rest[..separator].iter().any(|flag| flag == "--codes") || !io::stdout().is_terminal();
                run(&rest[separator + 1..], forced, watch_output)
            }
            _ => fail("usage: farloop run [--phone|--local] [--codes] -- <command…>"),
        },
        "pair" => pair(has("--text"), has("--tunnel")),
        "unpair" => set(Request::Unpair),
        "remote" => match (rest.first().map(String::as_str), rest.get(1..).unwrap_or(&[])) {
            (Some("add"), words) => {
                let name = words.iter().filter(|word| !word.starts_with("--")).cloned().collect::<Vec<_>>().join(" ");
                if name.is_empty() { fail("usage: farloop remote add <name> [--key-only]") } else { remote_add(&name, has("--key-only")) }
            }
            (Some("list") | None, _) => remote_list(),
            (Some("forget"), [name]) => remote_forget(name),
            _ => fail("usage: farloop remote add <name> [--key-only] | remote list | remote forget <name>"),
        },
        "join" => join(rest.iter().find(|argument| !argument.starts_with("--")).cloned(), has("--replace")),
        "status" => status(has("--json")),
        "set" => match (rest.first().map(String::as_str), rest.get(1).map(String::as_str), rest.get(2..).unwrap_or(&[])) {
            (Some("policy"), Some(name), _) => match policy(name) {
                Some(policy) => set(Change { policy: Some(policy), ..Change::default() }.request()),
                None => fail("the policy is one of: auto, phone, local"),
            },
            (Some("browser"), Some(app), _) => {
                set(Change { browser: Some(if app == "default" { String::new() } else { app.to_owned() }), ..Change::default() }.request())
            }
            (Some("relay"), Some(relay), _) => {
                set(Change { relay: Some(if relay == "none" || relay == "default" { String::new() } else { relay.to_owned() }), ..Change::default() }
                    .request())
            }
            (Some("tunnel"), Some("command"), words) if !words.is_empty() => {
                set(Change { tunnel_command: Some(words.join(" ")), ..Change::default() }.request())
            }
            (Some("tunnel"), Some("address"), [address]) => set(Change { tunnel_address: Some(address.clone()), ..Change::default() }.request()),
            (Some("tunnel"), Some("port"), [port]) => set(Change { tunnel_port: Some(port.clone()), ..Change::default() }.request()),
            _ => fail(
                "usage: farloop set policy <auto|phone|local> | set browser <app-id|default> | set relay <wss://…|tunnel|none>\n       farloop set tunnel command <default|none|program…> | set tunnel address <auto|https://…> | set tunnel port <auto|number>",
            ),
        },
        // Not for people: the daemon runs this around the tunnel program, see `tunnel::guard`.
        "tunnel-guard" => match rest.iter().position(|argument| argument == "--") {
            Some(separator) => ExitCode::from(farloop::tunnel::guard(&rest[separator + 1..])),
            None => fail("usage: farloop tunnel-guard -- <program…>"),
        },
        "browser" => ExitCode::from(farloop::browser::command(rest)),
        "daemon" => daemon(has("--exit-with-parent")),
        "stop" => stop(),
        "dev" if rest.first().map(String::as_str) == Some("phone") => {
            dev_phone(rest.iter().skip(1).find(|argument| !argument.starts_with("--")).cloned(), !has("--no-clipboard"))
        }
        "--version" | "-V" | "version" => {
            println!("farloop {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "--help" | "-h" | "help" => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        other => fail(&format!("unknown command: {other}\n\n{HELP}")),
    }
}

/// One change to the settings, as a request to the daemon.
#[derive(Default)]
struct Change {
    policy: Option<PolicyName>,
    browser: Option<String>,
    relay: Option<String>,
    tunnel_command: Option<String>,
    tunnel_address: Option<String>,
    tunnel_port: Option<String>,
}

impl Change {
    fn request(self) -> Request {
        let Change { policy, browser, relay, tunnel_command, tunnel_address, tunnel_port } = self;
        Request::Set { policy, browser, relay, tunnel_command, tunnel_address, tunnel_port }
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("farloop: {message}");
    ExitCode::from(1)
}

fn policy(name: &str) -> Option<PolicyName> {
    match name {
        "auto" => Some(PolicyName::Auto),
        "phone" => Some(PolicyName::Phone),
        "local" => Some(PolicyName::Local),
        _ => None,
    }
}

fn paths() -> Result<Paths, ExitCode> {
    Paths::for_user().map_err(|error| fail(&format!("cannot use the Farloop directory: {error}")))
}

fn daemon_connection() -> Result<Connection, ExitCode> {
    paths().and_then(|paths| Connection::connect_or_start(&paths).map_err(|error| fail(&format!("the daemon is not reachable: {error}"))))
}

/// Opens a URL in the person's own browser. While Farloop is the default browser, the
/// system's default would lead straight back here, so the configured app is named.
fn open_locally(url: &str, browser: Option<&str>) {
    if !platform::open_locally(url, browser) {
        // On a machine with no browser, printing the URL is what CLIs do themselves.
        eprintln!("farloop: could not open a browser. Open this URL yourself:\n{url}");
    }
}

fn open(url: String, forced: Option<PolicyName>, wait: bool, json: bool) -> ExitCode {
    let Ok(mut connection) = daemon_connection() else {
        // Never leave a program's login hanging because Farloop itself is broken.
        open_locally(&url, None);
        return ExitCode::from(2);
    };
    let decision = connection.ask(&Request::Open { url: url.clone(), route: forced, wait });
    let Ok(Event::Decision { route, sign_in_host, reason, browser, attempt }) = decision else {
        eprintln!("farloop: the daemon did not answer; opening the URL here");
        open_locally(&url, None);
        return ExitCode::from(2);
    };
    if json {
        let decision = Event::Decision { route, sign_in_host: sign_in_host.clone(), reason: reason.clone(), browser: browser.clone(), attempt };
        println!("{}", serde_json::to_string(&decision).unwrap_or_default());
    }
    if route.opens_locally() {
        open_locally(&url, browser.as_deref());
    }
    match (route, sign_in_host) {
        (RouteName::Local, _) => {
            if wait || std::env::var_os("FARLOOP_VERBOSE").is_some() {
                eprintln!("farloop: opened on this computer ({reason})");
            }
            return ExitCode::from(if wait { 2 } else { 0 });
        }
        (RouteName::Phone, Some(host)) => eprintln!("farloop: sign-in at {host} sent to the phone ({reason})"),
        (_, Some(host)) => eprintln!("farloop: sign-in at {host} opened here and sent to the phone ({reason})"),
        _ => {}
    }
    if !wait {
        return ExitCode::SUCCESS;
    }
    match connection.next_event() {
        Ok(Some(event @ Event::Outcome { .. })) => {
            if json {
                println!("{}", serde_json::to_string(&event).unwrap_or_default());
            }
            let Event::Outcome { result, detail, .. } = event else { unreachable!() };
            eprintln!("farloop: {}", describe(result, &detail));
            ExitCode::from(if result == ResultName::Accepted { 0 } else { 3 })
        }
        _ => {
            eprintln!("farloop: the daemon went away before the login ended");
            ExitCode::from(3)
        }
    }
}

fn describe(result: ResultName, detail: &str) -> String {
    match result {
        ResultName::Accepted => format!("delivered: {detail}"),
        ResultName::Rejected => format!("the CLI refused the sign-in ({detail})"),
        ResultName::Failed => format!("it did not go through ({detail})"),
        ResultName::Denied | ResultName::Expired | ResultName::ListenerGone => detail.to_owned(),
    }
}

/// Runs a command with `BROWSER` set to this program under another name.
fn run(command: &[String], forced: Option<PolicyName>, watch_output: bool) -> ExitCode {
    let browser = match install_browser_name() {
        Ok(path) => path,
        Err(error) => return fail(&format!("could not prepare the BROWSER program: {error}")),
    };
    let mut child = Command::new(&command[0]);
    child.args(&command[1..]).env("BROWSER", browser);
    match forced {
        Some(PolicyName::Phone) => child.env("FARLOOP_ROUTE", "phone"),
        Some(PolicyName::Local) => child.env("FARLOOP_ROUTE", "local"),
        _ => &mut child,
    };
    if watch_output {
        return supervise(child, command, forced);
    }
    // Replace this process, so signals and the terminal belong to the command.
    let error = platform::become_command(child);
    fail(&format!("could not run {}: {error}", command[0]))
}

/// Runs the command, passing its output through unchanged while looking in it for a
/// device-code prompt. A code found there goes to the phone; nothing else is ever taken
/// as one. Exits with the command's own status.
fn supervise(mut command: Command, line: &[String], forced: Option<PolicyName>) -> ExitCode {
    let mut child = match command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(child) => child,
        Err(error) => return fail(&format!("could not run {}: {error}", line[0])),
    };
    let (found, codes) = std::sync::mpsc::channel::<DeviceCode>();
    let (finished, copied) = std::sync::mpsc::channel::<()>();
    // What the command printed lately, on either stream: a prompt may span both.
    let printed = Arc::new(Mutex::new(String::new()));
    let copy = |mut from: Box<dyn Read + Send>, mut to: Box<dyn Write + Send>| {
        let (printed, found, finished) = (printed.clone(), found.clone(), finished.clone());
        std::thread::spawn(move || {
            let mut chunk = [0u8; 4096];
            while let Ok(count @ 1..) = from.read(&mut chunk) {
                let _ = to.write_all(&chunk[..count]).and_then(|()| to.flush());
                let mut printed = printed.lock().unwrap();
                printed.push_str(&String::from_utf8_lossy(&chunk[..count]));
                if printed.len() > 8192 {
                    let keep_from = (printed.len() - 4096..printed.len()).find(|index| printed.is_char_boundary(*index)).unwrap_or(0);
                    printed.drain(..keep_from);
                }
                if let Some(code) = DeviceCode::find(&printed) {
                    let _ = found.send(code);
                }
            }
            let _ = finished.send(());
        })
    };
    let copies = [
        child.stdout.take().map(|out| copy(Box::new(out), Box::new(io::stdout()))),
        child.stderr.take().map(|err| copy(Box::new(err), Box::new(io::stderr()))),
    ];

    let mut sent: Option<String> = None;
    let stopper = platform::Stopper::of(&child);
    let mut following: Option<farloop::client::Stream> = None;
    let status = loop {
        if let Ok(code) = codes.try_recv()
            && sent.as_deref() != Some(code.user_code.as_str())
        {
            sent = Some(code.user_code.clone());
            following = offer_code(&code, line, forced, stopper.clone());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(error) => return fail(&format!("lost track of {}: {error}", line[0])),
        }
    };
    // The rest of the output is passed on. A process the command left behind may keep the
    // pipes open for long, so this does not wait for it.
    for _ in copies.iter().flatten() {
        let _ = copied.recv_timeout(std::time::Duration::from_millis(300));
    }
    if let Some(mut daemon) = following {
        let ended = serde_json::to_string(&Request::Ended { success: status.success() }).unwrap_or_default() + "\n";
        let _ = daemon.write_all(ended.as_bytes());
    }
    // A code that does not fit, as Windows has them, still says that the command failed.
    ExitCode::from(u8::try_from(status.code().unwrap_or(1)).unwrap_or(1))
}

/// Hands a device code to the daemon. When it goes to the phone, the connection is kept:
/// the daemon learns from it how the command ends, and the command is stopped if the
/// phone says no.
fn offer_code(code: &DeviceCode, line: &[String], forced: Option<PolicyName>, child: platform::Stopper) -> Option<farloop::client::Stream> {
    let mut connection = daemon_connection().ok()?;
    let request = Request::Code { url: code.verification_url.clone(), code: code.user_code.clone(), command: line.join(" "), route: forced };
    let Ok(Event::Decision { route, .. }) = connection.ask(&request) else { return None };
    if route == RouteName::Local {
        return None;
    }
    eprintln!("farloop: the code for {} was sent to the phone", code.host);
    let (mut events, writer) = connection.split();
    std::thread::spawn(move || {
        let mut line = String::new();
        if events.read_line(&mut line).unwrap_or(0) > 0
            && let Ok(Event::Outcome { result, detail, .. }) = serde_json::from_str::<Event>(&line)
        {
            eprintln!("farloop: {}", describe(result, &detail));
            if matches!(result, ResultName::Denied) {
                child.stop();
            }
        }
    });
    Some(writer)
}

fn install_browser_name() -> io::Result<PathBuf> {
    let paths = Paths::for_user()?;
    let directory = paths.directory.join("bin");
    std::fs::create_dir_all(&directory)?;
    let link = directory.join(platform::executable_name(BROWSER_NAME));
    let target = std::env::current_exe()?;
    platform::install_alias(&target, &link)?;
    Ok(link)
}

/// Draws a QR code with half-height blocks, black on white whatever the terminal's colours.
fn qr(text: &str) -> Option<String> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let width = code.width() as i32;
    let dark = |x: i32, y: i32| (0..width).contains(&x) && (0..width).contains(&y) && code[(x as usize, y as usize)] == qrcode::Color::Dark;
    let mut drawing = String::new();
    for y in (-2..width + 2).step_by(2) {
        drawing.push_str("\x1b[30;47m");
        for x in -2..width + 2 {
            drawing.push(match (dark(x, y), dark(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        drawing.push_str("\x1b[0m\n");
    }
    Some(drawing)
}

/// Asks the daemon for a pairing code. While a tunnel comes up it first says so; that is
/// passed on, and the answer that follows is returned.
fn ask_for_code(connection: &mut Connection, tunnel: bool) -> io::Result<Event> {
    let answer = connection.ask(&Request::Pair { tunnel })?;
    let Event::Preparing { message } = &answer else { return Ok(answer) };
    eprintln!("{message}");
    connection.next_event()?.ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))
}

/// `--text` prints the code as text, for a simulator that has no camera to scan with.
/// `--tunnel` makes this computer its own relay behind a tunnel, and pairs through that.
fn pair(as_text: bool, tunnel: bool) -> ExitCode {
    let Ok(mut connection) = daemon_connection() else { return ExitCode::from(1) };
    match ask_for_code(&mut connection, tunnel) {
        Ok(Event::PairingCode { code, expires_in_seconds, relay, hosted }) => {
            if hosted {
                eprintln!("The tunnel is up: the phone will reach this computer at {}.\n", host_of(&relay));
            }
            match qr(&code).filter(|_| !as_text) {
                Some(drawing) => platform::print_drawing(&drawing),
                None => println!("{code}"),
            }
            println!("Scan this with the Farloop app on your phone. It works for {} minutes.", expires_in_seconds / 60);
        }
        Ok(Event::Error { message }) => return fail(&message),
        _ => return fail("the daemon did not answer"),
    }
    match connection.next_event() {
        Ok(Some(Event::Paired { phone })) => {
            println!("Paired with {phone}.");
            ExitCode::SUCCESS
        }
        Ok(Some(Event::Error { message })) => fail(&message),
        _ => fail("the daemon went away"),
    }
}

fn status(json: bool) -> ExitCode {
    let answer = paths().and_then(|paths| Connection::connect(&paths).map_err(|_| fail("the daemon is not running")));
    let Ok(mut connection) = answer else { return ExitCode::from(1) };
    let Ok(event) = connection.ask(&Request::Status) else { return fail("the daemon did not answer") };
    if json {
        println!("{}", serde_json::to_string_pretty(&event).unwrap_or_default());
        return ExitCode::SUCCESS;
    }
    let Event::Status { version, policy, browser, relay, relay_is_default, tunnel, phone, phone_problem, waiting, recent, remotes } = event else {
        return fail("the daemon did not answer");
    };
    let policy = match policy {
        PolicyName::Auto => "automatic: the phone when you are away",
        PolicyName::Phone => "always the phone",
        PolicyName::Local => "always this computer",
    };
    println!("Farloop {version} is running.");
    println!("Logins go to: {policy}");
    match phone {
        Some(phone) => println!("Paired phone: {phone}"),
        None => println!("No phone is paired. Run: farloop pair"),
    }
    if let Some(problem) = phone_problem {
        println!("  It cannot reach this computer: {problem}");
    }
    match (tunnel, relay) {
        (Some(tunnel), _) => match (tunnel.state.as_str(), tunnel.address, tunnel.detail) {
            ("up", Some(address), _) => println!("The phone connects through: a tunnel to this computer, at {}", host_of(&address)),
            ("failed", _, Some(reason)) => println!("The phone connects through: a tunnel to this computer, which is down: {reason}"),
            ("waiting", ..) => println!("The phone connects through: a tunnel to this computer, opened when a phone is paired"),
            _ => println!("The phone connects through: a tunnel to this computer, which is starting"),
        },
        (None, Some(relay)) if relay_is_default => println!("The phone connects through: Farloop's relay ({})", host_of(&relay)),
        (None, Some(relay)) => println!("The phone connects through: the relay at {relay}"),
        (None, None) => println!("The phone connects through: Farloop's relay"),
    }
    if let Some(browser) = browser {
        println!("Ordinary links open in: {browser}");
    }
    if !remotes.is_empty() {
        println!("Setup keys made here, for remote machines: {}", remotes.iter().map(|remote| remote.name.as_str()).collect::<Vec<_>>().join(", "));
    }
    for login in &waiting {
        println!("Waiting {}s: sign-in at {} for {}", login.seconds, login.sign_in_host, login.cli);
    }
    for login in &recent {
        println!("{}  {} for {}: {}", login.at, login.sign_in_host, login.cli, describe(login.result, &login.detail));
    }
    ExitCode::SUCCESS
}

/// Where the command that installs Farloop on a remote machine comes from.
const INSTALL_LINE: &str = "curl -fsSL https://farloop.dev/install.sh | sh";

/// Asks the phone to take on a machine with no screen, then prints its setup key. With
/// `key_only` the key alone goes to standard output, for a script to pick up.
fn remote_add(name: &str, key_only: bool) -> ExitCode {
    let Ok(mut connection) = daemon_connection() else { return ExitCode::from(1) };
    if connection.send(&Request::Remote { name: name.to_owned() }).is_err() {
        return fail("the daemon did not answer");
    }
    let phone = match connection.next_event() {
        Ok(Some(Event::Asking { phone, expires_in_seconds })) => {
            eprintln!("Open Farloop on {phone} and tap Add. Waiting up to {} minutes; Ctrl-C takes the question back.", expires_in_seconds / 60);
            phone
        }
        Ok(Some(Event::Error { message })) => return fail(&message),
        _ => return fail("the daemon did not answer"),
    };
    match connection.next_event() {
        Ok(Some(Event::SetupKey { key, name })) => {
            if key_only {
                println!("{key}");
            } else {
                println!("{name} was added to {phone}. On each machine, run:\n");
                println!("  {INSTALL_LINE}\n  farloop join {key}\n");
                println!("One key sets up as many machines as you like. Each one reaches your phone as {name}.");
                println!("This key is shown once. Treat it like a password: whoever has it can ask");
                println!("your phone to sign in as {name}. To stop them all, forget {name} in the phone app.");
            }
            ExitCode::SUCCESS
        }
        Ok(Some(Event::Error { message })) => fail(&message),
        _ => fail("the daemon went away"),
    }
}

fn remotes() -> Result<Vec<farloop::ipc::Remote>, ExitCode> {
    let mut connection = daemon_connection()?;
    match connection.ask(&Request::Status) {
        Ok(Event::Status { remotes, .. }) => Ok(remotes),
        _ => Err(fail("the daemon did not answer")),
    }
}

fn remote_list() -> ExitCode {
    let Ok(remotes) = remotes() else { return ExitCode::from(1) };
    if remotes.is_empty() {
        println!("No setup key was made on this computer. Make one: farloop remote add <name>");
    }
    for remote in remotes {
        println!("{}  added {}", remote.name, remote.added);
    }
    ExitCode::SUCCESS
}

fn remote_forget(name: &str) -> ExitCode {
    let Ok(remotes) = remotes() else { return ExitCode::from(1) };
    let Some(remote) = remotes.into_iter().find(|remote| remote.name == name || remote.id == name) else {
        return fail(&format!("nothing named {name} is in the list. See: farloop remote list"));
    };
    let done = set(Request::ForgetRemote { id: remote.id });
    if done == ExitCode::SUCCESS {
        println!("{} is off this computer's list. Its machines can still ask your phone until you forget it in the phone app.", remote.name);
    }
    done
}

/// Reads one line from the terminal without showing it.
fn read_hidden_line() -> io::Result<String> {
    #[cfg(unix)]
    let shown = unsafe {
        let mut settings: libc::termios = std::mem::zeroed();
        (libc::tcgetattr(libc::STDIN_FILENO, &mut settings) == 0).then(|| {
            let mut hidden = settings;
            hidden.c_lflag &= !libc::ECHO;
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &hidden);
            settings
        })
    };
    let mut line = String::new();
    let read = io::stdin().lock().read_line(&mut line);
    #[cfg(unix)]
    if let Some(settings) = shown {
        unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &settings) };
        eprintln!();
    }
    read.map(|_| line)
}

/// On a machine with no screen: takes the place a setup key was made for. The key comes
/// from the command line, from `FARLOOP_SETUP_KEY`, from a pipe, or is asked for.
fn join(key: Option<String>, replace: bool) -> ExitCode {
    let key = match key.or_else(|| std::env::var("FARLOOP_SETUP_KEY").ok().filter(|key| !key.trim().is_empty())) {
        Some(key) => key,
        None if io::stdin().is_terminal() => {
            eprint!("Setup key (made in the Farloop app, under Devices): ");
            match read_hidden_line() {
                Ok(line) => line,
                Err(error) => return fail(&format!("the key could not be read: {error}")),
            }
        }
        None => {
            let mut piped = String::new();
            if io::stdin().read_to_string(&mut piped).is_err() {
                return fail("the key could not be read");
            }
            piped
        }
    };
    if key.trim().is_empty() {
        return fail("no setup key was given. Make one in the Farloop app under Devices, or with `farloop remote add <name>` on a paired computer");
    }
    let Ok(mut connection) = daemon_connection() else { return ExitCode::from(1) };
    match connection.ask(&Request::Join { key: key.trim().to_owned(), replace }) {
        Ok(Event::Paired { phone }) => {
            println!("This machine is paired with {phone}. Its sign-ins go to that phone.");
            println!("Run a tool through Farloop: farloop run -- <command>");
            ExitCode::SUCCESS
        }
        Ok(Event::Error { message }) => fail(&message),
        _ => fail("the daemon did not answer"),
    }
}

fn set(request: Request) -> ExitCode {
    let Ok(mut connection) = daemon_connection() else { return ExitCode::from(1) };
    match connection.ask(&request) {
        Ok(Event::Done) => ExitCode::SUCCESS,
        Ok(Event::Error { message }) => fail(&message),
        _ => fail("the daemon did not answer"),
    }
}

fn stop() -> ExitCode {
    let Ok(paths) = paths() else { return ExitCode::from(1) };
    match Connection::connect(&paths) {
        Ok(mut connection) => match connection.ask(&Request::Stop) {
            Ok(_) => ExitCode::SUCCESS,
            Err(error) => fail(&format!("the daemon did not answer: {error}")),
        },
        Err(_) => {
            eprintln!("farloop: the daemon was not running");
            ExitCode::SUCCESS
        }
    }
}

fn runtime() -> Result<tokio::runtime::Runtime, ExitCode> {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|error| fail(&format!("could not start: {error}")))
}

/// With `exit_with_parent`, the daemon stops when the program that started it goes away.
/// The menu bar app uses this, so a crash or an update never leaves an old daemon behind.
fn daemon(exit_with_parent: bool) -> ExitCode {
    let Ok(paths) = paths() else { return ExitCode::from(1) };
    let endpoint = paths.clone();
    let parent = platform::Parent::current();
    let Ok(runtime) = runtime() else { return ExitCode::from(1) };
    runtime.block_on(async {
        let daemon = match Daemon::bind(paths, Arc::new(ThisMachine)).await {
            Ok(daemon) => daemon,
            Err(error) => return fail(&error.to_string()),
        };
        if let Ok(program) = std::env::current_exe() {
            daemon.watch_tunnel_with(program);
        }
        // A machine handed its setup key in the environment comes up configured.
        if let Some(key) = std::env::var("FARLOOP_SETUP_KEY").ok().filter(|key| !key.trim().is_empty()) {
            match daemon.join_unless_paired(&key) {
                Ok(Some(phone)) => eprintln!("farloop: set up from FARLOOP_SETUP_KEY, paired with {phone}"),
                Ok(None) => {}
                Err(problem) => eprintln!("farloop: FARLOOP_SETUP_KEY was not used: {problem}"),
            }
        }
        tokio::select! {
            _ = daemon.run() => {}
            _ = platform::stop_signal() => {}
            _ = parent.gone(), if exit_with_parent => {}
        }
        farloop::local::Listener::forget(&endpoint);
        ExitCode::SUCCESS
    })
}

/// Plays the phone in a terminal. It pairs and talks through the relay like the real
/// apps; the one thing it lacks is a browser, so the person carries the two URLs.
fn dev_phone(code: Option<String>, clipboard: bool) -> ExitCode {
    // With no code given, ask this computer's daemon for one and stay to hear the result.
    let mut asked = None;
    let code = match code {
        Some(code) => code,
        None => {
            let Ok(mut connection) = daemon_connection() else { return ExitCode::from(1) };
            match ask_for_code(&mut connection, false) {
                Ok(Event::PairingCode { code, .. }) => {
                    asked = Some(connection);
                    code
                }
                Ok(Event::Error { message }) => return fail(&message),
                _ => return fail("the daemon did not answer"),
            }
        }
    };
    let Ok(runtime) = runtime() else { return ExitCode::from(1) };
    runtime.block_on(async {
        let mut phone = match SimPhone::pair(&code, "Terminal phone").await {
            Ok(phone) => phone,
            Err(problem) => return fail(&format!("pairing failed: {problem}")),
        };
        drop(asked);
        println!("Paired with {}. Logins sent to the phone appear here; Ctrl-C to stop.", phone.computer());

        let mut typed = tokio::io::BufReader::new(tokio::io::stdin()).lines();
        // The newest login is the one a pasted address answers.
        let mut current: Option<String> = None;
        // Requests to add a machine, whose result is worded differently from a login's.
        let mut machines: Vec<String> = Vec::new();
        loop {
            print!("> ");
            let _ = io::stdout().flush();
            tokio::select! {
                event = phone.next() => match event {
                    Some(PhoneEvent::Request { attempt, computer, sign_in_host, cli, expires_in_seconds }) => {
                        let authorize_url = phone.sign_in(&attempt).map(|sign_in| sign_in.authorize_url).unwrap_or_default();
                        println!("\nSign-in at {sign_in_host}, asked for by: {cli} on {computer}  (open for {} min)", expires_in_seconds / 60);
                        if clipboard && copy_to_clipboard(&authorize_url) {
                            println!("The sign-in URL is on the clipboard. Open it on the phone and sign in.");
                        } else {
                            println!("Open this URL on the phone and sign in:\n{authorize_url}");
                        }
                        println!("Then paste the http://localhost… address the phone ended on, or type `deny`.");
                        current = Some(attempt);
                    }
                    Some(PhoneEvent::Code { attempt, computer, host, user_code, verification_url, cli, .. }) => {
                        println!("\n{cli} on {computer} asks you to enter a code at {host}.");
                        println!("Code: {user_code}\nPage: {verification_url}");
                        println!("Enter it on the phone. Type `deny` to refuse instead.");
                        current = Some(attempt);
                    }
                    Some(PhoneEvent::Introduction { attempt, computer, name, expires_in_seconds }) => {
                        println!("\n{computer} asks to add a machine: {name}  (open for {} min)", expires_in_seconds.div_ceil(60));
                        println!("It will be able to ask this phone to sign in. Type `add` to agree, `deny` to refuse.");
                        machines.push(attempt.clone());
                        current = Some(attempt);
                    }
                    Some(PhoneEvent::Paired { .. } | PhoneEvent::PairingFailed { .. }) => {}
                    Some(PhoneEvent::Refused { reason, is_final, .. }) => {
                        println!("\nNot replayed: {reason}.{}", if is_final { "" } else { " Paste the right address to try again." });
                    }
                    Some(PhoneEvent::Outcome { attempt, result, detail }) => {
                        if machines.contains(&attempt) {
                            println!("\nResult: {detail}");
                        } else {
                            println!("\nResult: {}", describe(result, &detail));
                        }
                        if current.as_deref() == Some(attempt.as_str()) {
                            current = None;
                        }
                    }
                    None => {
                        println!("\nThe connection to the relay ended.");
                        return ExitCode::from(1);
                    }
                },
                line = typed.next_line() => {
                    let Ok(Some(line)) = line else { return ExitCode::SUCCESS };
                    let text = line.trim();
                    let sent = match (&current, text) {
                        (_, "") => Ok(()),
                        (None, _) => Err("no login is waiting".to_owned()),
                        (Some(attempt), "deny") => phone.deny(attempt).await,
                        (Some(attempt), "add") => phone.accept_introduction(attempt).await.map(|name| println!("Added {name}.")),
                        (Some(attempt), url) => phone.callback(attempt, url).await,
                    };
                    if let Err(problem) = sent {
                        println!("Not sent: {problem}.");
                    }
                }
            }
        }
    })
}

fn copy_to_clipboard(text: &str) -> bool {
    let Ok(mut child) = Command::new(platform::CLIPBOARD).stdin(Stdio::piped()).spawn() else { return false };
    let written = child.stdin.take().is_some_and(|mut stdin| stdin.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|status| status.success()) && written
}
