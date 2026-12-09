# Security

Farloop sits in the path of sign-ins, so this page says plainly what it is trusted with,
what it is not, and what has not been checked by anyone else yet.

## Reporting a problem

Please report a vulnerability privately, through GitHub: the repository's **Security**
tab, then **Report a vulnerability**. Do not open a public issue for it. You will get an
answer, and credit if you want it.

Farloop is a pre-release with no supported versions yet. Fixes go into the main branch.

## What Farloop is trusted with

- **Two URLs per sign-in.** The authorize URL goes to the phone. The `localhost` callback
  URL the phone's browser ends on comes back, and is replayed against the CLI's own
  listener. Both travel sealed between the two paired devices.
- **Not tokens.** The CLI stays the OAuth client and makes the token exchange itself. The
  callback carries an authorization code; with PKCE, which Claude Code and Codex use, the
  code is worthless without the verifier, and the verifier never leaves the CLI.
- **Not credentials, and not consent.** Farloop never fills a form or presses a button on
  a sign-in page. A person signs in, in a real browser.

## The two rules

The whole boundary is two decisions, both in `crates/farloop-core` and both under test.

1. **Which URLs are logins.** Only an `https` URL with exactly one `redirect_uri` on
   loopback, one `state`, and `response_type=code` is a login. Everything else is an
   ordinary link and goes to the browser untouched. The phone reads each request with
   this same rule, so a computer cannot make it open anything else.
2. **Which callbacks are replayed.** Only a callback for a login Farloop itself saw
   start, with the same origin, path and `state`, sent to the program that was listening
   when the login started and still is, and only once.

## Between the devices

- **Pairing** is a Noise handshake (`IKpsk1`) keyed by a secret in the QR code. The code
  is shown, never stored, works for two minutes, and is used up by the first phone.
- **Each sign-in** runs its own Noise handshake (`KK`) between the two paired keys.
- **The relay** sees mailbox IDs that are hashes, sizes padded to a fixed step, timing,
  IP addresses, and push tokens. It has no accounts and cannot open an envelope. It can
  drop or delay a sign-in; it cannot read or forge one.
- **Through a tunnel**, the computer is its own relay and the tunnel's operator stands
  where the relay's operator would. That relay serves only the mailboxes of its own
  pairing, and an address is used only once it is proven to lead back to the computer.
- **A push** says only "open Farloop".
- **A setup key** pairs a machine that has no screen. A computer that is already paired
  asks the phone, inside a sealed session, to take the machine on; a person agrees on the
  phone; the computer then shows the key once. The key holds the machine's private key,
  so whoever has it can put sign-in requests on the phone under the machine's name. It
  cannot sign in to anything: that still takes the person, on the phone, each time. One
  key may set up many machines, and then it is as exposed as the least careful of them:
  anything that can read a machine's files can read its key. Treat it like a password,
  and forget the name in the phone app to stop every machine set up with it. The computer
  that made the key keeps the name and the public key only.
- **Farloop's relay** is what the apps use unless a person chooses a relay of their own
  or a tunnel. It stands where any relay stands: it sees what is listed above and can
  read nothing.

## On each device

- **The computer.** The daemon answers only the user it runs as, over a socket in a
  directory only that user can enter. It finds the listening CLI by reading the system's
  tables, never by connecting to the port. Its log holds the sign-in site and the
  program's name, never a URL.
- **On Windows** the daemon answers over a named pipe whose access rule names one account,
  and checks who is at the other end of each connection. A client checks that the pipe
  belongs to its own account before sending anything. Ordinary links are handed to the
  browser by the Windows shell, never through a command line built from the link. This
  code has been compiled and its rules tested, and has **not yet run on Windows**.
- **The Windows and Linux app** draws its window with a web view. That web view shows the
  app's own files and nothing else: it cannot navigate away, loads no remote page, runs no
  inline code, and may call only a fixed list of commands. A sign-in page never opens in
  it. A pairing code reaches it as squares to draw, and a setup key shortened.
- **The phone.** Sign-in pages open only in the system auth browser, never in a web view
  inside the app. The app listens on loopback only while that browser is open, checks
  every request against the login before sending anything back, and stores neither URL.

## Known limits

- **Nobody outside the project has reviewed this yet.**
- The phone apps have run in the simulator and the emulator, not yet on real phones.
- The Windows programs have never run on Windows. On Windows, another account on the same
  PC can keep the daemon from starting by holding its pipe's name; it can read nothing,
  and links then open in the browser as if Farloop were not there.
- On the computer, the pairing keys are in files only the user can read, not yet in the
  Keychain. Another program running as the same user can read them, and can talk to the
  daemon. Farloop does not defend against that: such a program can already do worse.
- A phone that is unlocked in someone else's hands can approve a sign-in. Each request
  names the site, the command and the computer, and expires after ten minutes.
- Forgetting a computer on the phone does not tell the computer. Run `farloop unpair` there.
- A setup key does not expire, and a machine added with one stays until it is forgotten on
  the phone. Taking it off the list on the computer that added it does not stop it.
- The computer that makes a setup key holds the new machine's private key for a moment.
  It is a computer the phone already trusts, and it writes the key nowhere.
- With `response_mode=form_post`, as `az login` uses by default, there is no callback URL
  to carry. Those logins are left to the local browser.

More detail: [ARCHITECTURE.md](ARCHITECTURE.md) and [DECISIONS.md](DECISIONS.md).
