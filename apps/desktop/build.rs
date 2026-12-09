//! Tells Tauri which commands the window may call. Anything not listed here and in
//! `capabilities/main.json` is refused, whatever the page asks for.

const COMMANDS: &[&str] = &[
    "about",
    "ui_ready",
    "status",
    "start_daemon",
    "set_policy",
    "pair_start",
    "pair_with_relay",
    "pair_cancel",
    "unpair",
    "remote_start",
    "remote_cancel",
    "remote_copy",
    "remote_reveal",
    "remote_done",
    "forget_remote",
    "download_code",
    "settings",
    "make_default_browser",
    "give_back_default_browser",
    "choose_browser",
    "set_open_at_login",
    "install_command",
    "copy_hint",
    "cloudflared_hint",
    "show_log",
    "set_first_run",
    "quit",
];

fn main() {
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)))
        .expect("the Tauri build step failed");
}
