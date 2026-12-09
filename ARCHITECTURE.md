# Farloop architecture

**Status: approved by the project owner on 2026-11-28**, with Rust and native phone apps.
The evidence behind it is in [spikes/README.md](spikes/README.md), and each choice is
recorded in [DECISIONS.md](DECISIONS.md). The build order at the end says how far the code is.

## What the spikes settled

- On macOS, only the default http/https handler sees every CLI's login URL. Codex opens the
  browser in-process and ignores both `open` on `PATH` and `BROWSER`.
- The CLI waiting for a login can be found from the redirect port: the process listening on
  it is the CLI.
- Anthropic lets a different device finish a Claude Code sign-in, and Claude Code accepts
  the callback replayed from another local process.
- A phone app can capture a redirect to `http://localhost:PORT` by listening on its own
  loopback while the system auth browser is open. This works in the iOS simulator and the
  Android emulator. Real phones are still untested (tests C and D).
- Claude Code and Codex do not open a login page when a token expires. They print an error
  and stop. Something has to start the login.

## Parts

```
on the computer                                             on the phone
CLI ──authorize URL──▶ farloop ══sealed══▶ relay ══sealed══▶ app ──▶ system auth browser
CLI ◀──callback, replayed── farloop ◀══sealed══ relay ◀══sealed══ app ◀── localhost redirect
```

| Part | What it does |
|---|---|
| `farloop` daemon and CLI | One binary. Classifies URLs, tracks login attempts, decides computer or phone, talks to the relay, checks and replays callbacks. Also the explicit command for agents. |
| macOS menu bar app | A small native shell around the daemon: registers as the http/https handler, forwards ordinary links to the real browser, shows pairing and status. |
| Windows and Linux app (`apps/desktop`) | The same thin shell for the other two desktops: one Rust program whose window is a locked-down web view over the app's own files. It starts the daemon, shows pairing, status, devices and settings, and offers the default-browser switch. No link passes through it. Runs on Linux; compiled, never run on Windows. |
| `farloop-open.exe` (Windows) | What the Mac app is to links, as a program with no window: Windows starts it with each clicked link, it asks the daemon about a possible login for at most 0.3 seconds, and hands every other link to the real browser. Compiled, never run on Windows. |
| Phone app (iOS, Android) | Receives a request, shows what is asking, opens the system auth browser, captures the localhost redirect, sends it back. |
| Relay | Stores sealed messages for a few minutes under random mailbox IDs and sends a push with no content. It runs on a server, or inside the daemon behind a tunnel (see "The computer as its own relay"). |

## One login, end to end

1. A CLI starts a login and opens its authorize URL. The URL reaches the daemon through the
   handler app, through `BROWSER`, or through `farloop open <url>`.
2. The daemon applies the interception rule below. If the URL fails it, the URL goes to the
   local browser unchanged, which is what happens today without Farloop.
3. The daemon records the attempt in memory: redirect host, port and path, `state`, and
   the listening process.
4. It decides who signs in:
   - screen locked, display asleep or no desktop session: the phone;
   - keyboard or mouse used in the last minute: the local browser;
   - in between: both, and the first to finish wins.
5. For the phone, it asks the relay to send a push and opens an encrypted session.
6. The user opens the notification. The app shows the computer's name, the CLI's command
   and the sign-in host, with **Sign in** and **Deny**.
7. On **Sign in** the app listens on the redirect port on its own loopback and opens the
   authorize URL in the system auth browser. The user signs in there.
8. The browser's last redirect hits the app's listener. The app answers with a redirect to
   `farloop://done`, which closes the browser sheet, and sends the callback URL back.
9. The daemon applies the replay rule below, sends one request to the CLI's listener and
   reports the outcome to the phone.

The PKCE verifier stays inside the CLI throughout. Farloop moves the two URLs and nothing else.

## The security boundary

These two rules are the part that gets the heaviest tests. They live in one library that
the computer and both phone apps share. The library parses URLs itself, strictly, and
refuses anything a browser might read differently instead of normalising it.

**A URL is offered to the phone only if all of this holds.**

1. It is an `https` URL with no user name or password in it.
2. Its query has exactly one `redirect_uri`, exactly one non-empty `state`, and
   `response_type=code`. Flows that return tokens in the URL, or post the code in a form
   (`az login`), are never intercepted.
3. `redirect_uri` is `http://` on exactly `localhost`, `127.0.0.1` or `[::1]`, with an
   explicit port of 1024 or above, and no query or fragment of its own.
4. A process owned by the current user is listening on that port on loopback right now.
   This is read from the OS. The port is never probed by connecting, because some CLIs serve
   exactly one connection.
5. A phone is paired, and the presence decision in step 4 of the flow chose it.

Rule 4 means a link in a web page or an email cannot produce a phone prompt: an
attacker needs a listening local process, and whoever has that already has the user's files.

**A callback is replayed only if all of this holds.**

1. It arrived in the encrypted session of the attempt it names, from the phone that
   attempt was sent to.
2. The attempt is open: not finished, not expired and never replayed. It is marked used
   before the request goes out, so a crash cannot cause a second replay.
3. The URL is `http` with the same host, port and path as the attempt's `redirect_uri`, no
   user name, no fragment, printable ASCII only.
4. It has exactly one `state`, equal to the attempt's, and a `code` or an `error`.
5. The process listening on the port is the one recorded when the attempt started (same
   PID and start time).

Then the daemon sends one `GET` to the loopback address the listener is bound to, and
follows a redirect only to that same port (Codex needs its `/success` page fetched). It
never retries. A wrong-`state` callback ends a Claude Code login, so one must never reach
the listener.

**On the phone.** The app accepts requests only from a paired computer, re-derives the
port and path from the URL with the same library, binds loopback only, and listens only
while the browser sheet is open. A request counts only with the right path and `state`.
If the port is already taken on the phone, the app stops and says so.

**What stays out.** Farloop never loads a sign-in page itself, never fills or taps
anything, and writes no URL, code or `state` to disk or to a log. Logs hold the sign-in
host, the time and the outcome.

## Pairing and encryption

- **Pairing.** The computer shows a QR code (in the menu bar window, or drawn in the
  terminal on a headless machine). It carries the relay address, the computer's public key
  and a one-time secret valid for two minutes. The phone scans it and both sides store the
  other's public key.
- **Sessions.** Every login attempt runs its own Noise handshake between the two stored
  keys (`KK` pattern; pairing uses `IKpsk1` with the QR code's secret). Each side proves
  who it is, and keys are fresh per attempt, so a key stolen later does not open old
  traffic. The authorize URL travels only after the handshake.
- **What the relay can see.** Random mailbox IDs, message sizes padded to a fixed step,
  timing, IP addresses and the phone's push token. It holds no accounts and no device names.
  Messages expire after ten minutes.
- **Push.** The notification carries no content. The app fetches and decrypts the request
  after the user opens it, so no notification extension holds keys.
- **Keys at rest.** On the computer, files only the user can read (see decision 018 for
  why not the Keychain yet). On the phones, Keychain on iOS and a Keystore-wrapped file on Android.

## Machines with no screen

Added on 2026-12-02, at the owner's request for a key that sets up a cloud machine.

```
paired computer ══sealed session══▶ phone: "add build-box?"     the person taps Add
paired computer ──setup key, shown once──▶ (pasted by the person) ──▶ the machine: farloop join
the machine ══its own sealed sessions══▶ same relay ══▶ phone
```

- **Who makes what.** The paired computer makes the machine's key pair and the root its
  mailboxes derive from, and sends the public key, the root and a name to the phone in an
  `introduce` message. The phone stores them only after the person agrees, as one more
  computer, reached through the asking computer's relay.
- **The setup key** is the pairing in one line (`flkey1_…`): the machine's private key,
  the phone's public key, the root, the relay, two names and a check. `farloop join`, or
  `FARLOOP_SETUP_KEY` in the environment of the installer or of a starting daemon, turns
  it into the same two files a pairing writes. After that the machine is an ordinary
  paired computer: both rules of the security boundary apply to it unchanged.
- **What the first computer keeps.** The machine's name and public key, for its list.
  Not the key: it never touches its disk or its log.
- **Many machines, one key.** A key may be put on any number of machines: an image, a
  template, every box an agent runs in. They share the key pair and the name the phone
  shows. Two things keep them apart. The phone answers each session in a mailbox derived
  from that session's id, so no machine collects or acknowledges another's answers, and
  each session still has keys of its own. And a machine set up with a key names itself in
  each request, which the phone shows beside the shared name.
- **Where it stops.** It goes through a relay, Farloop's or one's own. A computer that is
  its own relay behind a tunnel cannot vouch for machines, because they would depend on
  that computer staying on, at an address that changes. See decisions 039 and 045.

## The computer as its own relay

Added on 2026-11-28, at the owner's request for pairing through a tunnel.

```
phone ══sealed══▶ tunnel's public address ──▶ tunnel program ──▶ relay inside the daemon (loopback)
```

- **What runs.** The daemon serves the relay on a loopback port and keeps a tunnel program
  running that gives that port a public `https` address. By default that is a Cloudflare
  quick tunnel (`cloudflared`, no account). The QR code carries the address and a flag that
  tells the phone the computer is its own relay. The daemon itself talks to its relay on
  loopback, never through the tunnel.
- **Only this pairing.** The relay here serves the mailboxes of the computer's own pairing
  and of a pairing code on screen. Every other mailbox is refused, so a stranger who finds
  the address can store nothing on the computer.
- **Proof before use.** An address read from the tunnel program's output is used only
  after a random value posted on the loopback side has come out of the public side. Until
  then no code is shown.
- **New names and DNS.** A quick tunnel's name did not exist a second earlier. A resolver
  asked too soon answers "no such name" and may repeat that for minutes. The daemon
  therefore asks the name servers that own the zone, which cache nothing, and connects to
  the address they give. Ordinary resolvers first hear of the name when the phone asks.
- **What the tunnel's operator can see.** What a relay's operator can see, and no more:
  it ends the TLS connection, so it sees mailbox IDs, sizes and timing of sealed envelopes.
- **What it costs.** A quick tunnel's address changes when it restarts; the phone then
  needs a new code, and until it has one the daemon keeps logins on the computer and says
  why. There is no push: the phone hears of a request while the app is open. A tunnel with
  a fixed address removes the first limit.

## Tech choices

| Part | Choice | Why | Rejected |
|---|---|---|---|
| Shared library, daemon, CLI | Rust | One static binary covers macOS, Linux and headless machines. The two rules and the protocol exist once and are tested once. | TypeScript everywhere: shares code without a binding layer, but has no established Noise library and a much larger dependency tree. Swift: no good Linux story. Go: weaker sharing with phone apps. |
| macOS shell | Swift, SwiftUI and AppKit | Being the default handler needs a native app bundle, and every link click passes through it, so it must forward in milliseconds. It asks the daemon over a local socket and forwards to the browser if no answer comes in 300 ms. | Electron or Tauri: slow to start for a link handler. |
| Phone apps | Native: SwiftUI, and Kotlin with Compose. The Rust library is linked in through UniFFI. | The app is three screens. Everything hard in it is a platform API the spikes already exercise: auth session, loopback listener, foreground service, key storage. | React Native: one codebase for the screens, but the hard parts stay native modules and it adds a large dependency tree. |
| Encryption | Noise through the `snow` library: X25519, ChaCha20-Poly1305, BLAKE2s | An analysed protocol with mutual authentication and forward secrecy, used through an established library. | NaCl box: no forward secrecy. A hand-written exchange. |
| Relay | Rust with `axum`. Envelopes in memory only; push registrations in one small file. One container image. | Small, self-hostable, and it runs in-process in tests, so the whole protocol is tested without devices. | Cloudflare Workers: free to run, but a second language. |
| Push | APNs for iPhones and FCM for Android, sent by the relay | The only reliable way to wake each platform. | Polling. |
| Linux | The same binary. `BROWSER`, an `xdg` handler on desktops, a systemd user unit, pairing by terminal QR. | Follows from the Rust daemon. | |
| Windows | The same binary behind three seams: a named pipe for one account in place of the socket file, the system's listener table, a job object around the tunnel program. See decision 041 and `docs/windows.md`. | Follows from the Rust daemon. | An app that is itself the link handler: too slow to start for every click. |

## Commands

```
farloop open <authorize-url> [--wait] [--phone|--local] [--json]
farloop run [--phone] [--codes] -- <command…>   # runs it with BROWSER pointing at Farloop;
                                                # with no terminal, also reads its output for a device code
farloop pair [--text] | status | unpair | set policy|browser|relay …
farloop remote add <name> | list | forget <name>    # on a paired computer: a setup key for a machine with no screen
farloop join [<setup key>] [--replace]              # on that machine; or FARLOOP_SETUP_KEY in the environment
```

`farloop open --wait` exits 0 only when the CLI's listener accepted the callback. This is
what an agent or a wrapper script calls. For the expired-token case, the wrapper is
`farloop run --phone -- claude auth login` (or `codex login`), triggered by the script that
supervises the run. Claude Code documents a `StopFailure` hook for `authentication_failed`
that could trigger it; that is untested.

## Scope of version 1

- **Loopback logins.** CLIs that use a loopback redirect, a `GET` callback and a `state`:
  Claude Code, Codex, gcloud, AWS, wrangler, Firebase, Railway and both agents' MCP logins.
  Only Claude Code has been run so far.
- **Device-code logins.** `gh`, `az login --use-device-code`,
  Vercel and Docker print a short code and a web address, then wait. There is no callback
  to carry. `farloop run -- gh auth login` reads the code and the address from the command's
  output and sends both to the phone. The app shows the code and opens the address in the
  system browser; nothing comes back, and the CLI finishes by itself. This widens the
  principle from "two URLs" to "two URLs, or one URL and the code the CLI printed". It works
  only through `farloop run`, because the code never appears in a URL Farloop could intercept.
  Farloop takes a code only from the output of a command it started itself.
- **Not supported.** `az login` without `--use-device-code` returns the code in a form
  post, and replaying one needs its own spike.
- One phone per computer; several computers per phone. A computer may add machines with
  no screen to its phone (setup keys); each is then one more computer of that phone.
- A phone app that squats a fixed port such as Codex's 1455 could receive that callback
  first. PKCE makes the code useless to it, and the app refuses to start when the port is taken.

## Build order

Each step ends with something runnable. Device tests fall at steps 3 and 4.

1. **Done (2026-11-28).** Shared library with the two rules and their tests. Daemon, CLI
   and macOS shell, with the phone played by a terminal command (`farloop dev phone`).
2. **Done (2026-11-28).** Relay, pairing and encryption, still with a simulated phone
   (`farloop dev phone`), tested end to end in-process. The relay is not deployed yet.
3. **Done (2026-11-28), in the simulator.** iOS app. Push is coded and cannot run until
   there is a paid Apple developer account.
4. **Done (2026-11-28), in the emulator.** Android app. Push is optional and off until
   there is a Firebase project.
5. **Done (2026-11-28).** Device-code logins, Linux and headless packaging, and the
   expired-token trigger as documentation. Presence uses the thresholds above, untuned.

## Running costs

| Item | Cost | Needed from |
|---|---|---|
| Relay on a small rented server; the host is chosen at step 2 | A few euros a month | Step 2 |
| Or no relay at all: the computer behind a Cloudflare quick tunnel | Free, with no push and an address that changes on restart | Pairing through a tunnel |
| `farloop.dev` domain, if not already owned | Roughly $12 to $15 a year (an estimate) | Step 2 |
| Apple Developer Program, for push and TestFlight | $99 a year | Step 3; enrolment can take a day or two |
| Firebase project for Android push | Free | Step 4 |
| Google Play, only to publish in the store | $25 once | Not needed to install on your own phone |

## Open points

- Test C (real iPhone) and test D (real Android phone) have not been run. The owner said
  to assume they pass. The phone apps have run only in the simulator and the emulator.
  The Android scanner has read a code through the emulator's camera; the iPhone's camera
  path has only been fed a picture.
- The apps use Farloop's relay by default, at `relay.farloop.dev` (decision 046), and
  that relay is not running yet. It builds as a container image. Until it runs, the
  tunnel covers pairing and testing with real phones without any hosting, and pairing
  through the default says plainly that the relay cannot be reached.
- Through a tunnel there is no push, and a quick tunnel's address changes on restart.
  Only the default (a Cloudflare quick tunnel) has been run; a tunnel with a fixed
  address is supported and untested.
- Push has never been sent to a real phone.
- Forgetting a computer on the phone does not tell the computer, which keeps offering
  logins to that phone until `farloop unpair`. The same holds for a machine added with a
  setup key, and the computer that added it cannot make the phone forget it.
- Nothing for Windows has run on Windows: the daemon, the link handler, the app and its
  installer are compiled on a Mac. The first push runs the Windows tests in CI.
- The Linux app has run in containers only, never on a real desktop.
- Setup keys go through a relay, and Farloop's is not running yet. Until then the feature
  has run only against a relay on the same machine.
- Whether a running Claude Code or Codex session picks up a fresh login without a restart is unknown.
