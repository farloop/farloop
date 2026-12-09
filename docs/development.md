# Working on Farloop

How to build it, try it on one machine, and find your way around. What it is and how to
use it are in the [README](../README.md).

## Build

Needs Rust (`brew install rustup && rustup default stable`) and Xcode's command line tools.

```sh
cargo test --workspace     # the two security rules and the sealed link are in crates/farloop-core
apps/macos/build.sh        # apps/macos/build/Farloop.app, with the farloop command inside
apps/ios/build.sh          # the iOS app, for the simulator
apps/android/build.sh      # the Android app (debug APK)
apps/desktop/build.sh      # the Windows and Linux app; it also runs on a Mac while developing
```

The tests that need the internet or `cloudflared` are skipped by default. Run them with
`cargo test --workspace -- --ignored`.

## Try it on one Mac

Two terminals, both in the repository's directory, and `brew install cloudflared` for the
tunnel. A terminal command plays the phone: it pairs and talks like the apps do, and you
carry the two URLs to a real phone's browser yourself.

```sh
open apps/macos/build/Farloop.app
alias farloop="$PWD/apps/macos/build/Farloop.app/Contents/Helpers/farloop"
farloop set relay tunnel   # this Mac is its own relay, behind a tunnel it opens
farloop dev phone          # pairs with this Mac through the tunnel and plays the phone
```

1. Click the Farloop icon in the menu bar. The panel shows **Terminal phone**, reached
   through a tunnel to this Mac. Choose **Make Farloop the default browser…** and confirm
   in the macOS dialog. Links you click still open in your browser.
2. Under **Send sign-ins to the phone** choose **Always**. In the second terminal, run a
   login with a throwaway config: `CLAUDE_CONFIG_DIR=/tmp/farloop-try claude auth login`.
   No browser tab opens. The first terminal shows `Sign-in at claude.com, asked for by:
   claude auth login`, and the sign-in URL is on the clipboard.
3. Open that URL on your phone, sign in, and copy the `http://localhost…` address the
   phone ends on. Paste it into the first terminal. It prints `Result: delivered: the
   CLI's listener answered 200` and Claude Code reports the login.
4. Set **Send sign-ins to the phone** back to **When I'm away**. While you use the Mac, a
   login opens in the browser as before. With the screen locked, it goes to the phone.
5. To undo: `claude auth logout` with the same `CLAUDE_CONFIG_DIR`, then the gear button,
   **Make … the default browser again…**, and **Quit Farloop**.

With a phone app instead of the terminal phone: choose **Pair a phone…** in the panel and
scan the code with the app.

## Try a setup key on one Mac

A setup key pairs a machine that has no screen (decision 039). It needs a relay, so this
uses one on loopback. Three terminals; the second "machine" is a second Farloop directory
on the same Mac.

```sh
cargo build -p farloop -p farloop-relay && alias farloop="$PWD/target/debug/farloop"
FARLOOP_RELAY_ADDR=127.0.0.1:8787 target/debug/farloop-relay        # terminal 1: the relay

export FARLOOP_HOME=/tmp/fl-desk                                    # terminal 2: the computer
farloop set relay ws://127.0.0.1:8787/v1
farloop dev phone                                                   # pairs, and plays the phone

export FARLOOP_HOME=/tmp/fl-desk                                    # terminal 3
farloop remote add build-box      # the phone's terminal asks; type `add` there
export FARLOOP_HOME=/tmp/fl-box   # now be the machine
farloop join flkey1_…             # the key the line above printed
farloop set policy phone && scripts/fake-cli.py                     # a login from "build-box"
```

The phone's terminal shows the sign-in as coming from build-box, which is the point. To
finish it, type `deny` there, or paste the address a phone's browser would end on: the
`url=` value of the sign-in URL, with its `%3A`, `%2F`, `%3F`, `%3D` and `%26` written
back as `:`, `/`, `?`, `=` and `&`. The fake CLI then reports that it signed in.
`farloop stop` in each directory and `rm -rf /tmp/fl-desk /tmp/fl-box` clean up. The same
run, with the installer, was done in a Debian container.

## Try the phone apps in a simulator

`scripts/fake-cli.py` is a stand-in CLI that needs no account: `--consent` shows a page
with an Approve button, `--device` prints a device code. The steps for each app are in
[apps/ios/README.md](../apps/ios/README.md) and [apps/android/README.md](../apps/android/README.md).

- Android emulator: `scripts/dev-stack.sh` runs a relay and a separate daemon on the Mac,
  with its files in `/tmp/farloop-dev`.
- iOS simulator: it shares the Mac's loopback, so the app cannot listen on a port a CLI
  on the same Mac already holds. `apps/ios/dev/linux-computer.sh` runs the daemon and the
  fake CLI in a Linux container instead, which is also closer to the real thing: the
  computer and the phone are two machines.

## The homepage

`site/` is what farloop.dev serves: three pages of plain HTML, a style sheet and one
script. The first page speaks to someone who has never heard of OAuth; `how-it-works/`
holds the technical account and `servers/` the command line. `install.sh` is the script
the one-line install runs. There is no build step and nothing is loaded from anyone else.

```sh
python3 -m http.server -d site 8000    # then open http://localhost:8000
```

Add `?theme=dark` or `?theme=light` to look at one theme whatever the system says, and
`?os=windows` (or `mac`, `linux`, `ios`, `android`, `other`) to see the page as a visitor
on that system does.

- **The download buttons** read `site/release.json`, which `scripts/site-release.mjs`
  writes when the site is published, from the release GitHub calls the latest (drafts and
  pre-releases do not count; it is the release `install.sh` finds too). With no release
  the file says so: the cards say "Coming soon" and the button at the top gives way to
  "See how it works". Files are matched by their whole names, as the release workflow
  writes them. Buttons that depend on the release stay hidden until the file is read, or
  for 2.5 seconds. Without the file, or without scripting, every button leads to the
  releases page.
- **The pictures of the apps** on the first page are drawn in HTML and CSS from the same
  design, and stay light in the dark theme as screenshots do. `pictures` at the top of
  `site/site.js` swaps either for a real screenshot.
- **The pictures in the download boxes** (`site/img/dl-*.webp`, one light and one dark
  each) are real screenshots with made-up names, cut to their top part: the Mac panel
  against a stand-in daemon, the Linux window from the test container, the iPhone from
  the simulator, Android from the emulator's sample screens (`--es show request_minute`).
  The Windows one is the app's window drawn by Chrome. Remake one by taking the
  screenshot again, resizing it to the same width and saving it as WebP at quality 80.
- **What moves** is little, and all of it stops with Reduce Motion. The sky behind the
  first screen is a canvas that `sky()` in `site.js` draws: the loop's shape echoed
  outwards in rings of dots, a slow swell through them, and the dots near the pointer
  coming forward in green. It is not drawn on a phone, where the loop is the small one,
  nor while it is out of sight. `arriving()` lets the parts of a section come in as they
  are scrolled to, once; what is on screen when the page opens is left alone. The rest is
  CSS: the waiting point, the password's dots, the cipher in the pipe, the line over the
  face, the caret in a drawn field. To take a picture of a whole page, make the window as
  tall as the page first, or the parts that were never scrolled to are not there yet.
- **The servers page is a guide** (`guide()` in `site.js`). Two ways to do one step are
  written as two `<section>`s with an `<h4>` name each, inside `<div data-ways="…">`: the
  script turns them into tabs, and without it they follow each other. The list at the
  left names the chapters by their `id`, and the script marks the one being read. A
  `<details class="fold">` opens when the address names it or something inside it.
- **Links only the owner knows** (the TestFlight invitation, the Google Play page, the
  Homebrew line) are three empty strings at the top of `site/site.js`. Fill one in and its
  button comes to life.
- **The loop** is drawn by `site.js` the way the apps draw it, and its states are in
  `style.css` under "Each state". The hero's loop runs only while it is on screen, and
  not at all with Reduce Motion.
- **The typeface** is a cut of `docs/brand/fonts` holding only what the page uses
  (37 KB instead of 660 KB). To make it again, with `pip install fonttools brotli`:

  ```sh
  fonttools varLib.instancer "docs/brand/fonts/Archivo[wdth,wght].ttf" wght=560:720 wdth=75:125 -o /tmp/archivo.ttf
  pyftsubset /tmp/archivo.ttf --flavor=woff2 --output-file=site/fonts/archivo.woff2 \
    --layout-features=kern,liga,calt,tnum,case \
    --unicodes="U+0020-007E,U+00A0,U+00A9,U+00B7,U+00D7,U+2013,U+2014,U+2018,U+2019,U+201C,U+201D,U+2026,U+2192,U+2713"
  ```
- **The picture shown with a link** (`site/img/og.png`) is a 1200 by 630 picture of
  `site/og.html`, taken with a browser.

### Hosting it

It is a folder of files, so any static host will do. It is at **Cloudflare**, where the
domain is registered and its DNS lives (decision 053).

- `scripts/site-deploy.sh` publishes it: it notes the latest release for the download
  buttons, uploads `site/` as it is, and publishes the small redirect from
  `www.farloop.dev`. It needs Node 20 or later and a Cloudflare sign-in for the account
  that holds the domain: `npx wrangler login` once on the computer, or
  `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID` in the environment.
- `packaging/site/wrangler.jsonc` says what is served: the folder, with `site/404.html`
  for a path that is no file, at `farloop.dev` and at no other address. Naming the domain
  there is all it takes: Cloudflare makes the DNS record and the certificate when the site
  is published. No code runs in front of the files, and requests for files are not
  counted against any limit.
- `site/_headers` sets the headers. Two matter. `no-transform` keeps Cloudflare from
  adding its analytics script to the pages, which it does by default and which would make
  "this site loads nothing from anyone else" untrue. `install.sh` is sent as plain text,
  so that a browser shows it instead of downloading it.
- `.github/workflows/site.yml` does the same when the site changes or a release is
  published. It needs two repository secrets: `CLOUDFLARE_API_TOKEN` (in Cloudflare: My
  Profile, API Tokens, the "Edit Cloudflare Workers" template, limited to this account
  and this domain) and `CLOUDFLARE_ACCOUNT_ID`. Without them it says so and publishes
  nothing. It has run without them, and said so.
- One switch was set by hand, in the domain's settings at Cloudflare: SSL/TLS, Edge
  Certificates, **Always Use HTTPS**. Browsers only ever use HTTPS for a `.dev` name, but
  without it `curl http://farloop.dev/install.sh` is answered over plain HTTP. It is on.

**GitHub Pages** is the other free way, and what the workflow was first written for. On
a free account the repository has to be public. The site would be published with
`actions/upload-pages-artifact` and `actions/deploy-pages`, the custom domain set in the
repository's Pages settings, and the domain's records pointed at GitHub
(`185.199.108.153` to `185.199.111.153`, and `www` as a `CNAME` to `farloop.github.io`).

## Releases

- `apps/macos/release.sh` builds the Mac app for both architectures, signs it with a
  Developer ID, has Apple notarise it, and puts it in a disk image. It needs a paid Apple
  developer account and has not been run yet.
- `apps/android/release.sh` builds the Android app signed with a release key given
  through the environment. Tried with a throwaway key.
- `packaging/linux/build.sh` builds the static Linux binaries.
- `apps/desktop/package.sh` builds the Linux packages (`.deb`, `.rpm`, AppImage) on
  Linux and the Windows installer on Windows. `apps/desktop/tests/linux/` builds and
  tries the Linux ones in containers. A Windows installer can also be made on a Mac, to
  check that it builds (`cargo tauri build --target x86_64-pc-windows-gnu --bundles nsis`,
  with `mingw-w64` and `makensis` from Homebrew); the released one comes from the Windows
  runner.
- `apps/macos/dmg.sh` makes the Mac disk image, with the app beside a link to Applications.
- `site/install.sh` is what `curl -fsSL https://farloop.dev/install.sh | sh` runs on a
  server: it finds the newest release, checks the download against the release's
  `SHA256SUMS`, and puts `farloop` in `~/.local/bin`. With `FARLOOP_SETUP_KEY` set it
  also joins. Tried in Debian and Alpine containers against a stand-in for the release
  pages (`FARLOOP_RELEASES` points it elsewhere) holding release 0.1.0's own files, and
  on a Mac against the real release. It expects the release files to be named as the
  workflow names them.
- `.github/workflows/release.yml` does all of these when a tag like `v0.1.0` is pushed,
  and collects the files in a draft release with the text of `docs/releases/<tag>.md`.
  On Windows it also tries the installer: installs it, runs the command it installed,
  and removes it. An unsigned Mac app is built and left out. `.github/workflows/ci.yml`
  runs the tests and builds every app on each push.
- **To release:** write `docs/releases/v0.2.0.md`, push the tag `v0.2.0`, read the draft
  the workflow leaves, then start the "Publish release" workflow with that tag
  (`gh workflow run publish.yml -f tag=v0.2.0`). It publishes the draft and the site.
  Releases are published that way and not with the button on the draft's page.
- Pairing goes through Farloop's relay, `wss://relay.farloop.dev/v1`, when the person
  has chosen nothing else. The address is in `crates/farloop/src/daemon.rs`.
  `FARLOOP_DEFAULT_RELAY`, set when building, names another default, for a fork or a test;
  left empty, as the release workflow leaves it when the variable is not set, it changes
  nothing. That relay is the image of `packaging/relay` on Fly.io: `scripts/relay-deploy.sh`
  publishes it, and `packaging/relay/README.md` has the steps.
- `packaging/homebrew/farloop.rb` is the Homebrew cask, to be filled in at each release.

## Layout

| Path | What |
|---|---|
| `crates/farloop-core` | The two rules (which URLs are logins, which callbacks may be replayed) and the sealed link between computer and phone. No I/O. |
| `crates/farloop` | The daemon and the `farloop` command, with the relay it runs for itself behind a tunnel. |
| `crates/farloop-relay` | The relay: holds sealed envelopes for ten minutes and reads none. |
| `crates/farloop-ffi` | The phone's engine from `farloop-core`, exposed to Swift and Kotlin. |
| `apps/macos` | The Mac app: default-browser handler, the menu bar panel, the main window, first run. |
| `apps/desktop` | The Windows and Linux app, with its own lock file and its own README. |
| `docs/brand` | The design the three apps share: the mark, the icon, the typeface, and `concept/board.html`, the drawing of every screen. |
| `apps/ios`, `apps/android` | The phone apps. |
| `packaging` | The relay's container image, and Linux service files. |
| `scripts` | A local stack and a fake CLI for trying the apps. |
| `spikes` | Throwaway experiments, kept until the phone apps replace them. |
