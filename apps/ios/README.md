# Farloop for iPhone

The phone's side of Farloop. A paired computer asks it to sign in for a CLI; the app shows
who is asking and where, opens the sign-in page in the system auth browser, catches the
redirect to `http://localhost:PORT` on the phone itself, and sends that address back.

Everything it decides is decided by the shared Rust engine (`crates/farloop-ffi`). The
Swift code moves frames between the engine and a WebSocket, shows the engine's events, and
runs the three platform pieces: the Keychain, the loopback listener and the auth sheet.

It is drawn in the "far loop" design language the Android and Mac apps share (the board
is `docs/brand/concept/board.png`): a track between two stations on every screen, one
typeface that goes wide for short text and narrow for long addresses, a background that
runs from pale sky to warm paper, and one colour, kept for what is live. Pictures of the
main screens are in `docs/screenshots/ios-*.png`. [How it looks](#how-it-looks) says where
each part is defined.

## Build

```sh
apps/ios/build.sh            # debug build for the simulator
apps/ios/build.sh Release
```

It first runs `crates/farloop-ffi/build-ios.sh`, which writes `apps/ios/Core/`
(`FarloopCore.xcframework` and the generated `FarloopCore.swift`). That directory is build
output and is not in git, so run `build.sh` once before opening `Farloop.xcodeproj` in Xcode.

Needs Xcode, and Rust with `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`.
The simulator build is Apple Silicon only (the engine is not built for x86_64 simulators).

The simulator build is signed ad hoc ("Sign to Run Locally"). That needs no team and no
account. It is not built with `CODE_SIGNING_ALLOWED=NO`: an unsigned app has no application
identifier, the Keychain answers it with error -34018, and the app cannot keep its pairing.

## Run in a simulator

```sh
xcrun simctl boot "iPhone 17 Pro"
xcrun simctl install booted apps/ios/build/Build/Products/Debug-iphonesimulator/Farloop.app
xcrun simctl launch booted dev.farloop.ios
```

A simulator has no camera, so **Scan pairing code** goes straight to the screen for a
pasted code. Paste the text that `farloop pair --text` prints, or use the `-pairingCode`
or `-scanImage` launch argument below.

### The whole loop on one Mac needs the computer's side in a container

The simulator shares the Mac's loopback. If the daemon and the CLI run on the same Mac
(`scripts/dev-stack.sh` with `scripts/fake-cli.py`), the CLI already listens on the redirect
port, so the app cannot listen there. It says "Port N is already in use on this phone" and
denies the request, which is the right answer on a real phone and a dead end here. Even if
it could listen, the daemon counts two listeners on one port as none and ends the login.
Pairing and device-code logins have no listener and do work against the Mac's own daemon.

`dev/linux-computer.sh` runs the daemon and `fake-cli.py` in a Linux container, which has a
loopback of its own, like a second machine. It uses the relay that `dev-stack.sh` starts,
or any relay on this Mac: `FARLOOP_RELAY_PORT=8797 apps/ios/dev/linux-computer.sh up` goes
with a relay started as `FARLOOP_RELAY_ADDR=127.0.0.1:8797 target/debug/farloop-relay`.
`FARLOOP_COMPUTER_NAME=build-box` gives the computer another name than `linux-box`.
Stopping that relay is how to see a computer go out of reach: its row says "Connecting…",
and after ten seconds "Out of reach", with the statement "One loop is open." above the list.

```sh
scripts/dev-stack.sh                      # terminal 1: the relay on ws://127.0.0.1:8787/v1
apps/ios/dev/linux-computer.sh up         # terminal 2: build the image, start the daemon
apps/ios/dev/linux-computer.sh pair       # prints a code and waits; pair the app with it
apps/ios/dev/linux-computer.sh login            # the "sign-in page" redirects at once
apps/ios/dev/linux-computer.sh login --consent  # a page with an Approve button first
apps/ios/dev/linux-computer.sh login --device   # a device code
apps/ios/dev/linux-computer.sh down
```

A login that worked ends with `fake-cli: signed in`.

A computer that is its own relay, behind a tunnel, says so in its pairing code, which then
ends in `&h=1`. The app shows such a computer as reached "through its tunnel", does not
ask for notifications on its account (no relay with push credentials is involved), and
tells the person to scan a new code when its address stops answering. `farloop pair
--tunnel --text` on this Mac makes such a code with a real tunnel (it needs `cloudflared`);
the simulator reaches it over the internet. Appending `&h=1` to the text an ordinary
`pair` prints shows the same screens without one. Pairing and requests work against the
Mac's own daemon; finishing a redirect login needs the container, as said above.

### Adding a machine that has no screen

A server or a cloud machine cannot show a pairing code. A computer that is already paired
asks the phone to take it on instead: `farloop remote add <name>` there, and the app asks
"Add *name*?". After **Add** the command prints a setup key, and `farloop join <key>` on
the machine makes it a computer of this phone like any other. On one Mac a second
`FARLOOP_HOME` plays the machine:

```sh
scripts/dev-stack.sh                                # terminal 1: relay and daemon
export FARLOOP_HOME=/tmp/farloop-dev                # terminal 2: the paired computer
target/debug/farloop pair --text                    # pair the app with this code
target/debug/farloop remote add build-box           # the app asks: Add build-box?
# Tap Add. The command prints "farloop join flkey1_…". Then, as the machine:
export FARLOOP_HOME=/tmp/farloop-box                # terminal 3: a short path
target/debug/farloop join flkey1_…                  # its daemon starts by itself
target/debug/farloop set policy phone
scripts/fake-cli.py                                 # a sign-in request from build-box
target/debug/farloop stop                           # when done; then remove the folder
```

**Don't add** closes the question at once and the command says it was declined. Ctrl-C on
the command while the question is up gives "Cancelled." on the phone. A question nobody
answers for five minutes ends in "Too late.". The request from `fake-cli.py` can be looked
at and denied here; finishing it needs the container, as said above.

### Launch arguments (debug builds only)

They are compiled out of release builds.

| Argument | What it does |
|---|---|
| `-pairingCode <text>` | Pairs at launch with this pairing code. |
| `-scanImage <path>` | Opens the scanner at launch with this picture standing in for the camera. A QR code in it is read (`CIDetector`) and handed to the same handler the camera's codes go to, `AppModel.scanned`. The picture stays the "camera" for as long as the app runs. |
| `-scanDelay <seconds>` | How long the picture is looked at before its code is read. One second if not given. |
| `-camera refused` | Opens the scanner at launch as if the camera had been refused. |
| `-autoApprove YES` | Taps **Continue to sign in** by itself when a request arrives, and never asks for notifications. Device codes are only shown. So is the question about a machine: nothing but a tap on **Add** adds one, in any build. |
| `-privateSession YES` | Opens the sign-in page in an ephemeral browser session. |

`-scanImage` exercises everything about scanning but the camera itself: the overlay, the
handler, the refusal of a code that is not Farloop's, and the pairing that follows. Any PNG
of a QR code will do. `CIQRCodeGenerator` makes one from the text of `farloop pair --text`.
The live camera path (AVFoundation, the flashlight) has not run: it needs a real iPhone.

iOS shows its own alert, "Farloop" Wants to Use "host" to Sign In, before the sign-in
sheet, and nothing on the command line can tap it. An ephemeral session has no alert, so a
run nobody touches needs both `-autoApprove YES -privateSession YES`:

```sh
xcrun simctl launch booted dev.farloop.ios -pairingCode "$(…the code…)"
# tap Done, answer the notification question once, then:
xcrun simctl terminate booted dev.farloop.ios
xcrun simctl launch booted dev.farloop.ios -autoApprove YES -privateSession YES
apps/ios/dev/linux-computer.sh login      # ends with: fake-cli: signed in
```

Without `-privateSession` the app uses the shared Safari session, as release builds always
do (`prefersEphemeralWebBrowserSession = false`), so the person is already signed in to
the provider if they are in Safari.

### Taking the pictures

`xcrun simctl io booted screenshot <file>` takes one, `xcrun simctl ui booted appearance
dark` switches the theme, `xcrun simctl ui booted content_size extra-extra-extra-large`
sets a large text size (about 135 %), and `xcrun simctl status_bar booted override --time
09:41` fixes the clock. A screenshot taken during a system transition can have a black
pill drawn where the Dynamic Island is: take it again a second later. `simctl` cannot tap.
The buttons, iOS's own alerts and the page in the sign-in sheet were tapped by a throwaway
XCUITest bundle (an empty host app and a UI-testing target that looks elements up by their
label in `dev.farloop.ios`, `com.apple.springboard` and `com.apple.SafariViewService`),
run with `xcodebuild test-without-building`. It is not kept in the repository.

The pictures in `docs/screenshots` were taken from real runs: "build-box" is the container
(started with `FARLOOP_COMPUTER_NAME=build-box`), reached through the relay, and
"studio-mac" is a daemon on the Mac, reached through a Cloudflare quick tunnel. A daemon
on the Mac goes by the Mac's own name and has no setting for another, so for these
pictures the name was replaced in the pairing code (its `n=` field) before the app read
it: the phone shows a computer under the name its code gave. The commands and hosts in
them come from stand-ins: a copy of
`scripts/fake-cli.py` started so that its command line reads `claude auth login`, `az
login` or `gh auth login --web` (the daemon shows the command line of the process that
listens for the callback), with the host of its authorize URL set to the one in the
picture. Such a request can be looked at and denied; only the ones that go through the
redirector of `fake-cli.py` can finish.

## Run on an iPhone

Open `Farloop.xcodeproj`, select the Farloop target, and under Signing & Capabilities pick
your team. A free personal team is enough for everything except push; its builds stop
launching after seven days and have to be installed again. Then run on the phone.

Two things differ from the simulator:

- The relay must be one the phone can reach, at a `wss://` address. The engine accepts a
  plain `ws://` relay only on `127.0.0.1`, which on a phone is the phone. A real-phone run
  therefore waits for a deployed relay.
- The phone has a loopback of its own, so the daemon and the CLI run on the computer as
  usual, with no container.

This has not been run on a real iPhone yet (test C in `spikes/README.md`).

## What needs a paid team

Push. The code is there: once a computer that is reached through a relay is paired and the
pairing screens are closed, the app asks for notification permission and calls
`registerForRemoteNotifications`; a token goes to the engine with
`setPush(platform: "apns", …, sandbox: <debug build>)` and is saved. Without the
entitlement, registration fails and the app ignores that: it works whenever it is open.

The app itself posts no notification. A question about a machine wakes the phone the same
way a sign-in request does: the computer asks the relay for a push, and the relay sends
its one fixed sentence for both (decision 024). The app then connects and shows whichever
it was. A machine that was added is reached through the relay of the computer that asked
for it, and the engine registers the push address for it too.

The project has no `aps-environment` entitlement on purpose: a free team cannot sign it,
and the build would fail. With a paid team:

1. Set the team on the target (`DEVELOPMENT_TEAM`).
2. Add the Push Notifications capability in Xcode. It creates `Farloop/Farloop.entitlements`
   with `aps-environment` = `development` and sets `CODE_SIGN_ENTITLEMENTS`. Distribution
   signing turns it into `production`.
3. Give the relay an APNs key for the same team, with topic `dev.farloop.ios`. Debug
   builds register as sandbox, release builds as production.

TestFlight and the App Store need the paid team too.

## How it looks

Everything is defined once and the screens are built from it:

- **Tokens and parts**: `Farloop/Theme.swift` holds the colour tokens (each with a light
  and a dark value), the background gradient, the type styles, the buttons (ink pill,
  tonal pill, plain text), the card, the command chip, the warning box, the mark and the
  page with its buttons held at the bottom. The numbers are those of
  `docs/brand/concept/board.html`, one point for one CSS pixel.
- **The loop track**: `Farloop/LoopTrack.swift`. It is drawn from scratch: each edge is a
  path that is trimmed and animated on its own, the dots are set one by one so that none
  is cut by a station or by the time left, and the line is cut out under a station's
  ring. Its states are idle, out, returning, closed, ended, broken and pairing; the small
  one in list rows is the same drawing at another size. The time left rolls second by
  second in figures of one width. With Reduce Motion on, states cross-fade, the halo is
  still and the time changes at once. To VoiceOver it is one element that says the state
  in words, with the time left as its value.
- **Motion**: `Motion` in `Farloop/Theme.swift` holds the names and numbers of decision
  037 (`press`, `swap`, `reveal`, `move`, `draw`, `light`, `breathe`) and the three
  transitions built from them: `block` for a block that appears or goes inside a screen,
  `stage` for one stage of a screen replacing another, and `words` for words swapped in
  place. No other file carries a duration of its own, apart from the few in
  `LoopTrack.swift` that belong to the loop alone (the speed of the travelling dots, the
  line that waits for the computer). The loop is the only thing that springs. Everything
  that takes `still` cross-fades or changes at once when Reduce Motion is on. Three things
  SwiftUI needs for this are noted where they are used: what leaves only fades inside an
  animated change (`moves(on:)`), a stage in a `ZStack` needs a `zIndex` or it is drawn
  under its ground while it leaves, and a screen that is being closed goes on showing what
  it showed last instead of what the model has moved on to.
  - *Opening from cold* (`OpensSettled` in `Farloop/FarloopApp.swift`): the app keeps
    the look of its launch screen for a moment while it finds out what to open on. A
    sign-in that waits on a computer reaches the phone a moment after the computer's
    relay does, and the home screen used to show for an instant before the request came
    up over it. The launch look now stays until a request is here (its screen comes up
    over it), or a computer has been in reach for 0.3 s without one, or none can be
    reached: never longer than 1.2 s. The mark stands exactly where the system's launch
    screen has it, in the middle of the whole screen. The question about a machine is a
    request like any other here: opened from cold with one waiting, the app comes out
    on it.
  - *A loop that was all dots and breaks* (still connecting, then out of reach): the half
    that holds grows out of the computer's station on both edges, and withdraws into it
    the other way round. Moved like any other change, a loose piece of line travelled
    along the lower edge. The Mac and Android apps do the same.
- **Type**: the display typeface is Archivo (`Farloop/Fonts/Archivo.ttf`, listed under
  `UIAppFonts`, with its licence `OFL.txt` beside it in the bundle). It is a variable
  font: `Display.font` sets its weight and width axes through the font descriptor's
  variation attribute. It is used for the sign-in host, the statements and the brand
  name, and for nothing else. The host is kept on one line by trying 50 pt at width 125,
  then 48 at 112, 46 at 100, 42 at 87, and 38, 34 and 30 at 75 (`HostText`). Everything
  else is the system font.
- **Text size**: every size goes through the person's text size setting (running text on
  the body curve, display type on the gentler large-title curve), and every screen
  scrolls. Checked at the largest ordinary size, about 135 %.
- **Sentences with chips**: SwiftUI's text can set neither a chip inside a sentence nor a
  line height below the font's own, so `Flow` in `Theme.swift` sets words and chips one
  after another on lines of a fixed height, as a web page does (`Sentence`, `DisplayText`).
- **Glass**: on iOS 26 the round buttons (pair a computer, back, close) are the system's
  glass (`glassEffect`), and before that the card's fill. Nothing else is glass. The glass
  is not the interactive kind: that one swells the button under the finger and springs
  back, and the buttons dim like every other control instead. The earlier path has not
  run here: this Mac has no simulator older than iOS 26.

## The icon and the launch screen

Both come from `docs/brand/`. The asset catalog needs the app icon as a 1024 px PNG with no
alpha channel. `dev/app-icon.sh` renders it from `docs/brand/app-icon.svg`; run it again
when the brand file changes:

```sh
apps/ios/dev/app-icon.sh
# which is: qlmanage -t -s 1024 -o <dir> docs/brand/app-icon.svg
# and then a few lines of CoreGraphics that redraw the PNG without its alpha channel
```

The launch screen is the mark on the middle colour of the background (`UILaunchScreen` in
`Info.plist`, with `LaunchMark` and `LaunchBackground` from the asset catalog, each in a
light and a dark version). `LaunchMark` is `docs/brand/mark.svg` at 96 points, with the
gap around the lit point painted in the launch colour instead of cut out with a mask.
Inside the app the mark is drawn as a vector from the same numbers (`Mark` in
`Theme.swift`). The `AccentColor` asset is the `go` token.

## What is in here

| File | What it holds |
|---|---|
| `Farloop/FarloopApp.swift` | The app, scene phases, and the push delegate. |
| `Farloop/AppModel.swift` | The one model: owns the engine, turns its events into screens. |
| `Farloop/RelayLinks.swift` | One `URLSessionWebSocketTask` per relay, reconnecting with backoff in the foreground. It also says whether each relay can be reached, which is a computer's status line. |
| `Farloop/SignInRun.swift` | One sign-in: the listener and the `ASWebAuthenticationSession`, up and down together. |
| `Farloop/LoopbackCapture.swift` | The listener on `127.0.0.1` and `::1` (Network.framework). |
| `Farloop/Keychain.swift` | The engine's saved state, `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`. |
| `Farloop/History.swift` | The Recent list: the last twenty sign-ins, in the app's preferences. |
| `Farloop/Theme.swift` | The design language: colour tokens, motion, type, buttons, cards, chips, the mark, and the text flow. |
| `Farloop/LoopTrack.swift` | The loop between two stations, in all its states and both sizes, with its motion. |
| `Farloop/Fonts` | Archivo, the display typeface, and its licence. |
| `Farloop/HomeView.swift` | Home, with nothing paired and with computers: the statement, the computers and the Recent list. A machine that a paired computer added says "Added by" and that computer's name in its row. |
| `Farloop/ComputerView.swift` | One computer: the loop to it, how it is reached, who added it if it showed no code of its own, and forgetting it. |
| `Farloop/ScannerView.swift` | The camera with its overlay, and the picture that stands in for it in debug builds. |
| `Farloop/PairView.swift` | Pairing around the scanner: the pasted code, the wait, and how it ended. |
| `Farloop/PromptView.swift` | A sign-in request, a device code, the browser being up, the way back, and the result. |
| `Farloop/MachineView.swift` | "Add this machine?", asked by a paired computer for a machine with no screen, and how it ended. Shown on the same cover as a sign-in request. Every word of it is in this file. |
| `Farloop/Assets.xcassets` | The app icon, the accent colour, and the launch screen's mark and colour. |
| `Info.plist` | The `farloop` URL scheme, the font, the launch screen and the local-relay exception; the rest is generated. |
| `dev/` | The container that plays the computer for simulator runs, and `app-icon.sh`. |

Rules the code keeps, and that changes must keep:

- No `WKWebView`. The sign-in page lives in the system's auth browser, where the app can
  neither read nor touch it. A device-code page opens in Safari.
- An authorize URL, a callback URL, a `state` or a code is never logged, printed, stored or
  put on the clipboard. They stay in memory for as long as the step needs them. The one
  exception is the device code, which the person's own tap on **Copy** copies (kept on
  this device, removed when the request expires). Debug builds print event names, hosts
  and outcomes to the Xcode console and nothing else.
- A sign-in starts only from the person's tap on **Continue to sign in**.
- A machine is added only from the person's tap on **Add** (`AppModel.addMachine`). No
  launch argument leads there, in any build. The engine's state is stored in the Keychain
  right after, before the computer hears the yes, exactly as after a pairing.
- The list of computers never holds a machine the result screen says was not added. The
  engine adds a machine when the person agrees, before the computer has made its setup
  key. If the computer then says anything but "accepted" (the question had just run out
  or been taken back there), no key exists, and the app forgets the machine again
  (`AppModel.settle`).
- The Recent list holds the sign-in site's host, the command's name (its first word, as
  in the computer's own journal: what follows on the command line can hold anything), the
  computer's name, how it ended and when. Nothing else, and it stays on this phone, in the
  app's preferences. **Clear** empties it.
- A pairing code goes straight to the engine. The app keeps no copy of it.
- A request to the listener counts only if the engine says it is the login's callback
  (`callbackProblem` returns nil). Everything else gets a 404.
- The listener binds both loopback addresses and needs both. If either is taken, the app
  says so and denies. Do not set `acceptLocalOnly` on it: it drops every connection.
