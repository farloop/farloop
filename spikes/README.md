# Spikes

Throwaway code that tests the two assumptions Farloop depends on, before anything is
built around them. Nothing here is product code.

| Spike | Question | Status |
|---|---|---|
| [`macos-intercept`](macos-intercept) | Can an app registered as the http/https handler see CLI login URLs, tell loopback logins from ordinary links, and find the waiting CLI? | Yes. Test A passed on 2026-11-28 as the real default browser. |
| [`manual-relay`](manual-relay) | Does the identity provider let another device finish the sign-in, and does the CLI accept the replayed callback? | Yes for Claude Code. Test B passed on 2026-11-28. Codex and gcloud are not installed here and are untested. |
| [`ios-loopback`](ios-loopback) | Can an iOS app capture a redirect to `http://localhost:PORT` from the system auth browser? | Works in the iOS 26.1 simulator. A real iPhone needs test C. |
| [`android-loopback`](android-loopback) | Same question for Android's Auth Tab and Custom Tabs. | Works in the Android 17 emulator with Chrome 145. A real phone needs test D. |

## What was measured on this Mac (2026-11-26 to 28)

Claude Code 2.1.332, run with a throwaway `CLAUDE_CONFIG_DIR`:

- `claude auth login` runs `open <url>` (found through `PATH`), or `$BROWSER <url>` when
  `BROWSER` is set. It does so with or without a TTY, and with `SSH_CONNECTION` set.
- The URL it opens is `https://claude.com/cai/oauth/authorize?…` with
  `redirect_uri=http://localhost:<random port>/callback`. The URL it prints in the terminal
  is a different one, for its paste-a-code flow.
- Its listener binds `127.0.0.1` only. It checks `state` and nothing else: no `Host`,
  `Origin` or `Referer` check. A `curl` with the right state went straight to the token exchange.
- A callback with the wrong state ends the attempt: `Couldn't log in: Invalid state parameter`,
  and the listener closes. A bad replay is not harmless.

gh 2.92.0: `gh auth login --web` is a device-code flow. Without a TTY it prints the code and
`https://github.com/login/device` and never opens a browser.

`macos-intercept` self-test (URLs sent with `open -a`, the default browser left alone):

- It receives URLs from `/usr/bin/open` and from `NSWorkspace.open(_:withApplicationAt:)`,
  which is how Codex opens the browser.
- The Apple Event's sender PID is useless for `open`: that process has exited by the time
  the handler looks. Looking up who listens on the redirect port works: it named
  `claude auth login` and its parent chain.

`ios-loopback` in the iOS 26.1 simulator, private session, four runs:

- An https page redirecting to `http://localhost:PORT/callback?code=…&state=…` reached the
  app's listener in about 0.7 s. No interstitial, no HTTPS upgrade attempt.
- With both families bound, Safari connected to `::1`. With only one bound, it used that one.
- Answering with a 302 to a custom scheme closed the sheet by itself and fired the completion
  handler. Closing it with `cancel()` also worked, but the completion handler did not fire.
- `NWParameters.acceptLocalOnly = true` made the listener drop every connection. Bind the
  loopback address and leave that flag off.

The simulator shares the Mac's network stack, so none of this settles a real phone.

Test A, run by the project owner on 2026-11-28 with the spike as the real default browser:

- Two `claude auth login` runs were both seen, classified as loopback logins, matched to
  the listening `claude auth login` process and its parent chain, and forwarded to Chrome
  within the same second. Restoring Chrome as the default worked.

Test B, same day: passed. Signing in on the phone's browser and replaying the localhost URL
by hand logged Claude Code in, so Anthropic does not tie the sign-in to the device that
started it.

`android-loopback` in the Android 17 emulator (API 37, Chrome 145, the app targets API 37):

- An https page redirecting to `http://localhost:PORT/callback?…` reached the app's listener
  in about 1.2 s, in an Auth Tab and in a plain Custom Tab. No interstitial, no HTTPS upgrade
  attempt, no local-network permission prompt.
- Chrome connects to `::1` first and falls back to `127.0.0.1` when only that is bound. A
  redirect to `http://127.0.0.1:PORT/…` (Codex's form) is captured on the IPv4 listener.
- A 302 to a custom scheme closes an Auth Tab with `RESULT_OK`. In a plain Custom Tab the
  same redirect reaches the app's own activity, which then removes the tab.
- Without that redirect the app can still close the tab by starting its own activity from
  behind it.
- A foreground service is required. Without one the process is marked cached within a
  second. A redirect after 0, 5 or 20 s was still captured; after 100 s nothing was, and the
  tab hung. With a foreground service the 100 s case was captured normally.
- The whole loop ran over USB against a fake CLI: authorize URL to the app, captured
  callback back, checked, replayed once, the CLI's `/success` redirect followed.

The emulator's Chrome has no account and no saved passkeys, so this says nothing about the
real sign-in pages, other browsers, or a manufacturer's battery management.

## Test A: default browser on this Mac (2 minutes)

```sh
spikes/macos-intercept/build.sh
open spikes/macos-intercept/build/FarloopSpike.app
```

1. `⇄ spike` appears in the menu bar. Choose **Make FarloopSpike the default browser…** and
   confirm in the macOS dialog.
2. In a terminal run `CLAUDE_CONFIG_DIR=/tmp/farloop-a claude auth login`.
   Expected: the Claude sign-in page opens in Chrome as usual. Press Ctrl-C and close the tab.
3. Click a link in any other app.
   Expected: it opens in Chrome with no visible delay.
4. Choose **Show log**.
   Expected for step 2: `LOOPBACK LOGIN redirect=http://localhost:<port>/callback`, then
   `listener: … cmd=claude auth login`, then `-> would offer this login to the phone`.
   Expected for step 3: `ordinary link -> forward untouched`.
5. Choose **Restore previous default browser…**, confirm, then **Quit**.

## Test B: carry the two URLs by hand (5 minutes, phone browser only)

```sh
python3 spikes/manual-relay/relay.py claude
```

It uses a throwaway config directory and signs that login out again at the end. Your real
Claude Code login has a different Keychain item and is not touched.

1. The authorize URL is on the clipboard. Paste it into Safari or Chrome on the phone and sign in.
   Expected: after you approve, the browser lands on a page that cannot load, at `localhost`.
2. Copy the full address from the address bar (`http://localhost:<port>/callback?code=…&state=…`).
3. On the Mac press Enter (Universal Clipboard), or paste the address.
   Expected: `Callback matches the attempt`, then
   `claude auth status (throwaway config): LOGGED IN`.

If the phone shows an error before it reaches `localhost`, the identity provider is refusing
the cross-device sign-in. That text is the result to report.

## Test C: capture on a real iPhone (10 minutes)

Open `spikes/ios-loopback/FarloopSpike.xcodeproj`, pick your team under
Signing & Capabilities (a free personal team is enough), and run it on the phone.

1. Tap **Run self-test**, then **Continue** on the alert.
   Expected: the sheet closes by itself within about a second. A **Captured callback URL**
   section shows `http://localhost:<port>/callback?code=SELFTEST&state=…`. The log ends with
   `sheet closed itself on the farloopspike:// redirect` and
   `RESULT: captured the localhost redirect`. No Local Network permission prompt appears.
2. Real login. On the Mac run `python3 spikes/manual-relay/relay.py claude`. On the phone tap
   **Paste from clipboard**, **Start sign-in**, **Continue**, and sign in.
   Expected: the sheet closes by itself and the captured URL appears. Tap
   **Copy captured URL**, then press Enter on the Mac. Expected: `LOGGED IN`.
   Note whether you were already signed in from Safari and whether Face ID, passkeys and
   password autofill were offered.
3. Three variations, one line each:
   - Turn off **Close the sheet with a 302 to a custom scheme** and run the self-test again.
     Expected: a "Captured" page, then the sheet closes.
   - During a real sign-in, switch to another app for 30 seconds, come back and finish.
     Is the redirect still captured?
   - Turn on Settings > Apps > Safari > Not Secure Connection Warning and run the self-test.
     Captured, or a warning page?
4. Tap **Copy log** after each run and send the logs back.

The simulator version of step 1 runs unattended:

```sh
xcrun simctl launch --console-pty booted dev.farloop.spike.loopback -autotest
```

Add `-cancel`, `-v4only` or `-v6only` for the other variants.

## Test D: capture on a real Android phone (10 minutes, USB cable)

On the phone, turn on USB debugging: Settings > About phone, tap **Build number** seven
times, then Settings > System > Developer options > **USB debugging**. (On Samsung the build
number is under About phone > Software information.) Plug the phone into the Mac and accept
the **Allow USB debugging?** prompt.

```sh
export PATH="/opt/homebrew/share/android-commandlinetools/platform-tools:$PATH"
adb devices        # expected: one line ending in "device"
spikes/android-loopback/build.sh
adb install -r spikes/android-loopback/app/build/outputs/apk/debug/app-debug.apk
```

1. Open **Farloop Spike** on the phone and tap **Run self-test**.
   Expected: a browser tab opens and closes by itself within about two seconds. The app shows
   `Captured callback URL: http://localhost:<port>/callback?code=SELFTEST&state=…` and the log
   ends with `RESULT: captured the localhost redirect`.
2. Real login, carried over USB. On the Mac run:

   ```sh
   python3 spikes/manual-relay/relay.py claude --android
   ```

   Expected: the Claude sign-in page opens on the phone inside the spike app. Sign in and
   approve within three minutes (the spike's foreground service is a short one). The tab
   closes by itself and the Mac prints `The phone captured a callback URL`, then
   `Callback matches the attempt`, then `claude auth status (throwaway config): LOGGED IN`.
   Note whether the phone's browser was already signed in and whether a passkey or the
   password manager was offered.
3. Run step 2 once more, and during the sign-in switch to another app for 30 seconds before
   coming back to approve. Is the redirect still captured?
4. Send back the phone's log, which also names the browser and the Android version:

   ```sh
   adb shell run-as dev.farloop.spike.loopback cat files/log.txt
   ```

5. Put the phone back as it was: `adb uninstall dev.farloop.spike.loopback`, then turn
   USB debugging off.

The emulator version of step 1 runs unattended:

```sh
adb shell am start -n dev.farloop.spike.loopback/.MainActivity --ez autotest true
adb logcat -s FarloopSpike:I     # ends with SPIKE-RESULT captured
```

Add `--es mode customtab`, `--ez keepalive false`, `--ez scheme false` or `--es only IPv4`
for the other variants.

## Android toolchain on this Mac

Installed with Homebrew on 2026-11-28: `openjdk@21`, `gradle`, and the
`android-commandlinetools` cask, whose SDK lives in
`/opt/homebrew/share/android-commandlinetools` (about 7 GB with the Android 17 emulator
image). The network here routes IPv6 only, and Java prefers IPv4 unless told otherwise, so
`build.sh` sets `-Djava.net.preferIPv6Addresses=system`. The same option is needed for
`sdkmanager` and `avdmanager`.
