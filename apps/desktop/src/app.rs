//! The app around the window: one running copy, the window itself, the tray icon, and
//! the daemon kept alive behind them.
//!
//! The window shows the app's own files and nothing else. It never loads a page from
//! anywhere, and never shows a sign-in page: those open in the system's browser on the
//! phone. `allowed` below, the content security policy in `tauri.conf.json` and the
//! list of commands in `build.rs` are the three locks on that.

use std::process::ExitCode;
use std::sync::atomic::Ordering;
use std::time::Duration;

use farloop::ipc::Event;
use serde_json::json;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::commands::{self, Shared};
use crate::daemon;

const WINDOW: &str = "main";

pub fn run(background: bool) -> ExitCode {
    let shared = Shared::default();
    shared.background.store(background, Ordering::Relaxed);

    let app = tauri::Builder::default()
        // First, so that a second copy leaves before anything else starts: it hands
        // over to the one that runs, which shows its window.
        .plugin(tauri_plugin_single_instance::init(|app, _arguments, _directory| show(app, None)))
        .plugin(tauri_plugin_autostart::Builder::new().args(["--background"]).build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(shared)
        .invoke_handler(tauri::generate_handler![
            commands::about,
            commands::ui_ready,
            commands::quit,
            commands::status,
            commands::start_daemon,
            commands::set_policy,
            commands::pair_start,
            commands::pair_with_relay,
            commands::pair_cancel,
            commands::unpair,
            commands::remote_start,
            commands::remote_cancel,
            commands::remote_done,
            commands::remote_copy,
            commands::remote_reveal,
            commands::forget_remote,
            commands::download_code,
            commands::set_first_run,
            commands::settings,
            commands::make_default_browser,
            commands::give_back_default_browser,
            commands::choose_browser,
            commands::set_open_at_login,
            commands::install_command,
            commands::copy_hint,
            commands::cloudflared_hint,
            commands::show_log,
        ])
        .setup(move |app| {
            build_window(app.handle())?;
            let shared = app.state::<Shared>();
            shared.keeper.watch();
            start_tray(app.handle());
            if !background {
                // Normally the page says when it has drawn itself. Should it never do
                // so, the window still comes.
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(1500));
                    let hidden = handle.get_webview_window(WINDOW).is_some_and(|window| !window.is_visible().unwrap_or(true));
                    if hidden {
                        show(&handle, None);
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps the app: it goes on catching sign-ins, and comes
            // back from the tray icon or from starting Farloop again.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                let _ = window.app_handle().emit("hidden", ());
            }
        })
        .build(tauri::generate_context!());

    let app = match app {
        Ok(app) => app,
        Err(error) => {
            eprintln!("farloop-app: could not start: {error}");
            return ExitCode::from(1);
        }
    };
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // The daemon this app started ends with it. Another one is left alone.
            app.state::<Shared>().keeper.stop();
        }
    });
    ExitCode::SUCCESS
}

// MARK: The window

fn build_window(app: &AppHandle) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("index.html".into()))
        .title("Farloop")
        .inner_size(720.0, 560.0)
        .min_inner_size(640.0, 480.0)
        .center()
        .visible(false)
        .on_navigation(allowed)
        .build()?;
    Ok(())
}

/// The window may only ever show the app's own files.
fn allowed(url: &Url) -> bool {
    match (url.scheme(), url.host_str()) {
        // How the files inside the program are addressed: `tauri://localhost` on Linux
        // and the Mac, `http://tauri.localhost` on Windows.
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost")) => true,
        ("about", _) => url.as_str() == "about:blank",
        _ => false,
    }
}

/// Shows the window and brings it to the front. `then` says what the window should
/// open on, as the tray's `Pair a phone…` does.
pub fn show(app: &AppHandle, then: Option<&str>) {
    let Some(window) = app.get_webview_window(WINDOW) else { return };
    app.state::<Shared>().background.store(false, Ordering::Relaxed);
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
    let _ = app.emit("shown", json!({ "then": then }));
}

// MARK: The tray icon

/// The tray icon: `Open Farloop`, how things stand in one line, `Pair a phone…` and
/// `Quit Farloop`. On Linux only some desktops show such icons, so it is made when the
/// desktop says it does, and the app is complete without it.
fn start_tray(app: &AppHandle) {
    let handle = app.clone();
    std::thread::spawn(move || {
        // At login the app can be up before the desktop's panel is: look for a while.
        for attempt in 0..12 {
            if desktop_shows_tray_icons() {
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    if let Err(error) = build_tray(&app) {
                        eprintln!("farloop-app: no tray icon: {error}");
                    }
                });
                return;
            }
            std::thread::sleep(Duration::from_secs(if attempt < 4 { 2 } else { 6 }));
        }
    });
}

#[cfg(target_os = "linux")]
fn desktop_shows_tray_icons() -> bool {
    // Tray icons on Linux are "status notifier items", and a desktop that shows them
    // runs a watcher under this name on the session bus.
    let Ok(connection) = zbus::blocking::Connection::session() else { return false };
    let Ok(bus) = zbus::blocking::fdo::DBusProxy::new(&connection) else { return false };
    let Ok(name) = zbus::names::BusName::try_from("org.kde.StatusNotifierWatcher") else { return false };
    bus.name_has_owner(name).unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
fn desktop_shows_tray_icons() -> bool {
    true
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Farloop", true, None::<&str>)?;
    let state = MenuItem::with_id(app, "state", "Starting", false, None::<&str>)?;
    let pair = MenuItem::with_id(app, "pair", "Pair a phone…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Farloop", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &state, &pair, &quit])?;

    let mut tray = TrayIconBuilder::with_id("farloop")
        .tooltip("Farloop")
        .menu(&menu)
        // A click opens the window; the menu is on the other button. (Linux shows the
        // menu on any click: its tray tells apps nothing about clicks.)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show(app, None),
            "pair" => show(app, Some("pair")),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show(tray.app_handle(), None);
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    let tray = tray.build(app)?;
    app.state::<Shared>().tray.store(true, Ordering::Relaxed);

    // The line that says how things stand follows the daemon.
    std::thread::spawn(move || {
        let mut shown = String::new();
        loop {
            let line = headline(daemon::status(Duration::from_millis(600)).map(|status| status.event).as_ref());
            if line != shown {
                let _ = state.set_text(line);
                let _ = tray.set_tooltip(Some(format!("Farloop: {}", line.to_lowercase())));
                shown = line.to_owned();
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    });
    Ok(())
}

/// How things stand in a few words: the same words as the window's headline.
fn headline(status: Option<&Event>) -> &'static str {
    let Some(Event::Status { phone, phone_problem, waiting, .. }) = status else { return "Not running" };
    if !waiting.is_empty() {
        "Waiting for your phone"
    } else if phone.is_none() {
        "No phone paired"
    } else if phone_problem.is_some() {
        "Phone out of reach"
    } else {
        "Watching for sign-ins"
    }
}
