# Decisions

Each entry records a choice and why it was made. Newest last.

## 001. Test the two risky assumptions with spikes before designing anything (2026-11-26)

**Choice.** Before any architecture, check with running code how CLIs open the browser and
whether that can be intercepted, and whether a phone app can capture a redirect to
`http://localhost:PORT` from the system auth browser. The code lives in `spikes/` and is
thrown away afterwards.

**Why.** Every other part of Farloop is ordinary engineering. These two are platform
behaviours nobody documents, and if either is false the product has a different shape.
Results are in [spikes/README.md](spikes/README.md).

## 002. Spikes are native and framework-free (2026-11-26)

**Choice.** The macOS spike is a single-file AppKit program, the iOS spike is plain
SwiftUI with Network.framework, the Android spike (added 2026-11-28) is plain Java with
the `androidx.browser` library, and the manual relay is a standard-library Python script.

**Why.** A spike should fail only for platform reasons. A cross-platform framework in
between would add its own failure modes and would prejudge the stack, which is still to be
proposed and approved.

## 003. On macOS, Farloop is the default http/https handler (2026-11-28)

**Choice.** The macOS app registers as the default browser, forwards ordinary links to the
browser the user picked, and looks only at URLs that carry a loopback `redirect_uri`.
Approved by the project owner after test A.

**Why.** It is the only mechanism that sees every CLI's login URL without the CLI's help.
Codex opens the browser in-process, so a replacement `open` on `PATH` and the `BROWSER`
variable both miss it. Test A showed the handler catching real `claude auth login` runs
and forwarding them to Chrome within the same second.

## 004. Identifiers are based on `farloop.dev` (2026-11-28)

**Choice.** App and bundle identifiers start with `dev.farloop`, and the relay is planned
at a `farloop.dev` address. The owner said to assume this domain; whether it is registered
has not been checked.

**Why.** The spikes already use `dev.farloop.*`, and identifiers are painful to change once
an app is paired or published. Only the relay's address needs the domain to exist, and it
can run at any address until then.

## 005. Rust for the shared library, the daemon, the CLI and the relay (2026-11-28)

**Choice.** One Rust workspace. The owner compared it with TypeScript everywhere and chose Rust.

**Why.** The daemon is one static binary on macOS, Linux and headless machines. The rules
that decide what is intercepted and what is replayed are written and tested once, and the
same code runs on the phones. Rust has an established Noise library; TypeScript does not.
Dependencies are kept few and `Cargo.lock` is committed, because this tool sits in a login path.

## 006. Native phone apps, no React Native (2026-11-28)

**Choice.** SwiftUI on iOS, Kotlin with Compose on Android, both linking the Rust library
through UniFFI.

**Why.** The app is three screens. The hard parts are platform APIs the spikes already
exercise, and they would be native modules under any framework.

## 007. Noise for everything between the computer and the phone (2026-11-28)

**Choice.** The `snow` library. Pairing uses the `IKpsk1` pattern with a one-time secret
from the QR code. Each login attempt runs a fresh `KK` handshake, and the authorize URL is
sent only after it completes.

**Why.** Both sides prove who they are with the keys exchanged at pairing, and keys are
fresh per attempt, so a key stolen later does not open recorded traffic. It is an
analysed protocol used through a library, not an exchange designed here.

`IKpsk2` was the first choice and a test showed it wrong for this use: it mixes the secret
into the second message only, so the computer would accept a first message from anyone
who knows its public key. With `IKpsk1` the first message already proves the phone saw
the QR code.

## 008. The relay has no accounts and reads nothing (2026-11-28)

**Choice.** The relay stores sealed messages for ten minutes under random mailbox IDs and
sends a push with no content. The app fetches and decrypts the request after the user opens it.

**Why.** The brief requires a relay that learns nothing about URLs, codes or services.
With an empty push, no notification extension needs the keys.

## 009. What is intercepted and what is replayed (2026-11-28)

**Choice.** The two rules in [ARCHITECTURE.md](ARCHITECTURE.md), "The security boundary".
In short: a URL is offered to the phone only if it is a code-flow authorize URL whose
redirect is `http` on loopback and a process of this user is listening on that port. A
callback is replayed once, only inside the session of the attempt it names, only if host,
port, path and `state` match, and only if the same process is still listening.

**Why.**
- The listener check means a link alone can never raise a phone prompt.
- The port is looked up from the OS and never probed by connecting, because some CLIs
  serve exactly one connection.
- A wrong `state` ends a Claude Code login (measured), so no unchecked callback may reach
  the listener, and nothing is ever retried.
- Anything that does not fit goes to the local browser unchanged, which is what happens
  without Farloop.

## 010. Who signs in: three cases, not two (2026-11-28)

**Choice.** Locked screen, sleeping display or no desktop session: the phone. Input in the
last minute: the local browser. In between: both, and the first to finish wins.

**Why.** Idle time alone cannot tell "reading the screen" from "gone". Offering both in
the doubtful case costs nothing: the attempt is single-use, so the slower side is withdrawn.

## 011. Version 1 covers loopback logins and device-code logins (2026-11-28)

**Choice.** Loopback logins as in 009. Device-code logins (`gh`, `az login
--use-device-code`) through `farloop run`, which reads the code and the address from the
command's output and sends both to the phone. `az login` with its default form post is out.
The owner asked for everything to be covered and approved this scope.

**Why.** A device-code login has no callback, so there is nothing to replay; carrying the
code is all that is needed. It widens the principle from "two URLs" to "two URLs, or one
URL and the code the CLI printed". Farloop still never sees a token. It takes a code only
from the output of a command it started itself.

## 012. The daemon is its own process and the menu bar app is a thin client (2026-11-28)

**Choice.** One `farloop` binary is both the daemon and the command. The macOS app, the
command and the stand-in phone all talk to the daemon over a Unix socket in a directory
only the user can enter, one JSON object per line. The daemon also checks the peer's user
ID. The app starts the daemon it ships with and the daemon exits when that app goes away.

**Why.** The same daemon then runs on Linux and on headless machines with no app at all.
The app stays a few hundred lines of Swift. If the daemon does not answer within 300 ms,
the app opens the link in the browser, so a broken Farloop never blocks a link or a login.

## 013. Listeners are read from the kernel's tables, with no helper program (2026-11-28)

**Choice.** On macOS the daemon lists its user's processes and their sockets through
libproc. `struct socket_fdinfo` is not in the `libc` crate, so the offsets of the few
fields needed were taken from the SDK header with `offsetof`, checked to be identical on
arm64 and x86_64, and are tested by finding the test's own listening socket. Two
processes listening on the same port count as no listener.

**Why.** The alternatives were a crate that runs a code generator at build time, or
running `lsof` and parsing its output. This path adds no dependency and takes a few
milliseconds. When two processes share a port it is not clear whose login it is, and
sending a callback to the wrong one is the failure this check exists to prevent.

## 014. The replay is written by hand, and follows the listener's own redirect by path only (2026-11-28)

**Choice.** The callback is sent as one `GET` over one connection, with the request target
exactly as the phone's browser asked for it. Nothing is retried. If the listener answers
with a redirect to its own port, the daemon fetches that path with the query removed, at
most three times. The answer is parsed in place and wiped; only the status is kept.

**Why.** "Replayed exactly once" has to be something the code visibly does, which an HTTP
client with its own retries and redirects would hide. Codex only exits after its
`/success` page is fetched, and it puts an ID token in that redirect's query. This is the
one place a token passes near Farloop: in a response header, on loopback, from the CLI
that also stores it on disk. The daemon reads the path, drops the rest, and sends,
stores and logs none of it.

## 015. Farloop parses URLs itself and refuses anything unusual (2026-11-28)

**Choice.** No general URL parser. A URL is accepted only if it is already in the plain
form every parser agrees on: printable ASCII, lowercase `https://` and domain name, a
redirect host spelled exactly `localhost`, `127.0.0.1` or `[::1]`, a decimal port, exactly
one of each parameter that matters.

**Why.** Browsers rewrite URLs as they parse them: tabs vanish, `\` becomes `/`,
`0x7f.1` becomes `127.0.0.1`. A rule that reads a URL differently from the browser that
later opens it is a hole. Refusing costs nothing but coverage, because a refused URL
opens in the local browser as it would without Farloop.

## 016. "Accepted" means the CLI's listener took the callback, nothing more (2026-11-28)

**Choice.** An attempt ends as accepted when the listener answers the callback with a
status below 400. `farloop open --wait` exits 0 for that, 2 when the login stayed on the
computer, and 3 when it did not complete.

**Why.** Farloop cannot see whether the CLI's token exchange then succeeds: Claude Code
answers 200 first and exchanges the code afterwards. Claiming "signed in" would be a guess.

## 017. The relay speaks one small protocol over a WebSocket (2026-11-28)

**Choice.** One endpoint, one JSON object per text frame: `subscribe`, `post`, `ack`,
`register_push`. Envelopes travel as hex. A mailbox has an ID, which lets anyone leave an
envelope, and a read token, which the ID is a hash of and which alone lets someone collect
or remove envelopes or register a push. The relay stores the ID only. An envelope stays
until it is acknowledged or ten minutes old. The daemon connects only while a login or a
pairing is under way.

**Why.** The phone apps can speak it with the platform's own WebSocket and nothing else.
The token and ID split means a leaked list of mailbox IDs opens no mailbox. Keeping
envelopes until acknowledged survives a phone whose connection drops as it wakes.
Connecting only when needed means the relay cannot tell when a computer is switched on.
The senders for Apple's and Google's push services, and storage for push tokens that
survives a restart, come with the phone apps in steps 3 and 4.

## 018. Keys and the pairing live in files only the user can read, for now (2026-11-28)

**Choice.** `identity.json` and `pairing.json` in Farloop's directory, mode `0600`, on
every platform. The architecture said Keychain on macOS; that is postponed.

**Why.** A Keychain item is tied to the signature of the program that made it. The app is
signed ad hoc, so its signature changes with every build and macOS would ask for the login
password each time. With a Developer ID signature the Keychain becomes the right place,
and the files stay as the headless Linux answer.

## 019. The simulated phone speaks the real protocol; the daemon has no test-only phone (2026-11-28)

**Choice.** Step 1's stand-in phone talked to the daemon over its local socket. It is
gone. `farloop dev phone` and the tests now pair and exchange sealed envelopes through a
relay, exactly as the apps will. A session's ID is also its login attempt's ID. Once an
attempt ends its session is dropped, so a late envelope opens nothing and gets no answer.

**Why.** A second way in, kept for testing, is a second thing to secure. With one path the
tests exercise what ships, and the simulated phone is a working reference for the apps.

## 020. TLS through rustls with the ring backend, chosen explicitly (2026-11-28)

**Choice.** The relay link uses `rustls` with `ring`, installed as the process default
when a link starts.

**Why.** Without an explicit choice the library panics on the first `wss://` connection.
A test against a public endpoint caught it; the local tests use plain `ws://` and could
not. `ring` builds with no extra tools, on macOS and Linux alike.

## 021. Device-code logins are found in a command's output, and nothing is replayed (2026-11-28)

**Choice.** `farloop run -- <command>` passes the command's output through unchanged and
looks in it for a device-code prompt, when the output is not a terminal or with `--codes`.
A prompt needs four things close together: the word "code", a word that says what to do
with it ("enter", "copy", "one-time"…), a code, and an `https` address on a domain name.
The code and the address go to the phone in a sealed session; the phone checks both again
and shows them. Nothing comes back. The command's own exit tells the daemon how the login
ended, and a denial on the phone stops the command.

**Why.** A device-code login has no callback, and the code never appears in a URL that
Farloop could intercept, so the command's output is the only place to find it. Requiring
all four parts keeps lines such as `exit code 1, see https://…` from reaching the phone.
A miss costs nothing: the person reads the terminal as before. `gh` prints the prompt
without waiting for a key press exactly when it has no terminal, which is the unattended case.

## 022. The phone's logic is one engine in the shared library; the apps move frames (2026-11-28)

**Choice.** `PhoneEngine` in `farloop-core` pairs, answers session hellos, reads each
request with the computer's own rule, checks every candidate callback, and builds and
parses the relay's frames. It does no I/O. The apps keep one engine, pipe text frames
between it and a WebSocket, show its events and store its state. `farloop dev phone` and
the daemon's tests run the same engine.

**Why.** The phone-side checks are part of the security boundary: a wrong callback must
never leave the phone, and a computer must not be able to make the phone open anything
but a loopback login. Written once in Rust they are tested once, by the same tests that
exercise the daemon, and cannot drift between iOS and Android.

## 023. Linux reads /proc and asks logind (2026-11-28)

**Choice.** Listening sockets come from `/proc/net/tcp` and `/proc/net/tcp6`, matched to
the user's processes through `/proc/<pid>/fd`. Presence comes from `loginctl`: no
graphical session means nobody is at the screen, so on a server every login goes to the
phone. Static binaries are built with Docker (`packaging/linux/build.sh`).

**Why.** Neither needs a library or a helper. The whole test suite passes in a Linux
container, and a login was carried end to end there with the static binaries. Not tested:
a real Linux desktop, where Farloop would be the default link handler through
`packaging/linux/farloop.desktop`.

## 024. The push says the same fixed words for every login (2026-11-28)

**Choice.** The relay signs its own tokens for Apple's and Google's push services and
sends "A program on your computer is waiting for you to sign in." and nothing else.
Push registrations (mailbox ID and device token) are kept in one small file; envelopes
are never written to disk. Without push settings the relay still works and phones get
their requests when the app is opened.

**Why.** The relay does not know the computer, the program or the service, so it cannot
leak them in a notification. A file is enough for a list that changes when a phone pairs;
it replaces the SQLite database the proposal mentioned. The senders are tested against
local stand-ins that check the signatures and the exact requests. They have not been run
against Apple or Google, because there is no developer account or Firebase project yet.

## 025. An expired login is restarted by whoever supervises the run (2026-11-28)

**Choice.** Farloop does not watch for expired tokens. The run's supervisor starts the
login again with `farloop run --phone -- claude auth login` (or `codex login`): a wrapper
script around `claude -p`, or Claude Code's `StopFailure` hook with the
`authentication_failed` matcher.

**Why.** Neither Claude Code nor Codex opens a login page when a token expires; they stop
with an error, so there is nothing to intercept. Claude Code's documentation lists the
hook and its matcher, but shows no example and does not say whether a running session
picks up the new login. Both are untested here: a token cannot be made to expire on demand.

## 026. How the phone apps capture the redirect (2026-11-28)

**Choice.** Both apps listen on the redirect port on `127.0.0.1` and `::1` for exactly as
long as the system auth browser is open, ask the engine about every request, and answer
the one it accepts with a redirect to `farloop://done`, which closes the browser.
- iOS: `ASWebAuthenticationSession` with the shared Safari session, a Network.framework
  listener, state in the Keychain (this device only).
- Android: an Auth Tab where the browser has one, else a Custom Tab; the listener lives in
  a foreground service of type `dataSync`; state in a file sealed with an Android Keystore key.

**Why.** This is what the spikes proved. The Android service is required: without one the
process is frozen after about a minute and the redirect is never answered. `dataSync` and
not the spike's `shortService`, which the system stops after three minutes while a sign-in
with a second factor can take longer.

**Known limits.**
- Run only in the iOS simulator and the Android emulator. QR scanning, push and real
  identity providers are unverified.
- The iOS simulator shares the Mac's loopback, so the app cannot listen on a port a CLI on
  the same Mac holds. `apps/ios/dev/linux-computer.sh` puts the computer's side in a container.
- On the Android emulator, which runs a debug build of Android, the system's own log
  recorded the sign-in page's address when the tab opened. The app logs no URL. Whether a
  production phone does this is to be checked on a real one with
  `adb logcat -d | grep capturedLink`.
- Forgetting a computer on the phone does not tell the computer.

## 027. The phone sends a login's messages again when its connection returns (2026-11-28)

**Choice.** The engine keeps what it posted for each login still under way (its answer to
the hello, and the callback) and posts it again whenever a relay connection opens.

**Why.** A frame written to a connection that has silently died is lost, which a phone
moving between networks makes likely at the worst moment: right after the sign-in. A
second copy costs nothing, because sessions number their messages and the computer drops
repeats. Found while building the Android app.


## 028. Pairing through a tunnel: the computer can be its own relay (2026-11-28)

**Choice.** `farloop pair --tunnel` (and "Use a tunnel" in the Mac app) makes the daemon
run the relay itself on a loopback port, with a tunnel program in front of it that gives
the port a public `https` address. The QR code carries that address and a flag (`h=1`)
telling the phone the computer is its own relay. The default tunnel is a Cloudflare quick
tunnel, started as `cloudflared tunnel --no-autoupdate --url http://127.0.0.1:{port}`.
The command, a fixed address and a fixed port can be set for any other tunnel.

**Why.** The owner asked for pairing through a tunnel with a QR code. It also removes the
one thing that stood between the apps and a real phone: a relay somebody has to host. The
relay's protocol, the sealed link and both security rules are unchanged, so nothing new
has to be trusted with a URL or a code: the tunnel's operator stands exactly where a
relay's operator stood.

**Rejected.** A direct connection on the local network (the phone is usually elsewhere,
which is the whole point). Writing a tunnel protocol of our own (it would need a server,
which is what this avoids). Downloading `cloudflared` for the user (a program fetched and
run silently is a supply-chain risk; the user installs it and Farloop says how).

**Limits, stated to the user where they bite.** No push: the computer holds no push
credentials, so the phone hears of a request while the app is open. A quick tunnel's
address changes when it restarts (decision 031). Only the quick tunnel has been run; a
tunnel with a fixed address is untested.

## 029. The relay behind the tunnel serves only its own pairing (2026-11-28)

**Choice.** A relay run by the daemon is given the list of mailboxes it serves: those of
the pairing, of a pairing code on screen, and of the welcome a phone still has to collect.
A post, a subscription or a push registration for any other mailbox is refused.

**Why.** The public relay must take any mailbox, because it has no accounts. The relay on
someone's own computer has no such need, and its address is public. Without the list, a
stranger who learned the address could park envelopes in the daemon's memory.

## 030. A tunnel address is proven first, and a new name is looked up at its source (2026-11-28)

**Choice.** An address is used only after a random value posted to the relay on loopback
has come out of a connection made through the public address. To make that connection
the daemon asks the name servers that own the address's zone, directly, and connects to
the address they give, with the name still checked by TLS. It falls back to the system's
resolver only if those servers cannot be asked for some seconds.

**Why.** The proof makes whatever is read from a tunnel program's output harmless: a
wrong address fails it and is never shown. The lookup was added after the third live run
failed: the daemon had asked the system for the tunnel's name a moment before it existed,
the router answered "no such name", and went on answering that for minutes although the
tunnel worked. A zone's own servers cache nothing. And because no ordinary resolver is
asked before the name exists, the phone's first lookup, after the code is scanned, finds it.

## 031. A quick tunnel's address is not kept across restarts (2026-11-28)

**Choice.** The tunnel program lives and dies with the daemon. When it comes back with a
new address, the phone's pairing still names the old one. The daemon notices, says so in
`farloop status` and in the Mac app, and keeps logins on the computer with that reason
instead of offering them to a phone that cannot hear. Pairing again from the same computer
replaces the entry on the phone.

**Why.** Keeping the tunnel program running after the daemon exits would leave a public
address pointing at a computer where Farloop has been quit. A rendezvous service that
tells the phone the new address would be a server again. Someone who wants an address
that stays gives Farloop a tunnel that has one.

**Also.** The tunnel program runs in its own process group, under a guard (`farloop
tunnel-guard`) that stops it if the daemon is killed outright. Checked by killing the
daemon with `kill -9`: `cloudflared` was gone within two seconds.

## 032. One look for the three apps (2026-11-28)

**Choice.** A shared mark (an open ring with a dot where it opens, `docs/brand/mark.svg`),
an app icon, one set of colour tokens for light and dark, the same shapes, and the same
words for the same things. Each app uses its platform's own controls, fonts and icons.
The Mac app's menu became a panel under the menu bar icon: the state at a glance, the
paired phone, and the one setting changed often. The rest is in a menu behind a gear.

**Why.** The owner asked for a more polished and professional interface. The three apps
had been built separately and looked it: system blue on iOS, a rose theme on Android, an
unstyled window on the Mac. The accent is an indigo rather than the rose of the
repository's placeholder icon (`assets/icon.svg`, left as it is), because the primary
button on the main screen means "continue to sign in" and red reads as a warning there.

**Pictures.** The Mac app saves pictures of its own window and panel on request
(`--snapshot-dir`), because the screen cannot be captured from this session. The menu
behind the gear is a system menu and could not be pictured.

## 033. The phone apps after the redesign (2026-11-28)

**Choice.**
- Both apps follow decision 032 and show, per computer, whether it is connected and how
  it is reached. A computer reached through its tunnel that stays out of reach gets a
  warning with a way to scan a new code.
- The Android scanner is inside the app (CameraX with ZXing) instead of Google's code
  scanner from Play services.
- Each app keeps a short list of recent sign-ins on the phone: the site's host, the first
  word of the command, the computer, the result and the time. No URL, and not the whole
  command line.
- iOS asks for notification permission only once a computer reached through a relay is
  paired. A computer reached through its tunnel cannot send a push.

**Why.** The Play services scanner could not load on the emulator, cannot be styled, and
would make pairing depend on Google's services being on the phone. The whole command line
is not kept because a device-code command can contain the code itself. Asking for
notifications that can never arrive would be asking for nothing.

**Checked.** Both apps paired with a Mac's daemon through a real Cloudflare quick tunnel.
The Android app also signed in through it, showed the computer as out of reach after the
daemon restarted, and reconnected after a new code, with one entry and not two. The
Android scanner read a real pairing code through the emulator's camera.

**Not done.** Suggestions from building the apps that would change the engine and were
left for later: a kind for each pairing refusal (the apps match the words), the command's
short name next to its display line, and the pairing code's lifetime given to the phone
instead of written into each app. A phone the computer has unpaired still shows the
computer as connected when the computer is reached through a relay.

## 034. The far loop: a design taken from the name (2026-11-29)

**Choice.** All three apps are rebuilt on one idea: Farloop is a loop pulled far, and the
loop is the interface.
- A **track between two stations**, the computer and the phone, is on every screen and
  shows where the sign-in is: out and waiting, closed, ended, broken when a computer is
  out of reach, dotted before pairing. The time a request has left sits on the way back.
- **Type that stretches like the loop.** One display typeface with a width axis (Archivo,
  SIL Open Font License, shipped inside each app) goes wide for a few words and narrow
  for a long address, so the site a person is asked to sign in at is never cut.
  Everything else is the system's font, and monospace is for commands and codes only.
- **Far is pale and cool.** The background fades from a pale sky to warm paper; at night,
  from deep blue to warm black.
- **One colour, for what is live**: the lit point at the far end of the loop. Buttons are
  ink pills. Cards are lighter patches of the background, with no outlines.
- The mark is the loop pulled far with the lit point at its far end.
The drawing of every screen, with its numbers, is `docs/brand/concept/board.html`.

**Why.** The owner asked for a more modern design and for what the name could mean.
Reading on current design said two things. The dark surface with a neon accent and
monospace headings has become the default look of developer tools, so it no longer says
anything. And a small tool is better served by one idea taken from what it does than by a
mood. What Farloop does is a round trip: a sign-in leaves the computer, goes far, and
comes back to where it started. Drawing that trip also does a job at the moment that
matters: the request screen shows that approving sends something back to the computer.
The stretching type has a job too. The site's address is the one thing to check, and a
long one used to shrink or wrap.

**Rejected.** Lime on near-black: it is the look described above. A warm serif on cream:
handsome, and it reads as borrowed from Claude, whose logins Farloop often carries. A
first mark with a station at each end of the loop: it read as a safety pin.

**Replaces** the colours, mark and countdown bar of decision 032. Its structure stands:
shared tokens, each platform's own controls, a panel under the Mac's menu bar icon. The
earlier look is kept in `.git/farloop-design-v1.tar.gz` (sources and screenshots).

**Read for this.**
[Dev tools need one bold branding idea](https://hackernoon.com/dev-tools-dont-need-a-prettier-logo-they-need-one-bold-branding-idea),
[Why every SaaS looks the same in 2026](https://brainy.ink/paper/why-every-saas-looks-the-same-2026),
[Linear: a calmer interface](https://linear.app/now/behind-the-latest-design-refresh),
[Muzli: mobile UI patterns in 2026](https://muz.li/blog/whats-changing-in-mobile-app-design-ui-patterns-that-matter-in-2026/),
and Apple's and Google's notes on Liquid Glass and Material 3 Expressive.

## 035. Getting ready to be installed by other people (2026-11-29)

**Choice.**
- **A default relay is chosen when Farloop is built**, from `FARLOOP_DEFAULT_RELAY`. A
  released build then pairs with no setup. A build from source has no default.
- **The Mac app** is built for Apple silicon and Intel in one file, and has a switch in
  its menu to open at login, off until the person turns it on.
  `apps/macos/release.sh` signs it with a Developer ID, has Apple notarise it, and makes
  the disk image.
- **Releases** are built by a GitHub workflow when a version tag is pushed, into a draft
  that a person reads and publishes. Another workflow runs the tests on Linux and macOS
  and builds every app on each push.
- **The relay** deploys with Docker Compose behind Caddy, which gets the certificate.
- **The README** speaks to someone who has just arrived; building and trying it out moved
  to `docs/development.md`. `SECURITY.md` says what Farloop is trusted with, what is not
  reviewed yet, and how to report a problem.
- **A test of damaged input** (`crates/farloop-core/tests/garbage.rs`) feeds every reader
  tens of thousands of made-up URLs, callbacks, codes and relay frames.

**Why.** The owner wants to show it publicly. The default relay is not written in the
source because its address is not decided, and because someone who builds Farloop
themselves should not come to depend on a server run by somebody else without choosing it.

**Checked.** The relay answered behind Caddy over TLS on this Mac. A real
`gh auth login --web` was carried: Farloop found the code in what `gh` printed, showed it
on the terminal phone, and denying there stopped the command. The Mac app was built for
both architectures.

**Not run.** `release.sh` (no developer account yet) and both workflows (nothing is pushed).

## 036. The far loop, as built (2026-11-29)

**Done.** The Mac, iOS and Android apps all carry the design of decision 034: the same
track in its seven states, the same type rule for the sign-in site, the same background
and buttons, and the same words. Each draws the track itself, so that its edges can be
drawn and animated one by one.

**Checked.** Each app was run through pairing, a sign-in approved and one denied, a
device code, a computer out of reach and its recovery, in light and dark, against the
drawing in `docs/brand/concept`. The Mac app and both phone apps did this through a real
Cloudflare tunnel. The pictures are in `docs/screenshots`.

**Staged in the pictures.** The command names on the phone screens (`claude auth login`,
`az login`, `gh auth login --web`) come from the stand-in CLI started under those names,
and "build-box" is a second daemon on the same Mac. The requests themselves went through
the real daemon, relay and tunnel.

**Left open.** The two phone apps differ on the screen shown behind the system browser
while signing in, which the drawing does not cover. Android's Material 3 Expressive theme
is not public in the library version the app uses, so its springs were written out by
hand. Real phones, VoiceOver and TalkBack are still untried.

## 037. Motion (2026-12-01)

**Choice.** One thing in Farloop has motion of its own: the loop. Its line draws, its
point lights, it closes. Everything else only makes room: it fades and settles, quickly
and without bounce. The three apps share these names and numbers.

| Name | For | Time | Curve |
|---|---|---|---|
| `press` | a control under the finger or the pointer | 120 ms in, 220 ms out | ease-out |
| `swap` | words, a number or a colour replaced in place | 200 ms | cross-fade, ease-in-out |
| `reveal` | a block that appears, leaves or changes size inside a screen | 320 ms | no overshoot (a critically damped spring, or 0.2, 0, 0, 1) |
| `move` | one stage of a screen replacing another | leaves in 120 ms, enters in 280 ms | ease-out |
| `draw` | the loop's line | 500 ms out, 600 ms closing | ease-in-out |
| `light` | the lit point and the check | a spring of about 0.4 s, damping about 0.6 | the only overshoot |
| `breathe` | the halo while a sign-in is with the phone | 2.4 s a cycle | sine |

The rules that go with them:

1. **In and out.** What enters fades in while it rises 8 points. What leaves only fades,
   and faster. Nothing grows or shrinks by more than 4 %.
2. **No jumps.** When a block appears or goes, what is under it slides to its new place.
3. **No waiting.** Every control works while something moves. Apart from `breathe` and
   the line that waits for the computer's answer, no single move lasts longer than
   600 ms. The loop's own sequences are made of two or three such moves (out, the point,
   back): the first loop closing after pairing takes a little over a second in all.
4. **Still on arrival.** A screen, the panel or a window opens on things as they stand.
   Only what changes while it is watched moves. The two exceptions are the events
   themselves: a request arriving, and the screen that says how a sign-in ended.
5. **Numbers.** A countdown's digits roll or cross-fade in fixed-width figures, so the
   text around them does not shift.
6. **Only the loop overshoots.** Buttons, cards and screens never bounce.
7. **Nothing runs while nothing happens.** `breathe` runs only while a sign-in is out,
   the travelling dots only while one side waits for the other.
8. **Reduce Motion** (Apple's setting, Android's "Remove animations"): nothing travels,
   springs, breathes or rolls. States cross-fade in 200 ms or change at once.
9. **The system's own motion stays**: sheets, pushes, the popover, menus, the system
   browser, Android's predictive back.

**Why.** The owner asked for motion that is smooth, subtle and professional everywhere.
Motion that explains a change (where did this come from, what did that turn into) is
worth having; motion that only decorates gets tiring in a tool that is opened for ten
seconds at a time. Keeping the overshoot for the loop makes the one meaningful moment,
the loop closing, stand out. The times follow Apple's and Material's own guidance for
small surfaces (150 to 300 ms, leaving faster than entering).

**On the Mac, as built.**
- **The loop** is drawn as on the phones (each edge a path of its own, dots set one by
  one) and moves from every state to the next: a sign-in setting out, coming back,
  ending without an answer, the far end lost and found again, the first loop closing
  after pairing. Before this it was redrawn in one step.
- **A sign-in that ends while the panel is open is shown ending.** The way back draws,
  the check springs in at this Mac, and after about two seconds the loop goes back to
  rest. The panel used to go straight from "waiting" to "watching", and never showed a
  closed loop at all.
- **The panel** opens on things as they stand. A change that arrives while it is open
  moves: blocks fade in and out, what is under them slides, and the popover grows and
  shrinks with them. macOS resizes a popover in one step, so the panel animates its own
  height frame by frame and the popover follows.
- **The setting** ("When I'm away", "Always", "Never") has one pill that slides, and it
  moves on the click, before the daemon has answered.
- **The time left** is counted in the panel second by second (it used to jump every two
  seconds with the daemon's answers), and its digits roll.
- **The pairing window** moves from stage to stage: one leaves, the next settles. While
  it waits for the tunnel the loop's dots travel.
- **Buttons** answer the pointer: a faint veil under it, a little more and a 2 % give
  when pressed. A button that cannot be used yet is dimmed.

**Checked on the Mac.** The screen cannot be captured from here, so the app saved runs of
its own pictures, thirty a second (`--snapshot-dir` with `--frames`), and each
transition was read frame by frame: sixteen changes of state in the panel against a
stand-in daemon, in the dark look, the light look and with `--still` (Reduce Motion);
the pairing window through tunnel, code, paired and failed; clicks and a held press
through a test copy of the app that posts its own mouse events. Then one real run: the
real daemon, a local relay and the terminal phone, with the panel open while a sign-in
went out and came back. Three faults showed up this way and were fixed: the station
rings cut a hole through the panel, the popover changed size in one step, and the panel
shifted by a few points while it resized.

**Not checked on the Mac.** The pointer hovering over a control (it cannot be faked from
inside the app), VoiceOver, and how it feels at full frame rate on a real screen: the
pictures show every thirtieth of a second, not the display's own rhythm.

**On the phones, as built.** Each app keeps the tokens in one place (`Motion` in
`apps/ios/Farloop/Theme.swift` and in the Android app's `ui/Theme.kt`) and both READMEs
say what moves where.
- **The loop moves the same way in all three apps**: every part of it is a value of its
  own, and a change of state moves each part to its new place. The Android app used to
  cross-fade one drawing into another.
- **Screens and their stages** replace each other with `move`; blocks and rows open and
  close their room with `reveal`; words, digits and colours `swap`; buttons answer with
  `press`. Before, most of these were cuts, and a few were system defaults that
  overshot.
- **A loop that was all dots and breaks** (still connecting, then out of reach) grows the
  half that holds out of the computer's station, in all three apps. Moved like any other
  change, a loose piece of line travelled along the lower edge on the iPhone.
- **Opened from cold with a sign-in already waiting, each phone app now comes out on the
  request.** The request reaches the phone a moment after the relay does, and both apps
  showed the home screen for about a tenth of a second first. Android keeps its launch
  screen until a request is here or a computer has been in reach for 300 ms without one,
  and changes screens without motion under it. The iPhone app keeps the look of its
  launch screen over itself on the same terms, and the request's screen comes up over
  that. Neither waits longer than 1.2 s, and the link works meanwhile.
- **Each platform keeps its own hand.** The Mac's pills give by 2 % when pressed; the
  iPhone's only dim (the give shifted labels by a pixel there); Android's tighten their
  corners. With animations removed, Android changes at once and the Apple apps
  cross-fade: rule 8 allows both.

**Checked on the phones.** Each transition was recorded on the iPhone 17 Pro simulator
(iOS 26.1) and the Android 17 emulator, the frames laid side by side and read: 65
transitions on iOS, about 25 on Android, with a real relay, a real daemon and the
stand-in CLI, the real system browser on both, in light and dark, and with Reduce Motion
or "Remove animations" on. Both apps were rebuilt from the tree afterwards; Android's
lint is clean and its unit tests pass. The cold starts and the broken loop were
recorded again after the fixes above.

**Not checked on the phones.** A real iPhone or Android phone: haptics and their timing,
120 Hz, the live camera, a real push. VoiceOver and TalkBack by ear. iOS before 26.
Large text and right-to-left during a transition.

**Left for the owner to decide.**
- *The iPhone's round glass buttons.* iOS 26's "interactive" glass swells a button by
  about a third and springs back. It was taken out, because rules 1 and 6 forbid it;
  rule 9 (the system's own motion stays) could be read the other way. Putting it back is
  one line in `RoundSurface` in `Theme.swift`.
- *The pairing haptic on the iPhone* now comes when the point lights, half a second
  after the computer's answer, as the success haptic comes with the check.

## 038. The homepage (2026-12-01)

**Choice.**
- **One static page** in `site/`: plain HTML, a style sheet and one script, with no
  framework and no build step. It loads nothing from anyone else: no analytics, no font
  service, no script host.
- **The same design as the apps**: the sky-to-paper ground, ink pills, the wide display
  face, and the loop. The headline sits inside the loop, which plays a sign-in going out
  and coming back, drawn and moved by the rules of decisions 034 and 037.
- **Hosted on GitHub Pages**, published by a workflow, with the files people download
  staying on GitHub Releases. Cloudflare Pages is written up as the other free way.
- **The download buttons follow the releases.** A small script notes the newest
  published release when the site is published. Before the first release the page says
  that it is being prepared, and the button at the top leads to building from source.
- **It says what is not done**: that Farloop is a pre-release, that nobody outside has
  reviewed its security, and which tools have and have not been tried.

**Why.** The owner asked for a homepage that pitches the idea, offers downloads, looks
like the product and is cheap to host. A folder of files costs nothing to serve and
cannot go down under a front page's traffic the way a server can. The only money spent
is the domain's yearly fee. No build step means nothing to keep working. Loading nothing
from elsewhere suits a tool whose whole pitch is what it does not see, and keeps the
first view at about 85 KB. Pointing a button at a file that does not exist would be the
first thing a visitor meets, so the page checks.

**Checked.** Rendered in headless Chrome at desktop and phone widths, light and dark; the
loop's states captured in real time; the buttons tried with no release and with a
made-up one; the release script run against the repository (no release yet). The
workflow file parses.

**Not checked.** Nothing is deployed: the domain is not registered, the repository is
private and nothing is pushed, so the workflow has not run. Safari and Firefox, a real
phone, and a screen reader have not been tried. While the repository is private, every
link to GitHub on the page leads to a "not found" page for visitors.

## 039. A machine with no screen joins with a setup key (2026-12-02)

**Choice.** A server or cloud machine is paired without showing a code of its own.

- **Asked for at the desk.** On a computer that is already paired, `farloop remote add
  <name>` (in the apps: Devices, "Add a remote machine…") makes a key pair and a mailbox
  root for the new machine, and asks the phone to take it on.
- **Decided on the phone.** The question travels inside a sealed session, as a sign-in
  does, and only after the phone has proved who it is. The phone shows which computer asks
  and the machine's name. Nothing is added without a tap on **Add**. On yes, the machine
  becomes one more computer in the phone's list, marked "Added by" the computer that asked.
- **Handed over as one line.** The computer then prints a setup key, `flkey1_…`, about
  200 characters: the machine's private key, the phone's public key, the root, the relay
  and the two names, with a four-byte check that catches a key cut short. It is shown
  once. The computer that made it keeps the machine's name and public key, and nothing else.
- **Used on the machine.** `farloop join <key>` writes the same two files a pairing
  writes. So does a daemon that starts with `FARLOOP_SETUP_KEY` set and no phone paired,
  and so does the installer when it is given that variable. A machine can come up
  configured with nobody at it.

**Why.** The owner asked for "a token or something that we create through the regular
app… so that any CLI in the cloud doesn't need someone first to scan the QR code, but it
comes already configured". Trust in a computer lives on the phone, so the phone has to
agree. The line is needed at the desk, where the cloud machine is being set up, so the
computer asks on the person's behalf. And only a key that holds the whole pairing lets a
machine start configured: any step left for later would need the phone in someone's hand
when the machine boots. It is called a setup key, not a token. "Farloop never sees or
stores tokens" is about the tokens of the services people sign in to, and that sentence
has to stay true as written.

**What a key is worth.** Whoever holds it is that machine: they can put a sign-in request
on the phone under its name. That is all. A sign-in is still approved and done by the
person, on the phone, each time. A stolen key is worth what the machine's own
`identity.json` and `pairing.json` would be. It is shown once, never written to disk or
to a log by the computer that made it, and the machine can be forgotten on the phone at
any time.

**Rules that keep it narrow.**
- The question is accepted only in a session from a computer the phone is paired with.
  It cannot name a relay: the machine is reached through the asking computer's own.
- The phone refuses, and shows nothing, when the machine's key is the phone's own or one
  it already knows, when its mailboxes are ones it already has, when the name is empty,
  when a key is not 32 bytes of hex, when it already keeps 64 computers, and when the
  asking computer is its own relay behind a tunnel. Nothing known is ever replaced this way.
- A session asks one thing. A sign-in after a machine in the same session, or the other
  way round, is refused.
- The phone has five minutes to answer. Closing the window or Ctrl-C takes the question back.
- The phone adds the machine at the tap, stores it, and only then tells the computer, so
  a key is never shown for a machine the phone did not keep. If the computer then says
  anything but "added" (the question had just been taken back, or had run out, as the
  person tapped), no key exists for that machine and the phone forgets it again.
- On the phone the question is shown and queued like a sign-in request, one at a time.
  The list of recent sign-ins stays sign-ins only.
- A key is read strictly: one text per value, the check, the relay under the same rule as
  in a pairing code, and the public key computed from the private one, never taken on trust.

**On the phones, as built.** Both apps show the question on the screen a sign-in request
uses, with the same loop and the same motion: "Add {name}?", who asks, a caution ("Add it
only if you are setting it up yourself, right now."), **Add** and **Don't add**. The
results read "Added.", "Too late.", "Cancelled." and "Not added.". The list of computers
says "Added by" and the asking computer's name. Only the tap on **Add** reaches the
engine's `accept_introduction`: no launch argument and no debug hook does. Each app
stores the engine's state after the tap and again after the computer's answer. Small
differences remain: while waiting for the computer the iPhone offers **Close** and
Android **Stop waiting**, and the iPhone also names who added a machine on its detail
screen. The security-boundary files of both apps kept their behaviour: three of
Android's four and all four of the iPhone's are untouched, and Android's `Link.kt` gained
only the routing of the new event.

**Checked on the phones.** In the iOS simulator and the Android emulator, against a real
relay and two real daemons: add, then a sign-in arriving from the added machine; decline;
Ctrl-C on the computer; no answer for five minutes; restart of the app; the app closed or
in the background when asked; the tap crossing a cancel; Reduce Motion and "Remove
animations"; large text; light and dark. Not checked: real phones, a real push, a screen
reader by ear.

**Rejected.**
- *A key made on the phone.* Simpler, with no question to ask. But the line is needed on
  the computer where the machine is being set up, and moving 200 characters from a phone
  to a terminal is the awkward part of the whole thing.
- *An invitation the machine answers with a key of its own*, approved on the phone when
  the machine first connects. The private key would never leave the machine, which is
  better. But somebody has to pick up the phone each time a machine starts, the phone has
  to listen for strangers for as long as an invitation lasts, and a machine could not
  come up configured, which was the request.
- *Through the tunnel.* A computer paired through its own tunnel cannot introduce a
  machine. The machine would depend on that computer being switched on, at an address
  that changes when it restarts (decision 031). The daemon says so before the phone is
  asked anything.

**Limits.** It needs a relay. A key was one machine when this was written; decision 045
lets one key set up many. The computer that makes the key holds the machine's
private key for a moment; it is a computer the phone already trusts. Taking a machine off
the computer's list does not stop it; forgetting it on the phone does. Keys do not expire.
If the computer disappears between the tap and its answer, the phone keeps a machine
nobody has a key for, until it is forgotten by hand.

**Checked.** The rules above are tests in `farloop-core` (the key's format, the phone's
refusals) and in `crates/farloop/tests/flow.rs` (asked, agreed, joined by a second daemon
whose login then reaches the same phone and is replayed; declined; taken back; refused
through a tunnel; a damaged key changes nothing; the key and the machine's private key
are never on the first computer's disk). The real programs were run the same way on this
Mac with a local relay and the terminal phone.

## 040. The homepage presents an app; the details move one click away (2026-12-02)

**Choice.**
- **Three pages instead of one.** The first page is for someone who has never heard the
  words OAuth, relay, tunnel, daemon or callback, and uses none of them. It shows three
  pictures of how it works, four statements about why it is safe, a short part about
  servers, the downloads and a few questions. `how-it-works/` holds the technical account
  that used to be the first page. `servers/` holds the command line, the setup key and
  hosting a relay, and may be as technical as it needs to be.
- **Downloads for five systems**: Mac, Windows, Linux, iPhone, Android. The button at the
  top is for the visitor's own system. Linux has a chooser (.deb, .rpm, AppImage, and the
  processor), with the one-line install quietly below.
- **Honest states.** Before the first release every card says "Coming soon", the top
  button gives way to "See how it works", and nobody is sent to build from source. The
  Windows and Linux apps carry "Preview" until they have run on real machines.
- **Pictures of the apps are drawn**, in HTML and CSS, from the same design, with one
  setting to swap in a real screenshot. The real request screenshot names the owner's own
  Mac, which is why it is not used on the first page.
- **The site and the installer agree on what "released" means**: the release GitHub calls
  the latest. A pre-release is offered by neither.

**Why.** The owner asked: "Update the front-end site so that it doesn't contain too many
daunting details or technical details, especially for the home page", so that Farloop
looks like an app, with the command line still there for those who want it. The details
did not go away: someone deciding whether to trust this with their sign-ins needs them,
one click from the first page. The licence is not chosen, so the site names none.

**Checked.** Every page in headless Chrome at desktop and phone widths, light and dark,
with no console errors and no request to anyone else; the buttons for six kinds of
visitor, with no release and with a made-up one holding all thirteen files; the Linux
chooser; copying; the order of keyboard focus. The servers page was read against the
finished setup key and installer.

**Not checked.** Safari, Firefox, a real phone, a screen reader, and the published site:
nothing is deployed, and while the repository is private every link to GitHub leads to
"not found".

## 041. The daemon, the command and a link handler on Windows (2026-12-02)

**Status: written and compiled for Windows on a Mac. Never run on Windows.**

**Choice.** `farloop.exe` is the same daemon and command, for Windows 10 version 1809 or
later and Windows 11. `farloop-open.exe` is a second, very small program with no console
window, which Windows starts with a link when Farloop is the default browser.
Everything Unix-only sits behind three seams (`local`, `paths`, `platform`), so macOS and
Linux run the code they ran before. `docs/windows.md` is the page for a person.

- **Reaching the daemon: a named pipe**, where the other systems use a socket file
  (decision 012). Its access rule names the current account and nobody else, remote
  clients are refused, and the daemon insists on creating the name first. The daemon asks
  Windows who is at the other end of each connection and answers only its own account. A
  client checks that the pipe belongs to its own account before it sends anything,
  because pipe names are open to every account on the PC.
- **The files** (decision 018) are in `%LOCALAPPDATA%\Farloop`. The folder and each
  private file carry an access rule for the current account only, with nothing inherited.
  An administrator can still take them, as root can elsewhere.
- **Who listens on a port** (decision 013) is read from the system's table of listening
  sockets, never by connecting. Other accounts' processes are ignored, two processes on
  one port count as none, and a process is known by its PID and start time.
- **Whether someone is there**: no desktop session, a locked session, a display that is
  off, or the time since the last key or mouse move, each asked from Windows.
- **Being the default browser.** Windows does not let a program make itself the default.
  Farloop offers itself under the current account's part of the registry (no
  administrator, no file types claimed) and opens Settings at the page where the person
  chooses. It notes which browser was the default before.
- **Forwarding an ordinary link.** Only `http` and `https` links are opened. The link is
  handed to the chosen browser by the Windows shell, by that browser's registered name,
  so Farloop never builds a command line out of a link. The handler reads its own link
  as everything after a fixed marker, so nothing inside a link can add an argument.
- **Never a loop.** Farloop's own handler, the bare names `http` and `https` (which mean
  "the default" to Windows) and anything that runs `farloop-open.exe` are refused as
  places to send a link.
- **The tunnel program dies with the daemon** (decision 031) through a job object that
  ends its processes when the daemon's handle closes. No guard process is needed.
- **The daemon starts with no window**, and `farloop run` waits for its command instead
  of replacing itself, because Windows has no `exec`.

**Why.** The owner asked for a Windows app. The app needs this underneath, and every link
click passes through the handler, so the handler is not the app: it is 0.7 MB, loads no
networking code, and forwards a link that cannot be a login without asking anyone. A
named pipe with an explicit rule is the documented way to give one account a private
channel; without a rule, Windows lets everyone read. Letting the shell start the browser
is what happens for any clicked link, and it keeps a link (which can hold anything) out
of command lines written here.

**Checked, on this Mac.** It compiles and links for Windows (`x86_64-pc-windows-gnu`),
with the linter clean for that target; every test program links for Windows. The rules
that decide where a link goes, what is written to the registry, the pipe's name and
access rule, and the reading of the listener table are tests that run on any system.
After merging with the setup key, 208 tests pass on macOS.

**Not run.** Anything on Windows: fifty tests exist only there and have never executed.
A build with Microsoft's compiler, which the Windows runner uses. Whether Settings lists
Farloop on Windows 10 and 11. Whether real tools on Windows send their sign-in page
through the default browser at all. The first push runs the Windows tests in CI
(`windows-latest` was added to the test matrix).

**Known limit.** Another account on the same PC can hold the pipe's name while the
daemon is down and so keep it from starting. Nothing can be read that way; links then
open in the browser as if Farloop were not there, and the daemon says why.

## 042. The Mac app gets a window (2026-12-02)

**Choice.**
- **A main window**, "Farloop", with three tabs: **Home** (the loop, the setting for when
  the phone is asked, recent sign-ins), **Devices** (the phone, and remote machines) and
  **Settings** (default browser, open at login, the command line, how the phone connects,
  the log). Everything the long menu behind the gear did now has a place there; the gear's
  menu is `Settings…` and `Quit Farloop`. This replaces "the rest is in a menu behind a
  gear" in decision 032.
- **The panel stays the quick view** and gains `Open Farloop`.
- **First run**, in the same window, five steps: what it is, get the phone app, pair,
  become the default browser (or "Not now"), done. Someone who already paired a phone
  never sees it. Closing the window part-way resumes at the same step.
- **A Dock icon while the window is open**, and none when it is closed: with a window it
  is an app, without one it is a menu bar item. The window opens on first launch and when
  the person opens Farloop; it stays closed at login and when a link starts the app.
- **Remote machines** (decision 039) as a sheet of three steps: name, "Approve on
  {phone}." with the loop and the time left, then the two lines with `Copy`. The key is
  shortened on screen, whole in the copy, marked for clipboard managers to skip, and
  written to no log and no setting. Escape does not close the sheet while the key is on
  it. `Cancel` on the second step closes the connection, which takes the question back.
- **`Forget this phone` asks once more**, in place, before it forgets.
- **The disk image** shows the app beside a link to Applications.
- The Windows and Linux app is built from the same written spec, so that the two read as
  one product.

**Why.** The owner's words: "The goal is for Farloop to look like a real app for end
users, but also keep the CLI available." A menu bar item with a long menu reads as a
developer utility; a window with a first run, a Dock icon and a place for settings reads
as an app. Nothing changed in what the app does with links or what it asks the daemon.

**Checked.** Driven by clicks on controls found by their spoken names, against a stand-in
daemon: 107 checks over the tabs, the sheet, Settings, shortcuts, closing and reopening,
and first run. Motion recorded for 29 changes in dark, light and with Reduce Motion's
behaviour. The panel and the pairing window compared before and after: unchanged but for
`Open Farloop`. Then the sheet against the real daemon, a relay on loopback and the
terminal phone: asked, agreed on the phone, the key copied from the sheet, used by a
second daemon with `farloop join`, and a login from that "machine" carried to the phone
and back.

**Not checked.** Hover, a real pointer, VoiceOver by ear, the real default-browser change
and login item (rehearsed only), the signed disk image and how Finder shows it, an Intel
Mac, and any macOS but this one.

## 043. One app for Windows and Linux (2026-12-02)

**Status: runs for real on Linux in a container. Compiled and packaged for Windows on a
Mac, never run on Windows.**

**Choice.**
- **`apps/desktop` is one Rust program for both systems**, built with Tauri 2. Its window
  is a web view showing the app's own files: plain HTML, CSS and JavaScript, with no Node
  and no build step. It follows the same written spec as the Mac app (decision 042), tab
  for tab and word for word, with the loop drawn as on the homepage.
- **It is a thin client**, like the Mac app (decision 012): it starts the `farloop`
  daemon that ships beside it and talks to it through `farloop::client`, the one
  implementation of the local protocol. It leaves alone a daemon that already answers,
  such as one a systemd user unit runs.
- **The web view is locked three ways.** A content security policy with no inline code;
  navigation refused to every address but the app's own; and a list of 27 named commands
  outside which the page can call nothing. It never loads a remote page, and a sign-in
  page never opens in it: sign-ins happen in the system's browser on the phone, as always.
- **Secrets stay on the Rust side.** A pairing code becomes QR squares before it reaches
  the page. A setup key is shown shortened and copied from Rust; the whole key reaches
  the page only if the clipboard refuses.
- **The link handler is not the app.** On Linux it is `farloop open` through
  `packaging/linux/farloop.desktop`, set with `xdg-settings`. On Windows it is
  `farloop-open.exe` (decision 041). The app only offers the switch and shows its state.
- **Tray.** On Windows a tray icon, and closing the window keeps the app there. On Linux
  a tray icon only where the desktop shows one; without it, starting Farloop again shows
  the window, and Settings has `Quit Farloop`.
- **The program is `farloop-app`**, because `farloop` is the command.
- **On Windows the daemon's files live in `%LOCALAPPDATA%\Farloop\Data`**, one level
  below the programs. The installer and the daemon had both chosen
  `%LOCALAPPDATA%\Farloop`; joining the two pieces of work showed it.
- **Uninstalling on Windows** takes Farloop out of the list of browsers and off the PATH.
  An update does neither. The key and the pairing go only when "Delete the application
  data" is ticked.

**Why.** The owner asked for a Windows app and "perhaps Linux", looking "like a real app
for end users". One program for both is what one person can keep working. A web view
shows the existing design exactly, with its motion, and Tauri's bundler makes the
installer and the three Linux packages. Decision 012 rejected Tauri for the Mac shell
because every link click passed through that shell; here no link does, so the objection
does not apply. The Mac keeps its native app.

**Rejected.** Plain `wry` with hand-written installers: fewer dependencies, and four
kinds of package to script and keep working. A drawn interface (egui): one file with no
system libraries, and every control, the motion and the screen-reader support to redo.
Native apps for each system: best fit, and two more code bases that cannot be built on
the Mac this is written on.

**Checked.**
- *Linux, for real*, in Debian 12 containers on a display in memory, driven by keyboard:
  first run with the pairing code read back from a picture of the window; the default
  browser switched and given back, checked with `xdg-settings`; an ordinary link passed
  on; a sign-in carried to the terminal phone and back; adding a remote machine with
  nothing played, the key copied from the window and used by a second daemon; the `.deb`
  and the AppImage in clean containers, the `.rpm` in Fedora.
- *Windows, as far as a Mac can.* The app, the daemon and the link handler compile and
  link for Windows with the linter clean, and an installer holding all three was built.
  The window's content was rendered in Chrome, which is of the engine family Windows
  uses, for every screen.

**Not checked.** Anything running on Windows. A real Linux desktop (GNOME, KDE, Wayland),
the tray icon on Linux, Linux on Intel processors. The installer is not signed, so
Windows will warn about an unknown publisher.

## 044. How people get it (2026-12-02)

**Choice.** One way per kind of person, and the command comes with each.

| On | What they do | What they get |
|---|---|---|
| Mac | Open the disk image and drag Farloop to Applications. `brew install --cask farloop` does the same. | The app, with `farloop` inside it. |
| Windows | Run the installer. No administrator rights. | The app, `farloop` on the PATH, the link handler. |
| Linux desktop | Install the `.deb` or `.rpm`, or run the AppImage. | The app, `farloop` in `/usr/bin`, the link handler, a systemd user unit. |
| Server, cloud machine, container | `curl -fsSL https://farloop.dev/install.sh \| sh` | `farloop` in `~/.local/bin`, nothing else. |
| iPhone, Android | TestFlight, later the App Store; an APK, later Google Play. | The phone app. |

The installer script checks its download against the release's list of checksums and
stops if they differ, asks for no password, writes nothing outside the home directory,
and is one function called on its last line, so that a download cut short runs nothing.
Given `FARLOOP_SETUP_KEY` it also pairs the machine (decision 039).

**Why.** The owner: "I guess the best way is to install it through Homebrew or whatever,
maybe curl… the goal is not to be too dev-oriented." Homebrew and curl are how
developers install things, and both stay. But someone who is not one expects a file to
open, so each desktop gets the installer its system's users know. The curl line is kept
for the place it fits: a machine with no screen, where the setup key then needs no
second step.

**Checked.** The script in Debian and Alpine containers against a stand-in for the
release pages: the newest release found through the redirect, a wrong checksum refused, no
release answered plainly, a script cut short running nothing, and a machine paired from
the environment. The Linux packages as in decision 043. The Mac disk image holds the app
and a link to Applications.

**Not checked.** Any of it against a real release: there is none. The signed and
notarised Mac image, the Homebrew cask, the Windows installer on Windows.

## 045. One setup key for many machines (2026-12-02)

**Choice.** A setup key may be used on any number of machines. Decision 039 said one key
was one machine; this replaces that sentence and nothing else in it.

- **What the person does.** Makes one key under one name ("agent-boxes"), agrees once on
  the phone, and puts the key where the machines get it: pasted with `farloop join`, or
  as `FARLOOP_SETUP_KEY` in the image or template the machines are made from. Every
  machine made that way is paired when it starts.
- **What the phone shows.** One computer, under that name. Each request also says which
  machine asks, in the machine's own name for itself: "agent-boxes (sandbox-7f3a)".
  Forgetting the name on the phone stops all of them.
- **What makes it safe to share.** The phone now answers each session in a mailbox
  derived from that session's id. Before, every answer for a computer went to one
  mailbox, and the daemon acknowledges what it collects: two machines on one key would
  have taken each other's answers, as decision 039 said. This holds for every pairing,
  not only for keys: there is one way to reach a computer, and it is tested once.
  Sessions keep keys of their own, so a machine cannot read another's session although
  they share a key pair.
- **The words.** The apps say "Add remote machines…", "Give them a name", "Run this on
  each machine." The phone asks "Add {name}?" and says that the computer "asks to add
  machines under this name".
- The phone keeps up to 64 sessions open at once, up from 16, so that a batch of machines
  asking together does not push the oldest request out.

**Why.** The owner: "let's say you continuously run a lot of agents in their own box, you
are not going to create a new login for each of these agents. You just want to configure
the box once, and each and every instance share the same token." A key per machine is
right for a server someone looks after and wrong for boxes that are made and thrown away
by the dozen.

**What it costs.** A shared key is as exposed as the least careful machine that holds it,
and an agent that can read its box's files can read the key. What the key is worth has
not changed: it lets its holder ask the phone, under that name, and the person still
decides each time. Each machine still signs in for itself, because each tool keeps its own
session: twenty boxes that all need a sign-in are twenty requests.

**Checked.** In `farloop-core`: two sessions of one pairing answered in two mailboxes,
and an answer for one opening nothing in the other; the machine's own name shown beside
the shared one, cleaned and cut. In `flow.rs`: two daemons set up with one key, asking
at the same moment, answered in the opposite order, each tool getting its own callback
and no other. 213 tests pass on macOS.

## 046. Farloop's relay is the default (2026-12-02)

**Choice.** With nothing chosen, pairing goes through `wss://relay.farloop.dev/v1`. The
address is in the source. A person can choose a relay of their own or a tunnel from
their computer: in the app under Settings, "How the phone connects", `Change…`, and from
a terminal with `farloop set relay`. `FARLOOP_DEFAULT_RELAY` at build time still names
another default, for a fork or a test. This replaces the first point of decision 035,
where a build from source had no default.

- The apps no longer ask how the phone should reach the computer during first run. The
  choice has three options where it is offered: Farloop's relay, a tunnel, a relay of
  one's own.
- Status says whether the relay in use is the default, and the apps then call it
  "Farloop's relay" instead of showing an address.
- **No code for a relay that does not answer.** Before a pairing code is shown, the
  daemon makes one connection to the relay, with eight seconds of patience. If that
  fails it says which relay could not be reached and what else can be chosen, and shows
  no code: a phone sent to a relay that is down would wait for nothing.

**Why.** The owner: "most of the people are going to use our relay instead of hosting
one. So, the default option should be just use our relay, and in settings, you can
perhaps set a custom relay if necessary." Someone who installs an app expects pairing to
work with no decision to make. The relay learns nothing it could not learn before
(decision 008), and whoever would rather not depend on it has two ways out.

**Not done.** The relay at that address does not exist yet: the domain is not
registered and nothing is deployed. Until it is, pairing with the default ends in "Farloop's
relay cannot be reached", and a tunnel or a relay of one's own is the way to pair.
`packaging/relay` is what runs there. `docs/privacy.md` names the address and still needs
the operator's name.

**Checked.** A daemon with no settings reports Farloop's relay as the default; one with a
relay of its own does not, and goes back with `set relay default`. A relay that does not
answer gives the message and no code. The Mac app's three-way choice fits its window.

## 047. The site says "agent" (2026-12-02)

**Choice.** The first page speaks of agents where it spoke of tools: "When an agent on
your computer needs you to sign in and you are away…", "Agents on a server? Those too."
One answer still says "coding agents and command-line tools", because gcloud and gh are
tools and work the same way. The headline, "Finish CLI logins from your phone.", is
unchanged, and so are the apps, which say "tool" in two sentences of first run.

**Why.** The owner: "The website says 'tool' but perhaps 'agent' is a better marketing."
It is also the truer picture of who is stuck when nobody is at the computer.

## 048. The first page's boxes show the thing itself (2026-12-02)

**Choice.**
- **"It asks. You decide."** The four boxes with a green check each gave way to four
  exhibits, each a piece of the product instead of an icon: the question as the phone puts
  it, with its two buttons (the one dark box); a password field with nothing readable in
  it; the line between the two devices, as a sealed pipe full of cipher; and two large
  zeros, for forms filled in and buttons pressed. The words did not change. The boxes are
  two sizes, seven and five twelfths of the row, and stack on a phone.
- **"Get Farloop."** There are six boxes now: Mac, Windows, Linux, iPhone, Android, and
  the command line, which was a line of small print under the others. Each opens on a
  look at the thing itself, fading into the box: the Mac's panel hanging from a menu bar,
  a Windows window with its three buttons, the Linux app as its own desktop draws it, the
  top of each phone's screen, and a terminal. The command line's box copies the install
  line once there is a release, and says "Coming soon" before.
- **The pictures are real, with made-up names**: the Mac panel, the Linux window, both
  phones, in light and in dark, so that none shows the owner's own computer. The Windows
  one is the app's window drawn by Chrome, as before, because the app has not run on
  Windows. They are small (7 to 18 KB each), load only when the boxes come into view,
  and only for the theme in use.

**Why.** The owner found the check-mark boxes "a bit too generic, too AI screaming", and
asked for boxes that are each "a little bit more unique", with "a screenshot as a
background that fades" as one idea, and a box for the command line. A row of icons in
circles could sit on any product's page. A request with **Continue to sign in** and
**Deny** could only be this one.

**Checked.** In Chrome at desktop and phone widths, light and dark, with no release and
with a made-up one (the buttons, the Linux chooser, "Copy the install line"), with no
errors and no request to anyone else. A phone visitor still gets the phone boxes first.

**Not checked.** Safari, Firefox, a real phone. Whether browsers other than Chrome leave
the hidden theme's pictures unloaded.

## 049. Two of the four boxes are pictures now, and the fourth says what you gain (2026-12-02)

**Choice.**
- **"You approve every sign-in"** shows one request as a single object: the point that
  is live, the site's name, **Deny** and **Continue**, with two more requests under it
  for the "every". The sentence the phone asks with, and the site's name in display type,
  are gone from the picture.
- **The fourth box** no longer says "Nothing is done for you" over two large zeros. It
  says **"Passkeys and Face ID just work"**, over three drawings: a face being looked at,
  a fingerprint, a key. Its words: "The page opens in your phone's own browser, so your
  passkeys, saved passwords and Face ID or fingerprint work as usual. Farloop never
  touches it."
- The password field and the sealed pipe, the sizes of the boxes and the other words are
  as they were (048).

**Why.** The owner liked the layout and found these two boxes "a little bit confusing
with the text" and "hard to read", and asked for "less text in the illustration and
something more design and descriptive". Both pictures were made of words: in one the
largest thing in the box was "claude.ai", larger than the box's own heading, and in the
other two zeros had to be decoded. A picture that is an object, with the heading as the
largest words in the box, is what the two boxes the owner liked already were. The owner
also doubted that "Nothing is done for you" is "a good marketing pitch". It is the same
fact from the wrong side: Farloop does not sign in for you, which is why the sign-in is
the one your phone already makes easy. The rule itself, that no consent screen is ever
automated, keeps its sentence in the box, and the page that goes into detail says it in
full.

**Checked.** The claim is the one the download boxes and the README already made. The
phone apps open the system's auth browser with its ordinary session, not a private one
(`prefersEphemeralWebBrowserSession` is set only by a debug argument). In Chrome at 1280,
900, 390, 360 and 320 wide, light and dark.

**Not checked.** A passkey on a real phone: the apps have run in the simulator and the
emulator only. Safari, Firefox.

## 050. The site moves a little (2026-12-02)

**Choice.**
- **A sky behind the first screen.** The loop's own shape is echoed outwards in rings of
  small dots, as far as the first screen goes. A slow swell travels out through the rings.
  The dots near the pointer come forward, lean aside a little and turn green, and let go
  slowly. The dots fade as they near any words, so nothing is ever written over them.
- **Parts arrive.** A part of a section that is scrolled to comes in with a short rise
  and a fade, once, its neighbours a moment after it. What is on screen when the page
  opens does not move.
- **Small things live**: the point of the waiting request, a hush that runs along the
  password's dots, the cipher travelling through the pipe towards the phone, the line
  that looks over the face, the caret in the drawn field, and the pictures in the
  download boxes, which come a little closer under the pointer.
- **None of it with Reduce Motion**: the sky stands still and ignores the pointer, and
  nothing arrives, travels or blinks. The sky is not drawn on a phone, where the loop is
  the small one under the headline and its echo would be specks between the words. It is
  not drawn while it is out of sight either, or in a tab that is not shown.

**Why.** The owner asked for "subtle animation. Very subtle, it should not disturb", for
"all sections", and for the first screen "an animated background that comes and fits
nicely with the design", "interactive a little bit when you move the cursor". The
background is made of what the page already has, the loop and its dotted way back, so it
reads as the same drawing carried further and not as a decoration laid over it. Green is
kept for what is live (034), and under the pointer is where the visitor is. Everything
else is slow or small on purpose: the swell takes eleven seconds from one ring's turn to
its next, the cipher a minute to pass.

**Checked.** In Chrome: the first screen at 1280 and 1680 wide, light and dark, with a
pointer and without; at 1920 by 1100 at twice the density the sky draws about
2,850 dots and holds 60 pictures a second with the pointer moving. With Reduce Motion.
All three pages whole, with nothing left hidden and no errors. A page opened without
scripting shows everything, since only the script hides a part before it arrives.

**Not checked.** Safari, Firefox, a real phone, a slow computer. How it feels under a
real hand: the pointer in these checks was a made-up one.

## 051. The servers page is a guide: one path, then what is around it (2026-12-02)

**Choice.** `site/servers/` keeps every fact it had and is laid out again.
- **One path first**: "Set up your machines", six stations down a dotted line. Each is one
  action and says where it happens, in a small label: on your computer (plain), on your
  phone (green), on the machine (the terminal's own dark). The last station is lit: the
  sign-in comes to your phone. That is the page's check that it worked.
- **Two ways to do one step are tabs inside that step**: "In the app" or "In a terminal"
  to add the machines, "By hand" or "From an image or a script" to give a machine the key.
  Without scripting they follow each other under their names.
- **A caution sits where it applies**: the one about machines that other people use is in
  the step where the key is typed, and the one that the key works like a password opens
  the chapter on the key.
- **Then what is around the path**, each its own chapter: the setup key (four short
  facts), running agents (one recipe per need, each with a line to copy; keeping Farloop
  running after a restart moved here from "install"), the install line (what it does, as
  a short list), other ways to connect, and the commands.
- **The two procedures most readers never need are folded**: pairing a machine by itself
  through a tunnel, and hosting a relay. A link that names one, `#tunnel` or `#relay`,
  opens it.
- **The commands are a table**, what to type at the left and what it does at the right,
  in three groups: sign-ins, machines with no screen, pairing and settings.
- **A list of the page's chapters stays in sight** at the left, drawn as the loop's dotted
  way with the lit point on the chapter being read. On a narrow screen it is a row of
  names above the chapters.

**Why.** The owner asked for the page to be "more readable and organised", and to look at
how others do it first. The page had been six equal sections, each a column of
paragraphs and terminals, with the path, its alternatives, its cautions and the reference
in one stream, and with the install line first although the app hands it over in step
three. What the pages that were read have in common: the main path comes first and
alternatives after it or in tabs (Tailscale's Linux install, uv's installation page,
ngrok's first page); steps are numbered with one action each (Cloudflare's tunnel guide,
Tailscale's page on auth keys, which is the nearest thing to a setup key); cautions sit
beside the step they concern; the page ends on a check; and a list of the page stays
beside it. Two guides say why: Diátaxis asks a how-to for "action and only action", and
Mintlify's notes on kinds of pages warn that one page that explains, teaches and lists
options at once serves none of them, and to "skip context that does not affect the
steps". The reference stayed on this page all the same, because it is short and the
steps name its commands; it went to the end, behind the list. The picture of each place
as a colour is this page's own: its difficulty is that one task happens on three devices.

**Checked.** In Chrome at 1440, 1280 and 390 wide, light and dark: the path, both pairs
of tabs (by click, and by the arrow keys' code path), the list following the page, a
folded part opened by its link, the commands as two columns and as one, and the page
with scripting off. No errors and no request to anyone else.

**Not checked.** Safari, Firefox, a real phone, a screen reader on the tabs. `:has()`
sets one spacing and the copy buttons' room; a browser without it shows slightly more
space under the headline.

## 052. The launch film is a page with one clock (2026-12-07)

**Choice.** A thirty-second film for the launch, in `docs/launch/video/` (a folder the
repository leaves out, like the rest of `docs/launch/`).
- **It is a web page, and every moving thing in it depends only on the film's time.**
  The page plays it in a browser with its sound; a tool asks the same page for one exact
  moment after another in headless Chrome and encodes the frames with ffmpeg. The file
  does not depend on how fast the computer is, and a change to the page is a change to
  the film.
- **It is drawn, in the look of the apps and the site.** The terminal, the pairing
  window, the phone's screens and the loop between them, with the computer called
  `studio-mac`. No stock footage and no real screenshot.
- **The story is the loop's own.** An agent stops at a sign-in and the page opens on a
  computer nobody is at; the phone comes to the computer once to scan a code and the
  loop stretches as it leaves; a sign-in travels out along the line, is approved and
  signed on the phone, and the result comes back along the dotted way.
- **The words are the site's and the apps'.** What it says Farloop never sees is the
  phone app's own sentence: your password, and the tokens the tool receives.
- **The voice is synthetic and made on this computer** (Kokoro, an open model). Two
  voices are kept, a woman's and a man's. A quiet bed and six small cues are made from
  sine waves by the same tool, so nothing is borrowed.
- **The code in the pairing window is not a code.** It has the look of one and nothing
  reads it. The site's sign-in page is a plain stand-in, not a copy of a real one.

**Why.** The owner asked for a short trailer that shows pairing and then what happens
when a CLI starts a login, as a page they could record, with a voice. A page that only
plays in real time has to be recorded by hand, drops frames on a busy computer, and
cannot easily carry its sound into a screen recording on a Mac. A page with one clock
gives the same film every time and lets the picture be checked moment by moment.
Drawing it keeps the owner's computer name out of it (the real screenshots show it) and
keeps the film in the product's own shapes, which is what the owner has liked on the
site. The owner offered stock footage of a hand holding a phone as one way to do it;
that was left out of this version, because a filmed hand beside these drawings reads as
two films, and following a phone's screen through a moving shot is where such a film
looks cheap. It can be added as one shot later if the owner wants a person in it.

**Checked.** Every moment of the film as pictures, a few to a second around each
change, at the size it is made. Both voices by machine transcription of the finished
mixes: every word comes out as written, "Farloop" and "CLI" included. Loudness of the
main mix: about -14 LUFS with the peak at -1.5 dBFS. The finished file itself: 3840 by
2160, 60 frames a second, exactly 30 seconds, and frames pulled back out of it look like
the page. The first encode showed the slow background gradient in bands, so the page now
paints its background with a little fixed noise; the bands are gone in the second.

**The thumbnail is its own drawing (added 2026-12-07).** The first thumbnail was a
moment of the film with the tagline on it. The owner said it was not eye-catching and
that its words could not be read from afar, which was true: a film frame is composed for
a full screen and a thumbnail is seen a few centimetres wide. `thumbnail.html` has five
words ("CLI logins from your phone."), the phone with the request on it, one terminal
line and the green point, each as large as the frame takes, on three grounds (green,
paper, dark). Checked at 336 and 168 pixels wide, on white and on dark: the words and
the site's name on the phone read at both sizes; the old one's did not.

**Not checked.** Nobody has listened to it: the tool that made it cannot hear. How the
voice, the bed and the cues sound is for the owner's ears. The film claims what the
site claims and no more; what the site has not checked on a real phone (a passkey with
Face ID) is not checked here either.

## 053. The site is served from Cloudflare (2026-12-09)

**Choice.** `farloop.dev` is registered at Cloudflare, and the site is served from there.
This replaces the hosting point of decision 038 (GitHub Pages); everything else in 038
stands.
- **The `site` folder as it is, with no code in front of it** (`packaging/site/wrangler.jsonc`,
  published by `scripts/site-deploy.sh`). It answers at `farloop.dev` and nowhere else;
  `www.farloop.dev` is a second, tiny piece that only redirects.
- **Cloudflare may not change the pages.** `site/_headers` sends `no-transform` with every
  file. By default Cloudflare adds its analytics script to pages it serves; the site says
  it loads nothing from anyone else, and that has to stay true.
- **`install.sh` is sent as plain text**, so a browser shows it to whoever wants to read
  it before running it.
- **The workflow publishes to Cloudflare too**, when it is given a token. Until then the
  site is published from a computer that is signed in.

**Why.** The owner registered the domain at Cloudflare and asked for the site to be put
on it. With the DNS there, naming the domain in one file makes the record and the
certificate; GitHub Pages would have needed eight records set by hand, and a public
repository, which this one is not yet. Publishing from a computer needs nothing pushed.
Files with no code in front are not counted against any limit, so a busy day cannot
take the site down, which was the reason for a folder of files in the first place.

**Checked.** Published on 2026-12-09. Every file fetched back and compared with the one
on disk: all 29 the same. The three pages and the not-found page opened in headless
Chrome at 1440 and 390 wide: no errors, and every request went to `farloop.dev`. A path
that is no file answers 404 with the site's own page; `/how-it-works` goes to
`/how-it-works/`; `www` goes to the same path on `farloop.dev`; `_headers` itself is not
served. The deploy script run from start to finish.

**Not checked, not done.**
- From outside Europe. Cloudflare's own notes say `no-transform` stops the analytics
  script; this was only seen from France, where it may not be added in any case.
- `http://farloop.dev/install.sh` was answered over plain HTTP on the first day. The
  owner then turned on Always Use HTTPS in the domain's settings (the sign-in used here
  may not touch them); checked after that: plain HTTP answers 301 to the HTTPS address.
- The workflow has not run: nothing is pushed and the two secrets are not set.
- The site still says what decision 038 said it would: nothing can be downloaded yet,
  and every link to GitHub leads to "not found" while the repository is private.
- The relay at `relay.farloop.dev` (decision 046) is still not there: see decision 054.

## 054. The relay runs on Fly.io (2026-12-09)

**Choice.** The relay behind `relay.farloop.dev` (decision 046) is the image of
`packaging/relay` on Fly.io, on the owner's say. The server with Docker Compose and Caddy
stays in `packaging/relay/README.md` as the other way to run one.
- **One machine, never stopped** (`packaging/relay/fly.toml`): the smallest size, in
  Paris, published with `--ha=false`. The mailboxes are in memory, so a second machine
  would hold half of them, and a machine that stops loses the sign-ins under way.
- **A 1 GB disk at `/data`** for the push registrations.
- **Fly builds the image from the Dockerfile.** `scripts/relay-deploy.sh` sends this
  checkout and Fly builds it; nothing is built here and no image is uploaded from here.
  `.github/workflows/relay.yml` does the same when the relay's code changes on `main`
  and at each release, once the repository has a deploy token. Not at every change of
  `Cargo.lock`: each publish restarts the relay.
- **The container starts as root to give `/data` to the relay's user, then becomes that
  user** (`packaging/relay/start.sh`). A Fly disk arrives owned by root, and the relay
  does not report a state file it cannot write: the registrations would be lost at each
  restart with no sign of it. This changes the image for everybody, Docker Compose
  included; started with `--user`, it does as before.

**Why.** It was the cheapest thing found that is always on, and there is no server to
keep patched. Fly's price page on 2026-12-09: 2.19 dollars for 30 days for this size in
its cheapest regions (European ones cost a little more), 0.15 dollars a month for each GB
of disk, shared IPv4 and IPv6 addresses and the certificate at no charge. A personal
account with a card gets 5 dollars of use each month before anything is billed, which
covers this; past 5 dollars in a month, the whole month is billed. The other way
considered was a rented server at about 6 euros a month. Phones and computers ping every
20 to 25 seconds, so a proxy that closes quiet connections does not close these.

**Checked.** The image built on this Mac and started three ways: with a new Docker
volume, with a volume owned by root as on Fly, and with `--user relay`. Each time
`/healthz` answered `ok`, the relay ran as `relay`, `/data` was its own and writable, and
an interrupt stopped it at once with code 0. The image is 7 MB.

Published on 2026-12-09 with the script, as the app `farloop-relay`. One machine in
Paris, started, its health check passing; a 1 GB disk attached. On the machine, `/data`
belongs to `relay` and the relay runs as `relay`. At `farloop-relay.fly.dev`: `/healthz`
answers `ok` over IPv4 and IPv6, plain HTTP answers 301 to HTTPS, and a WebSocket upgrade
on `/v1` answers 101.

Then at its own name, once the DNS record was there (a CNAME to the name `fly certs
setup` gives, not proxied; added by hand, because the Cloudflare sign-in used here may not
change DNS): Fly issued the certificate, and `https://relay.farloop.dev/healthz` answers
`ok`. Two clients connected to `wss://relay.farloop.dev/v1`: one subscribed to a mailbox,
the other posted to it, and the same bytes arrived. Both then stayed silent for 75
seconds, longer than the apps ever do, and a second message still went through on the
same connections.

**Not checked, not done.**
- No real phone has been paired through this relay. A terminal phone has (2026-12-09,
  decision 057): it paired in about a second, and a stand-in sign-in went out and came
  back through `relay.farloop.dev`.
- Whether the 5 dollars of free use apply to the account it is on is not known. Without
  them it is about 2.50 to 2.70 dollars a month.
- Push through Fly: the keys would be Fly secrets written to files; not set up, and
  whether the relay's user may read such files is not known.
- The workflow first ran without the token: it warned and published nothing, as it
  should. The token is now a secret of the repository (a deploy token for this one app,
  good for a year), and the workflow, started by hand, then deployed the relay: it
  answered at `relay.farloop.dev` afterwards. A deploy started by a change to the
  relay's code has not happened yet.
- `fly auth login` refuses to run without a terminal; here it was given one with
  `script`. Run that way, the Fly tool also upgraded itself through Homebrew (0.4.80 to
  0.5.28) before signing in.

## 055. The code lives under the project's name (2026-12-09)

**Choice.** The repository is `github.com/farloop/farloop`: in an organisation named after
the project, and not under a person's account.
- **Commits are made as `Farloop <noreply@farloop.dev>`, with times in UTC.** The history
  starts with one commit that holds the work up to this day.
- **Releases are made by the workflow**, so they carry no person's name either.
- **The site, the installer, the Homebrew cask and `scripts/site-release.mjs` point at
  that address.**
- **Pictures show made-up computers**, `studio-mac` and `build-box`. The design board was
  drawn again from its page with those names. Sixteen pictures of the phone apps showed
  the name of a real computer: they were taken again from real runs. A daemon on a Mac
  goes by the Mac's own name and has no setting for another, so the name was replaced in
  the pairing code before the phone read it; the phone shows a computer under the name
  its code gave.

**Why.** The owner wants the project to stand under its own name. An organisation also
keeps the address the same if the work changes hands or more people join, and it is
where a project's settings and secrets belong. A second personal account was the other
way considered; GitHub's terms allow one free account for each person.

**Checked.** No file that git would publish holds a person's name or address, a
computer's real name, or the address of the earlier private repository (searched as
text). Every picture that would be published was read with the Mac's text recognition:
none shows the old computer name. The four board pictures were compared with the ones
they replace: same drawing, new name. The site was published again and every page
fetched back: all 29 files as on disk, none with the earlier address.

The organisation was made in the browser (GitHub gives no command for it), the
repository in it is private, and the first push shows `Farloop` as its author, linked to
no account. The sixteen new pictures, seven of the iPhone app and nine of the Android
app, come from a simulator and an emulator paired with both computers: `studio-mac`
through its tunnel and `build-box` through a relay on the same machine. The sign-ins
listed as done in them ran to the end; the requests shown waiting were denied or
cancelled afterwards. All 38 pictures in `docs/screenshots` were then read again: none
names a real computer or a person.

The first push ran every workflow. All jobs passed but the tests on Windows, their first
run on a real Windows: two tests were wrong about the product. One still expected the
data folder's earlier name. The other opened a second connection to the daemon's pipe
without taking the first, and a pipe has one free instance until the daemon takes a
client. Both are corrected, and both passed on the next run. That run then reached,
for the first time, the tests that start the real `farloop.exe`, and two of them never
finished: decision 056.

**Not checked, not done.**
- The organisation's picture has to be set in the browser: GitHub gives no command for
  it.
- There was no licence file then. Decision 057 chose one.
- `SECURITY.md` asks for reports through the repository's Security tab. GitHub turns
  private reporting on for public repositories only: it is on since decision 057.
- The repository was private then. Decision 057 made it public.

## 056. On Windows the daemon is not handed its command's output (2026-12-09)

**Choice.** Before a command starts the daemon on Windows, it marks its own input,
output and error handles as not to be handed on. The daemon gets empty ones of its own,
as before.
- **Every CI job ends after twenty minutes**, whatever it is doing.
- **The Linux test that looks for its own listening socket asks again** when the answer
  is "nobody", for up to a fifth of a second.
- **The Windows test of the pairing code starts a relay of its own.** It named a relay
  that does not exist and expected a code all the same.
- **The Windows test of a job counts only `ping` as what the shell started.**

**Why.** Windows gives a new program every handle of the one that starts it that is
marked for handing on, and the handles a program was itself started with are marked. So
the daemon held the output of the command that started it. Whatever reads a command's
output until it ends, a script, an agent or a test, then waited for the daemon to end:
for ever. The first command anyone runs is the one that starts the daemon, so this is
what a person on Windows would have met first.

It was found by the tests that start the real `farloop.exe`, the first time they ran on
a real Windows: two never finished, and the job was stopped by hand after forty minutes.
Without a limit a job may run for six hours, and a private repository has a small
allowance. Hence the twenty minutes; the slowest job takes about ten.

Programs the command starts afterwards with its own input and output still get them:
Rust makes each a copy marked for handing on (read in the standard library's source for
the compiler in use, 1.100.1).

The Linux test failed once on the same run. The rule it met is right and is not
changed: two processes that hold one listening socket are nobody's login. But the tests
run side by side in one process, and another test was starting a program at that
instant. Until a new program replaces the copy of its parent that it begins as, that
copy holds the parent's sockets. Only the test asks again; the daemon does not.

The pairing test was the third Windows-only test that was wrong about the product, after
the two in decision 055. A code is shown only once the relay has answered: with a relay
that cannot be reached, the command says so and shows nothing. The test now runs a
relay in its own process, as the other tests in that file do.

The job test failed once and passed when run again with nothing changed. It lets go of
a job and expects the program a shell in that job started to end; on the failed run that
program was still running five seconds later. Why is not established. The test took
the first program Windows lists with the shell as its parent. Windows records only the
parent's number and gives the numbers of ended programs to new ones, so the first one
listed may have been a program the shell never started. The test now asks for the name
as well. If it fails again, the cause is elsewhere.

**Checked.** The changes compile for Windows and pass the linter there (cross-compiled;
nothing for Windows can run on this Mac). Every test passes on the Mac.
- On a real Windows, with the change: all eleven tests in
  `crates/farloop/tests/windows.rs` ran to the end, for the first time. The test that
  runs a command which starts the daemon, and reads its output to the end, passed. So
  did the Linux test, on Linux.
- On the Mac, both rounds of the pairing test by hand against a relay on the same
  machine, with the output in a pipe: the code as text, then the drawing with its
  colour codes and blocks, each within a second.

- On the run after those two tests were changed, every job passed, the tests on Windows
  for the first time: 81 in the library, 47 of the flow, and all eleven that start the
  real `farloop.exe`, the pairing test among them. The job test passed too, which says
  little: it passed most of the time before.

**Not checked.**
- Why the job test failed that once. One pass does not show that the name was the cause.
- Other handles that a parent marked for handing on still reach the daemon. Leaving
  them out needs a list of handles given to Windows when the daemon is started, which
  Rust's standard library does not offer in a stable release.

## 057. MIT, a public repository, and a first release without the signed parts (2026-12-09)

**Choice.**
- **The licence is MIT**, in the name of "Farloop contributors". The file is `LICENSE`;
  the Rust manifests and the desktop packages name it, and so do the README and the
  site's footer.
- **The repository is public.**
- **Release 0.1.0 holds what needs no signing key**: the `farloop` command for macOS and
  Linux, the Linux app's packages and the Windows installer. The Mac app and the phone
  apps are not in it. The README, the site and the release's text say so.
- **An unsigned Mac app is built by the release workflow and left out of the release.**
- **The release workflow tries the Windows installer** before it is offered: it installs
  it without questions, runs the command it installed, and removes it
  (`apps/desktop/tests/windows/installer.ps1`).
- **A release is published by a workflow**, `publish.yml`, started by hand with the tag
  once the draft has been read. The release's text is a file in the repository,
  `docs/releases/<tag>.md`, and a tag without that file gets no draft.
- **The history was made again once, before the repository became public.** A guide
  named a host that is not the project's, and the made-up person in some tests and in
  one drawing was given another name. Six commits, the same content otherwise.

**Why.** The owner chose the licence, the publication and the release.

MIT is short and well known, and lets anyone reuse the code as long as the notice stays.
"Farloop contributors" because the project stands under its own name (decision 055). The
typeface keeps its own licence.

A tool that carries sign-ins has to be readable by the people who decide whether to trust
it, and the site already pointed at the repository.

The signed parts wait because each needs something that does not exist yet. Signing the
Mac app and offering the iPhone app both need an Apple developer account. The Android
app needs a release key, which then has to be kept safe for every later version: that is
the owner's to make. macOS refuses to open an unsigned app that was downloaded, so
offering one would teach people to switch that protection off; whoever can do that can
also run `apps/macos/build.sh`.

The installer had never run anywhere, and a broken installer is the first thing a person
on Windows would meet. A build server cannot click through it, but the silent install
copies the same files and runs the same hooks.

Decision 055 says releases are made by the workflow. Whether GitHub then names the person
who presses the button on a draft was not established, so no person presses it: the
workflow publishes. The text of a release in the repository is read and corrected like
everything else there, and is the same text whoever starts the workflow.

**Checked.**
- Every commit of the new history was searched, text and binary files alike, for a
  person's name or address, a real computer's name, the names of the owner's other
  projects, home folders, keys and tokens: nothing. The six commits differ from the six
  they replace in seven files and nothing else.
- Every tracked picture was read with the Mac's text recognition. The one drawing that
  changed differs from the picture it replaces in the name's line and nowhere else.
- The tests of the core library pass with the new name.

- The release workflow ran for the first time and found one fault of its own: the Mac
  job's files arrived inside folders and the checksum step met a folder, so no draft was
  made. The job now gathers what it releases in one place, and the tag `v0.1.0` was
  moved to that commit before anything was published.
- The draft held eleven files. All ten checksums in `SHA256SUMS` match the files.
- **Windows:** the workflow installed the installer on a real Windows, ran
  `farloop 0.1.0` from where it was installed, started and stopped a daemon, and removed
  it again, on both runs.
- **Linux**, with the release's own files in clean containers on an ARM machine:
  `install.sh` in Debian and in Alpine (against a stand-in for the release pages, with
  the release's `SHA256SUMS`), a daemon started and stopped by the installed command, the
  `.deb` in Debian 12, the `.rpm` in Fedora. From the first build also the AppImage,
  unpacked, and the x86_64 command under emulation.
- **macOS:** the command holds both architectures, is signed ad hoc, and runs. After the
  release was published, the real line, `curl … https://farloop.dev/install.sh | sh`, on
  a Mac: it fetched the file from the release, the checksum matched, and the installed
  command started and stopped a daemon. The installed file is the draft's, byte for byte.
- **The release** is published by the workflow and carries the workflow's name alone, as
  author and as uploader of every file. Read without signing in.
- **The repository as a stranger sees it:** MIT, owned by the organisation, its commits
  by "Farloop" and linked to no account, no members listed. The logs of every workflow
  run were searched before the repository became public: they name nobody.
- **The site** was published again: its release file names 0.1.0, all eleven links
  answer, a visitor on Windows gets the installer, one on Linux the packages, and the Mac
  and Android cards say "Coming soon".
- **The relay:** a terminal phone paired through `relay.farloop.dev` and a stand-in
  sign-in ran to the end through it.
- Private reporting of security problems, secret scanning and push protection are on.

**Not checked, and known.**
- No real phone, still. The phone apps are not in the release, so this is true for
  everyone until they build one.
- Nobody has used the Windows installer by hand, or the Linux packages on a real desktop.
- `farloop status | head -2` ends with a Rust panic about a broken pipe when the reader
  stops early. Seen once, in Alpine. Harmless, and ugly: to be corrected.
- GitHub's Mac build machines were not given to this repository for about an hour, three
  times in a row, while its status page said all was well. A release depends on them.
