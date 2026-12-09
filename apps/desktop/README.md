# Farloop for Windows and Linux

The app people install on a Windows PC or a Linux desktop. It is a window, a tray icon
and first run around the `farloop` daemon. The daemon does the work, as it does behind
the Mac's menu bar app. The `farloop` command ships inside every package and stays
usable by itself.

What the window shows and says is fixed by the desktop spec that the Mac app follows
too. The two must read like one product.

## What it is made of

- **A Rust program** (`src/`), built with [Tauri 2](https://v2.tauri.app). It keeps one
  copy running, owns the window and the tray icon, starts the daemon, and answers the
  window's questions.
- **The window's files** (`ui/`): plain HTML, one style sheet and two scripts. There is
  no Node, no bundler and no build step. Tauri puts the files inside the program.
- **The `farloop` command**, copied in beside the program when it is built.

| Path | What |
|---|---|
| `src/app.rs` | One running copy, the window, the tray icon. |
| `src/commands.rs` | Everything the window may ask for. |
| `src/daemon.rs` | The link to the daemon, through `farloop::client` and `farloop::ipc`. Starts the daemon and keeps it running. |
| `src/default_browser/` | Being the default browser. One file per system. |
| `src/command_line.rs` | Getting the `farloop` command on the PATH. |
| `src/store.rs` | What the app remembers: how far first run got, the browser for ordinary links. |
| `ui/loop.js` | The loop, drawn and moved as the other apps do it. |
| `ui/app.js`, `ui/app.css` | The window. |
| `packaging/` | The launcher entry for Linux and the installer additions for Windows. |
| `tests/` | A stand-in daemon, a picture script for a plain browser, and the Linux container tests. |

## Three locks on the window

The window shows the app's own files and nothing else. It never loads a page from
anywhere and never shows a sign-in page. Sign-ins happen in the system's browser on the
phone.

1. `allowed` in `src/app.rs` refuses every address but the app's own.
2. The content security policy in `tauri.conf.json` allows scripts, styles and fonts
   from the app's own files only. There is no inline script or style in `ui/`.
3. `build.rs` and `capabilities/main.json` list the commands the window may call.
   Nothing else can be called from the page: no file, shell, network or clipboard access.

Two secrets are kept away from the page. A pairing code is turned into the squares of
its QR code in Rust, and only the squares go to the window. A setup key stays in Rust:
the window gets a shortened form to show, and `Copy` copies from the Rust side. The key
is wiped when the dialog closes. Neither is logged or stored.

## Build and run

Needs Rust 1.92 or later. On Linux it also needs the web view and tray libraries:

```sh
# Debian and Ubuntu
sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev build-essential
```

On Windows it needs the Microsoft C++ build tools. The web view (WebView2) is part of
Windows 10 and 11.

```sh
apps/desktop/build.sh            # the farloop command, then the app
FARLOOP_HOME=/tmp/fl-desk apps/desktop/target/debug/farloop-app
```

`FARLOOP_HOME` keeps a trial apart from a real setup. Keep it short: a socket path has
a length limit. The app starts `farloop daemon --exit-with-parent` from beside itself
when no daemon answers. A daemon that already answers is left alone, and so is one that
a systemd user unit runs.

It also runs on a Mac, which is how most of it was written. The Mac has its own app
(`apps/macos`); there this one leaves the default browser alone.

To pair without a phone, run a relay and the terminal phone as `docs/development.md`
describes. `scripts/dev-stack.sh` shows the relay's settings.

Other ways to start it:

```
farloop-app --background    start without the window; "Open at login" uses this
farloop-app open <url>      pass a link on to the farloop command beside it
```

## Package

```sh
cargo install tauri-cli --version "^2" --locked     # once
apps/desktop/package.sh
```

The files land in `apps/desktop/dist`, named as the website expects them:

- Linux: `farloop-<tag>-linux-<arch>.deb`, `.rpm` and `.AppImage`, with `<arch>` as
  `x86_64` or `aarch64`. The `.rpm` also needs the `rpm` program to be installed.
- Windows: `farloop-<tag>-windows-x64-setup.exe`. Run `package.sh` from Git Bash.

`FARLOOP_TAG` sets `<tag>`. Without it the tag is `v` and the version in `Cargo.toml`.
`--cli <file>` bundles a `farloop` you built elsewhere. The release workflow passes the
static Linux build that way.

Build Linux packages on the oldest system you want to support. Debian 12 and Ubuntu
22.04 are the oldest with the web view Tauri 2 needs. `tests/linux/build.sh` builds
them in a Debian 12 container.

### What a Linux package installs

| File | What |
|---|---|
| `/usr/bin/farloop-app` | The app. |
| `/usr/bin/farloop` | The command, with the daemon inside it. |
| `/usr/share/applications/farloop-app.desktop` | The launcher, shown as "Farloop". |
| `/usr/share/applications/farloop.desktop` | The link handler, from `packaging/linux`. It runs `farloop open %u`. |
| `/usr/lib/systemd/user/farloop.service` | The daemon as a user service, from `packaging/linux`. It is not switched on. |
| `/usr/share/icons/hicolor/…/farloop-app.png` | The icon. |

The app starts the daemon itself, so the service is for machines without the app's
window: `systemctl --user enable --now farloop`.

An AppImage cannot install files. It carries the handler and the unit under
`usr/share/farloop/`. When someone makes Farloop the default browser from an AppImage,
the app writes the handler into `~/.local/share/applications`, pointing at the AppImage
file. Moving the file afterwards breaks that until the button is pressed again.
Settings offers to copy the `farloop` command to `~/.local/bin`.

Like every AppImage, it leaves a few libraries to the system: X11, fonts, sound, and
the graphics libraries (Mesa, Wayland). Every desktop has them; a bare container does
not. `tests/linux/appimage.sh` lists them.

### What the Windows installer does

It installs for the current user, under `%LOCALAPPDATA%\Farloop`, and asks for no
administrator rights. It adds a Start menu entry and an uninstaller. The app is
`farloop-app.exe`, because `farloop.exe` is the command. The installer adds that folder
to the user's PATH, so a new terminal finds `farloop`; the uninstaller takes it out.
`packaging/windows/hooks.nsh` holds those additions.

Three programs are installed: the app, `farloop.exe` and `farloop-open.exe`, the link
handler Windows starts once Farloop is the default browser (`tauri.windows.conf.json`
adds it). The daemon keeps its key and settings in `%LOCALAPPDATA%\Farloop\Data`, a
folder of its own with its own access rule. An update leaves that folder and the choice
of default browser alone. An uninstall takes Farloop out of the list of browsers, and
removes the key and the pairing only when "Delete the application data" is ticked.

The installer is not signed yet. Windows shows its "unknown publisher" warning.

## Being the default browser

Farloop sees a tool's sign-in page only when the system hands it the link. The window
calls the functions in `src/default_browser/mod.rs` and nothing else.

- **Linux** (`linux.rs`) works. It uses `xdg-settings`, then `xdg-mime`, then writes
  `mimeapps.list` itself. Ordinary links go on to the browser chosen in Settings: the
  daemon is told its desktop entry, and `farloop open` starts it with `gtk-launch`.
- **Windows** (`windows.rs`) calls `farloop::browser::windows`, which the
  `farloop browser …` commands use too. Windows lets only the person change the default,
  so the button offers Farloop as a browser for this account and opens Settings on its
  page; the window notices when the choice is made. This is compiled and has not been
  run on Windows. `docs/windows.md` has the steps to try it.

## Test

```sh
cd apps/desktop && cargo test          # the message shapes, the handler file, small rules
```

**The window in a plain browser.** `tests/shots.mjs` serves `ui/` and takes pictures in
headless Chrome, with `tests/fake-bridge.js` standing in for the Rust side.
`tests/scenes.mjs` lists the states. It needs Node 22 and Google Chrome.

```sh
node apps/desktop/tests/shots.mjs /tmp/shots --system windows
node apps/desktop/tests/shots.mjs /tmp/shots --only remote --theme dark
```

These pictures show the window's content only. They are not the app running on Windows.

**The real app on Linux, in a container.** Needs Docker.

```sh
apps/desktop/tests/linux/build.sh                    # the three packages, into dist/
apps/desktop/tests/linux/tour.sh /tmp/tour           # first run, pairing, a sign-in, settings
apps/desktop/tests/linux/tour.sh /tmp/tour dark      # the same in the dark look
apps/desktop/tests/linux/remote-tour.sh /tmp/tour    # adding a remote machine
apps/desktop/tests/linux/install.sh /tmp/tour        # the .deb in a clean Debian 12
apps/desktop/tests/linux/appimage.sh /tmp/tour       # the AppImage in a clean Debian 12
```

Each prints what it checked, one line per check, and ends with an error if one failed.

- `tour.sh` runs the app on a display in memory with the real daemon, a relay and the
  terminal phone. It is driven with the keyboard only and reads the pairing code back
  from its own screenshot. It makes Farloop the default browser, opens an ordinary
  link, carries a sign-in from `scripts/fake-cli.py`, and closes and reopens the window.
- `remote-real.sh` adds a remote machine with nothing played: the real daemon, a relay
  and the terminal phone, then a second daemon that joins with the key copied from the
  window and carries a sign-in to the same phone.
- `remote-tour.sh` uses `tests/fakedaemon.py` for the daemon's side. It checks that
  `Copy` holds the whole key and that the key is in no file.
- `install.sh` installs the `.deb` with `apt`, checks the files, starts the installed
  app, and switches the default browser both ways.
- `appimage.sh` does the same for the AppImage, where the app has to write the link
  handler itself.

**A stand-in daemon by hand.** For any state you want to look at:

```sh
export FARLOOP_HOME=/tmp/fl-fake && mkdir -p $FARLOOP_HOME
echo '{"phone": "Sam’s iPhone", "relay": "wss://relay.example.com/v1"}' > $FARLOOP_HOME/status.json
python3 apps/desktop/tests/fakedaemon.py &
apps/desktop/target/debug/farloop-app
```

The top of `fakedaemon.py` says which files change what it answers.

## The tray icon, and closing the window

Closing the window keeps the app running: it goes on catching sign-ins. On Windows it
stays in the tray, whose menu has `Open Farloop`, how things stand in one line,
`Pair a phone…` and `Quit Farloop`. On Linux a tray icon is made only where the desktop
shows such icons (it runs a "status notifier watcher"). Without one, starting Farloop
again brings the window back, and Settings has `Quit Farloop`.

## Not done yet

- Windows: the default browser, and any run on a real PC. Nothing of the Windows build
  has been run: not the app, not the installer, not the tray.
- The tray icon on Linux has not been seen on a desktop that shows one.
- A systemd user unit that runs the daemon has not been tried beside the app.
- A real Linux desktop (GNOME, KDE) and Wayland have not been tried: only a display in
  memory with Openbox.
- A screen reader has not been tried.
