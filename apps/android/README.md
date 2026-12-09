# Farloop for Android

The phone side of Farloop: it receives a sign-in request from a paired computer, opens the
sign-in page in the system auth browser, captures the page's last redirect to
`http://localhost:PORT` on the phone itself, and sends that address back. It is also where
the person agrees to add a machine that has no screen to pair from (see "A machine with no
screen").

Kotlin, Jetpack Compose, Material 3. `minSdk` 29, built against and targeting API 37.
Application ID `dev.farloop.android`.

## What is in here

All protocol, encryption and checking is in the Rust engine (`crates/farloop-core`), linked
in through UniFFI. The app decides nothing about the protocol.

| File (under `app/src/main/java/dev/farloop/android`) | What it does |
|---|---|
| `Link.kt` | Keeps the one `Phone`, one WebSocket per relay (OkHttp), moves frames both ways, turns the engine's events into what the screens show. Reconnects with backoff while the app is on screen or a sign-in is under way. Knows, for each computer, whether the WebSocket it is reached through is up. |
| `Vault.kt` | Stores `phone.save()` sealed with AES-GCM under a key in the Android Keystore, in the directory that is never backed up. |
| `History.kt` | The list of recent sign-ins: host, the command's short name, computer, result and time. Twenty are kept, in a plain file in app storage. |
| `Machine.kt` | The question "add this machine?" as the screens show it, what the computer's last word on it means, and the words for how it ended. |
| `QrReader.kt` | Reads the pairing code out of camera frames with ZXing, inside the app. |
| `SignInService.kt` | Foreground service (`dataSync`) that owns the loopback listener while the sign-in page is open. |
| `LoopbackCapture.kt` | The listener: the redirect port on both `127.0.0.1` and `::1`. Asks the engine about every request; answers the callback with a 302 to `farloop://done`, everything else with a 404. |
| `MainActivity.kt` | Opens the Auth Tab (or a Custom Tab when the browser has none), the clipboard copy, the system settings. |
| `DoneActivity.kt` | Receives `farloop://done` on the Custom Tab path and returns to the app. |
| `ui/Theme.kt` | The design language's tokens: colours, the screen gradient, the display typeface and the text styles, and the motion tokens (`Motion`). |
| `ui/Track.kt` | The loop track: the stadium between the computer and this phone, in its seven states, at two sizes, with its motion. |
| `ui/Moves.kt` | How everything but the loop moves: one stage replacing another, words crossing over, a block or a row that comes and goes, a control being pressed. |
| `ui/Components.kt` | The parts: the mark, the pills, cards, command chips, the warning box, display text that fits its line, the shape of a screen. |
| `ui/Screens.kt` | Which screen is shown, the way between them, and the one background behind them all. |
| `ui/Home.kt`, `ui/Computer.kt` | Home (empty, and with computers and recent sign-ins), a computer's detail. |
| `ui/Pairing.kt` | The scanner, the paste screen, pairing in progress and how it ends. |
| `ui/Request.kt` | Sign-in request, the screen behind the browser, device code, result. |
| `ui/Machine.kt` | "Add this machine?", the wait for the computer after **Add**, and how it ended. |
| `src/debug`, `src/release` | The debug hooks below, and their empty release version. |
| `src/push`, `src/nopush` | Push through Firebase, and its empty version (see "Push"). |
| `src/test` | A test of the QR reader: generated pairing codes through the function the camera feeds. A test of the machine question: each ending against its words, as they stand in `strings.xml`. |

The engine's shared library (`app/src/main/jniLibs`) and its generated Kotlin API
(`app/src/main/java/uniffi`) are build output and git-ignored.

## A machine with no screen

A server or a cloud machine cannot show a pairing code. A computer that is already paired
asks the phone to take the machine on instead (`farloop remote add <name>` there), inside
its sealed session. The engine checks the request and reports it; the app shows it and
does what the person says.

- **The question** comes up the way a sign-in request does, over whatever is on screen,
  with the same loop: "Add build-box?", then who asks, in semibold ("*studio-mac* asks to
  add machines under this name. They will send their sign-ins to this phone, like a
  computer you paired."), the loop with the time left, and under it "Agree only if you are
  setting them up yourself, right now." The buttons are **Add** and **Don't add**.
- **Add** is the only thing that adds a machine. The link then calls the engine
  (`acceptIntroduction`), stores its state at once, as after a pairing, and sends its
  frames. Until the computer has answered, the button reads "Adding…" and the answer is
  drawn on its way back; **Stop waiting** under it leaves the screen, and what the
  computer says later is still shown.
- **Don't add** tells the computer no and closes the question at once.
- **How it ended**, in the computer's last word: "Added." ("build-box can now ask this
  phone to sign in."), "Too late." (nobody answered within five minutes), "Cancelled."
  (the question was taken back on the computer), or "Not added." with what the computer
  said. `Machine.kt` has the mapping, and `MachineTest` holds it to the words.
- **The list of computers** shows "Added by studio-mac" under such a machine's name. From
  then on it is a computer like any other: its sign-in requests arrive the same way, and
  **Forget this computer** removes it.
- A machine that was added on the phone but that the computer then reports as not added
  (the question was taken back at the same moment, or no key could be made) is forgotten
  again by the engine: no key exists for it. The link stores the engine's state once more
  after the computer's answer, whatever it is, and the list follows.
- One thing is on the screen at a time. A sign-in request comes over a question that
  waits, and the question is back once the sign-in is dealt with and its result read.
  A question that arrives takes the place of an old result.
- A question that arrives while the app is closed is waiting when the app opens, like a
  sign-in request: the launch screen stays until it is here. A push says the same fixed
  words as for a sign-in, since it carries nothing (see "Push").

The words are the same as in the iPhone app.

## Design

The app speaks the "far loop" design language with the iOS and Mac apps. A sign-in leaves
the computer, goes far, and comes back to where it started: the loop it travels is the
interface. The drawings are in `docs/brand/concept` (`board.png`, and `board.html` for the
exact numbers); the board's points are density-independent pixels here, one to one.

- **The loop track** (`ui/Track.kt`) is on every screen: a stadium between two stations,
  the computer on the left and this phone on the right. The upper edge is the way out, the
  lower edge the way back. It has seven states: idle (in reach), out (a sign-in is with the
  phone, with the time left on the lower edge), returning (the result was sent), closed
  (signed in), ended (denied, expired, not signed in), broken (out of reach) and pairing
  (not joined yet, or connecting). It is drawn in a `Canvas` from two paths and their path
  measures, so each edge is drawn and animated on its own; no stock progress component is
  involved. The lines are drawn in a layer of their own and cut out under the stations and
  the time, so the screen's gradient shows there, not a flat colour. A small version stands
  in the rows of the home screen. To a screen reader the track is one element that says its
  state in words.
- **Colours.** The tokens (sky, mid, ground, ink, ink2, ink3, onInk, surface, tonal,
  hairline, go, goSoft, amber, amberSoft, red) are in `ui/Theme.kt`, light and dark,
  following the system setting. They are fixed: nothing is taken from the wallpaper. The
  one colour, `go`, is only for what is live; buttons are ink. Every screen has the same
  background, a gradient from sky through mid to ground, drawn once in `ui/Screens.kt`
  from edge to edge, under the system bars. Material's colour roles are all mapped to
  tokens, for the one dialog and the text cursor.
- **Type.** Display type is Archivo (`res/font/archivo.ttf`, SIL Open Font License, its
  text in `assets/fonts/Archivo-OFL.txt`), one file with a weight and a width axis:
  `display()` in `ui/Theme.kt`. It is used for the sign-in host, the statements and the
  brand name. The host stands on one line and is never cut: `HostFits` in
  `ui/Components.kt` is tried in order (50 at width 125 down to 30 at width 75), and past
  the last it wraps after dots. Everything else is the system font. All of it is in scaled
  units, so the text size setting applies (Android scales large type less than small).
  Commands and codes are monospaced. In `strings.xml`, text between backticks is a command
  and gets a chip; text between asterisks is a name and is set in semibold.
- **Shapes.** Screen margin 24. An ink pill 58 high for the one primary action, at the
  bottom; text buttons 50 high under it; tonal pills; cards with radius 28, no outline and
  no shadow, rows divided by a hairline; a warning box with radius 20; round buttons drawn
  44 wide and touched over 48.
- **The mark** (`docs/brand/mark.svg`) is drawn as a vector: in Compose for the header
  (`Mark` in `ui/Components.kt`), and as vector drawables for the adaptive icon (the night
  gradient behind, the mark in paper and green in front, and a one-colour layer for themed
  icons), the launch screen (the mark on the middle colour of the gradient) and the
  notification icon (one colour).
- **Signs.** Plus, back, the chevron, the check, the cross, the dash and close are drawn
  with one round-ended line (`Glyph` in `ui/Components.kt`). The two flashlight icons are
  Material Symbols Rounded (Google Fonts, Apache License 2.0).
- **Motion** follows decision 037 (`DECISIONS.md`): the loop is the one thing with motion
  of its own, and everything else only makes room. The names and numbers are `Motion` in
  `ui/Theme.kt`: `press`, `swap`, `reveal`, `move`, `draw`, `light`, `breathe`.
  - *The loop* (`ui/Track.kt`) moves the way the iPhone app's does. Every part of it is a
    value of its own (how far each edge is a line, the dots, each ring, the lit point, its
    halo, the check, the time), and a change of state moves each part to its new place: a
    line draws or withdraws (`draw`), the point and the check light with a small spring
    (`light`, the only overshoot in the app), rings and dots cross over (`swap`). A request
    that arrives draws the upper edge from the computer to this phone, then the point
    lights and its halo opens; the halo then breathes, 2.4 seconds a cycle. The result
    sent, the lower edge sets out from the phone and slows while the computer has not
    answered. Signed in, it draws the rest and the check springs in, with the success
    haptic at that moment; not signed in, the point goes out, with the other haptic.
    After pairing the loop closes for the first time, out and back. While the phone waits
    for the computer the dots travel. A loop that breaks or mends does so with its lines.
    The seconds left roll, figure by figure, in figures of one width.
  - *Everything else* (`ui/Moves.kt`) fades and settles without bounce. A screen, or a
    stage of the scanner, replaces another with `move`: the old one fades out in 120 ms,
    the new one fades in over 280 ms while what it says rises 8. Words, numbers and
    colours that change in place cross over in 200 ms (`swap`). A block or a row that
    appears or leaves opens or closes its room in 320 ms, so that what is under it slides
    and does not jump (`reveal`). A pill's corners tighten while it is pressed, 120 ms in
    and 220 ms out (`press`); the ripple is Material's.
  - A screen opens on things as they stand. The two exceptions are events, and each is
    played once: a request arriving (a sign-in, a device code, a machine to add), and
    the screen that says how a sign-in, a pairing or a question about a machine ended.
  - A machine to add moves as a sign-in does. The question arrives along the upper
    edge. On **Add** the answer sets out along the lower edge while the button's words
    cross over to "Adding…"; "Added." draws the rest and the check springs in, with the
    success haptic, and any other ending puts the point out, with the other one.
  - Opened from cold, the app comes out from behind its launch screen on the right
    screen. A sign-in that waits on a computer reaches the phone a moment after the
    computer's relay does, and the home screen used to say "All quiet" for an instant
    before the request took its place. Now the launch screen stays until a request is
    here, or a computer has been in reach for 300 ms without one (never longer than
    1.2 s in all), and under it one screen takes another's place without motion
    (`MainActivity`, `Stages` in `ui/Moves.kt`). Later on, a computer that was out of
    reach and has just been reached is still shown as being connected to for 700 ms,
    for the same reason (`unhurried` in `ui/Screens.kt`).
  - With "Remove animations" on in the system settings, nothing draws, springs, breathes,
    travels or rolls: every change is made at once. The setting is followed while the app
    is open.
  - Material 3 Expressive's motion scheme and its shape-changing buttons are not public in
    the Compose Material 3 this project is pinned to (1.4.0), so the pressed shape is the
    app's own.
- Edge to edge, with predictive back on the screens one comes back from.

## Build

Needs Homebrew's `openjdk@21`, `gradle` and `android-commandlinetools` (with
`platforms;android-37.0`, `build-tools;37.0.0` and an NDK), and for the engine: `rustup` with
the targets `aarch64-linux-android` and `x86_64-linux-android`, and `cargo-ndk`.

```sh
apps/android/build.sh
```

It runs `crates/farloop-ffi/build-android.sh` (the engine for `arm64-v8a` and `x86_64`, and
the Kotlin API), then `gradle :app:assembleDebug`. The APK is
`apps/android/app/build/outputs/apk/debug/app-debug.apk`.

`gradle :app:testDebugUnitTest` runs the unit tests (the QR reader, the words of the machine
question), and `gradle :app:lintDebug` lint.
`gradle :app:assembleRelease` also builds (unsigned, not minified; keep rules for the
generated engine API have not been written).

Compose is pinned to the 2026.09 release: the next one needs the API 37.1 platform, which
is not installed here. The scanner uses CameraX 1.7 and ZXing core 3.5, the launch screen
`core-splashscreen`.

## Run on the emulator

```sh
export ANDROID_HOME=/opt/homebrew/share/android-commandlinetools
export PATH="$ANDROID_HOME/platform-tools:$PATH"

# 1. The emulator, with Chrome's first-run screen skipped.
$ANDROID_HOME/emulator/emulator -avd farloop37 -no-window -no-audio -no-boot-anim \
    -no-snapshot -gpu swiftshader_indirect -no-metrics &
adb wait-for-device; until [ "$(adb shell getprop sys.boot_completed)" = 1 ]; do sleep 1; done
adb shell 'echo "chrome --disable-fre --no-default-browser-check --no-first-run" > /data/local/tmp/chrome-command-line'
adb shell am set-debug-app --persistent com.android.chrome
adb install -r apps/android/app/build/outputs/apk/debug/app-debug.apk

# 2. A relay and a daemon on this Mac (leave it running in its own terminal).
scripts/dev-stack.sh

# 3. The emulator reaches them, and the demo consent page, through the Mac's loopback.
adb reverse tcp:8787 tcp:8787
adb reverse tcp:8765 tcp:8765

# 4. Pair. The code contains & and ?, so it is quoted for the device's shell.
export FARLOOP_HOME=/tmp/farloop-dev
target/debug/farloop pair --text > /tmp/farloop-code.txt &
sleep 1
adb shell "am start -n dev.farloop.android/.MainActivity --es pairing_code '$(head -1 /tmp/farloop-code.txt)'"

# 5. A login to approve on the phone. It ends with "fake-cli: signed in".
scripts/fake-cli.py --consent      # tap Continue to sign in, then Approve on the page
scripts/fake-cli.py --device       # a device code instead
```

For a run with no taps at all, start the app with `--ez auto_approve true` and run
`scripts/fake-cli.py` without `--consent`.

To add a machine with no screen, with the app paired as above:

```sh
# 6. On the paired computer. The app asks "Add build-box?"; tap Add, and this prints the
#    setup key. Don't add, or Ctrl-C here, ends it without a key.
target/debug/farloop remote add build-box

# 7. The "machine": a second daemon on this Mac, with a home of its own. It starts by itself.
export FARLOOP_HOME=/tmp/farloop-box
target/debug/farloop join <the setup key>
target/debug/farloop set policy phone
scripts/fake-cli.py --consent      # the app shows a sign-in request from build-box
```

The home screen lists build-box with "Added by" and the computer's name, also after
`adb shell am force-stop dev.farloop.android` and opening the app again. Stop that second
daemon when done (`lsof -nP -U | grep farloop-box` shows its process) and remove its folder.

To pair through the screens instead of the `pairing_code` extra: **Paste a code instead**,
tap the field, then `adb shell input text "'$(head -1 /tmp/farloop-code.txt)'"` and **Pair**.
Appending `&h=1` to the code makes the computer a hosted one (reached through its own
tunnel), which is how that state is tried until the daemon produces such codes itself.

Wait a few seconds after `adb install` before stopping the emulator with `adb emu kill`:
stopped at once, it comes back with the app half installed.

### The scanner on the emulator

The scanner works with the emulator's virtual scene camera, which shows a room, when the
pairing code is hung in that room as a poster:

1. Draw the code as a square PNG (any QR generator; Python's `qrcode` package does it).
2. In `$ANDROID_HOME/emulator/resources/Toren1BD.posters`, put the poster in front of the
   camera and name the picture. Keep a copy of the file to put back afterwards.

   ```
   poster wall
   size 0.38 0.38
   position 0.059 0.04 -1.2
   rotation 0 0 0
   default farloop-qr.png
   ```

3. Start the emulator with `-camera-back virtualscene` added to the command above.
4. Put the PNG at `$ANDROID_HOME/emulator/resources/farloop-qr.png`, then open the scanner.

The emulator reads the poster's position when it starts and its picture the first time the
camera opens, so a fresh code (they last two minutes) can be written just before step 4,
and a different code needs the emulator started again.

## Run on a real phone

1. On the phone: Settings > About phone, tap **Build number** seven times, then
   Settings > System > Developer options > **USB debugging**. Plug it in and accept the prompt.
2. `adb install -r apps/android/app/build/outputs/apk/debug/app-debug.apk`
3. The phone needs a relay it can reach.
   - With the cable plugged in, the local one works as on the emulator:
     `scripts/dev-stack.sh`, then `adb reverse tcp:8787 tcp:8787` and
     `adb reverse tcp:8765 tcp:8765`.
   - Without the cable, the computer must use a relay at a `wss://` address
     (`farloop set relay wss://…`). The app refuses plain `ws://` except to its own loopback.
4. On the computer run `farloop pair` (it draws the QR code in the terminal) or use the Mac
   app's **Pair a phone…**. In the app tap **Scan pairing code**, allow the camera, and point
   it at the code.
5. Start a login on the computer (`scripts/fake-cli.py --consent`, or a real
   `farloop run --phone -- claude auth login`), open Farloop on the phone, tap
   **Continue to sign in**.
6. When done, put a borrowed phone back as it was: `adb uninstall dev.farloop.android`, then
   turn USB debugging off.

Worth checking on a real phone, because the emulator cannot show it: the scanner on a code
on a real screen and in a terminal (dark background), the flashlight, a sign-in page that
uses a passkey or the password manager, leaving the browser for another app for a minute
during the sign-in, the haptic as the loop closes (also on "Added."), how the track's
motion feels on a real display, a browser other than Chrome, and what TalkBack says when
"Add this machine?" comes up.

## Debug extras

Debug builds read these intent extras, so a computer can drive the app over adb. They are
in `app/src/debug`; the release build has an empty version and none of them.

| Extra | What it does |
|---|---|
| `--es pairing_code '<text>'` | Pairs with that code at launch, as if it had been scanned. |
| `--ez auto_approve true` | Acts as a tap on **Continue to sign in** whenever a request arrives. This is the only way a sign-in starts without a tap. |
| `--ez plain_custom_tab true` | Opens sign-in pages in a plain Custom Tab even when the browser has Auth Tab, to try that path. |
| `--ez hold_browser true` | Starts a sign-in (the listener, the service) without opening its page, so the screen that sits behind the browser can be looked at. |
| `--ez hold_pairing true` | Keeps a scanned or pasted code from reaching the engine, so the scanner can be looked at with a code in view. |
| `--es show <name>` | Puts a made-up state on the screen, for the ones that are hard to produce; `--es show none` returns to the real state. Nothing of it reaches the engine. |

The four switches hold until the app's process ends or they are sent again with `false`.
The names `show` takes are in `DebugHooks.kt`: `pairing_failed`, `pairing_slow`,
`pairing_waiting`, `paired_tunnel`, `request_long`, `request_long_host`, `request_soon`,
`request_minute` (four seconds before its last minute starts), `note_page_closed`,
`note_no_browser`, `note_could_not_listen`, `note_not_taken`, `code`, `signing_sent`,
`result_accepted`, `result_denied`, `result_expired`, `result_listener_gone`,
`result_rejected`, `result_failed`, `result_refused`, `result_port_taken`,
`result_no_longer_open`, and for a machine to add `machine`, `machine_long`,
`machine_adding`, `machine_added`, `machine_too_late`, `machine_cancelled` and
`machine_not_added`. They name a paired computer when there is one.

No extra answers "add this machine?". A machine is added by a tap on **Add** and by nothing
else, in a debug build too; a recording taps the button with `adb shell input tap`.

`adb shell input tap X Y` taps the screen; `adb exec-out screencap -p > shot.png` takes a
screenshot; `adb shell cmd uimode night yes` switches to dark;
`adb shell settings put system font_scale 1.3` enlarges the text;
`adb shell settings put global animator_duration_scale 0` turns animations off (the app
follows it while it runs).

## Push

Without push the app works when it is opened by hand: it connects to the relay and shows
whatever request is waiting. A hosted computer (one reached through its own tunnel) never
pushes: no relay with push credentials is involved, and the app says so when such a
computer is paired and on its detail screen.

There is no Firebase project yet, so push is not built in. To add it:

1. Create a Firebase project and add an Android app with the package name
   `dev.farloop.android`.
2. Download its `google-services.json` to `apps/android/app/google-services.json`.
3. Build again.

When that file exists, `app/build.gradle.kts` applies the google-services plugin, adds
`firebase-messaging`, compiles `src/push` in place of `src/nopush` and adds the messaging
service to the manifest. The app then asks Firebase for its registration token, gives it to
the engine (`phone.setPush("fcm", token, false)`), stores the state, and asks for the
notification permission once a computer is paired. A data message posts one notification,
"A CLI on your computer needs you to sign in", which opens the app; the push itself carries
nothing, and the notification names neither the site nor the computer. A computer that asks
to add a machine wakes the phone the same way, so that notification has the same words: the
app cannot know what is waiting until it is opened.

This has been compiled against a placeholder `google-services.json` and never run: there is
no project to send from, and the relay has no sender for Google's push service yet. Firebase
Messaging 26 marks the registration token deprecated in favour of the Firebase installation
ID; which one the relay's sender will use is still to be decided (see the comment in
`src/push/.../Push.kt`).

## What the app does not do

- No WebView. It never fills, taps or scripts anything in a sign-in page.
- It never adds a machine by itself. Only the person's tap on **Add** does, in release and
  in debug builds, and a machine a computer calls added without that tap is not shown as
  added.
- It never logs, stores, shows or puts on the clipboard a sign-in page's address, a callback
  address, a `state` or a code. The one exception is the device code, which is shown, and
  copied on the person's own tap on **Copy**. Its log lines hold the sign-in host and how
  the sign-in ended.
- The list of recent sign-ins holds the site's host, the program's name (the first word of
  the command, without its arguments), the computer's name, the result and the time. It
  stays on the phone, and **Clear** empties it.
- The camera is used only while the scanner is open. Its frames are read for a QR code in
  the app and kept nowhere. No Play services are involved, and it works offline.
- `android:allowBackup="false"`, and nothing is copied to a new phone: a new phone pairs again.
