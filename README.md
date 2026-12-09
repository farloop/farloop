<img src="docs/brand/app-icon-rounded.svg" width="64" height="64" alt="">

# Farloop

Finish CLI browser logins from your phone.

Coding agents and command-line tools sign in through a browser page that redirects to
`localhost`. When that page opens on a computer nobody is sitting at, the run stalls.
Farloop notices the login, carries its page to your phone, and brings the result back to
the tool that asked. You sign in with the phone's own browser, passkeys and biometrics.

<table>
<tr>
<td><img src="docs/screenshots/mac-status-waiting.png" width="300" alt="The Mac panel while a sign-in waits for the phone"></td>
<td><img src="docs/screenshots/ios-request.png" width="220" alt="The request on the phone"></td>
<td><img src="docs/screenshots/ios-result.png" width="220" alt="The phone after signing in"></td>
</tr>
</table>

## How it works

```
on the computer                                             on the phone
CLI ──authorize URL──▶ farloop ══sealed══▶ relay ══sealed══▶ app ──▶ system auth browser
CLI ◀──callback, replayed── farloop ◀══sealed══ relay ◀══sealed══ app ◀── localhost redirect
```

1. A CLI starts a login and asks the system to open a URL. Farloop sees it.
2. If you are at the computer, the page opens there as usual. If you are away, it goes to
   your phone.
3. You sign in on the phone, in the system's own auth browser. The page ends on a
   `localhost` address, which the app catches on the phone.
4. Farloop replays that address against the CLI's own listener, and the CLI carries on.

It needs no cooperation from the CLI, the agent or a browser extension. It also carries
device-code logins, where a tool prints a code to type on a web page.

## What Farloop can and cannot see

- **The CLI stays the OAuth client.** Farloop registers no client and stores no token. It
  carries two URLs: the sign-in page out, and the `localhost` address back.
- **Nothing is approved for you.** Farloop never touches a consent screen. A person signs
  in, on the computer or on the phone.
- **Devices are paired once**, by a QR code, and everything between them is sealed end to
  end. The relay in the middle sees mailbox IDs, sizes and timing, and no URL.
- **A callback is replayed only if it matches a login Farloop saw start**, on this
  computer, from a program that is still listening.

The details, and what has not been reviewed yet, are in [SECURITY.md](SECURITY.md) and
[ARCHITECTURE.md](ARCHITECTURE.md).

## Status

This is a first release, 0.1.0. It works end to end, and it has not been used widely.

- **Runs today:** the daemon and the `farloop` command on macOS and Linux, the Mac app,
  the Linux app, the iOS and Android apps, and Farloop's relay, `relay.farloop.dev`.
- **Checked for real:** the whole test suite on macOS, Linux and Windows; a
  `claude auth login` and a `gh auth login` carried from start to phone; pairing and
  sign-ins through a real Cloudflare tunnel with both phone apps in the simulator and the
  emulator; a setup key from the Mac app to a second machine and a sign-in from that
  machine; the Linux app and its packages in clean containers.
- **On Windows, by a build server only:** the daemon, the command and the link handler
  pass their tests on a real Windows, and the installer is installed, run and removed
  there before a release. Nobody has used the app on a PC yet.
  [docs/windows.md](docs/windows.md) has the steps to try it.
- **Not yet:** real phones, push notifications to a real phone, Codex and gcloud, a real
  Linux desktop, and an independent security review. The Mac app is not signed and the
  phone apps are not in the stores, so those are built from source for now.

## Install

| On | How | What you get | In 0.1.0 |
|---|---|---|---|
| Mac | Open the disk image and drag Farloop to Applications | The app, with the `farloop` command inside | Not yet: build it, or take the command alone with the line for servers |
| Windows | Run the installer; it needs no administrator rights | The app and the `farloop` command | Yes, a preview, not signed |
| Linux desktop | The `.deb`, the `.rpm` or the AppImage | The app and the `farloop` command | Yes, a preview |
| Server or cloud machine | `curl -fsSL https://farloop.dev/install.sh \| sh` | The `farloop` command alone | Yes, for Linux and macOS |
| iPhone, Android | The phone app | | Not yet: build it |

The files are on the [releases page](https://github.com/farloop/farloop/releases), and
[farloop.dev](https://farloop.dev) offers the one for your system. What is not there yet
is built from source: [docs/development.md](docs/development.md). In short, on a Mac
with Rust and Xcode's command line tools:

```sh
apps/macos/build.sh && open apps/macos/build/Farloop.app
```

The phone apps build with `apps/ios/build.sh` and `apps/android/build.sh`, and the
Windows and Linux app with `apps/desktop/build.sh`.

## Use it

1. **Open Farloop.** The first time, it walks you through the next two steps.
2. **Pair your phone.** Scan the code in the window with the phone app. From a terminal,
   `farloop pair` draws the same code.
3. **Let Farloop see sign-ins.** Make Farloop the default browser: links you click still
   open in your own browser, and only CLI logins are looked at. Or leave the default
   alone and run a tool through Farloop: `farloop run -- claude auth login`.
4. **Choose when the phone is asked.** When you are away (the default), always, or never.

```
farloop open <url> [--wait] [--phone|--local]     hand over one URL; exit 0 if the CLI took the callback
farloop run [--phone] [--codes] -- <command…>     run a command with BROWSER pointing at Farloop
farloop pair [--tunnel] [--text] | unpair | status
farloop remote add <name> | list | forget <name>  a setup key for a machine with no screen
farloop join [<setup key>]                        on that machine: pair with the key
farloop set policy auto|phone|local
farloop set relay default|wss://…|tunnel          Farloop's relay, one of your own, or this computer behind a tunnel
farloop set tunnel command|address|port …         how the tunnel is opened
```

Without the app, `farloop run -- <command>` sends that command's login through Farloop.
When its output is not a terminal, a device code it prints (as `gh auth login` does) is
sent to the phone too: `farloop run -- gh auth login --web`.

## Servers and cloud machines

A machine with no screen cannot show a code to scan. Add it from a computer that is
already paired:

1. In the app, open **Devices** and choose **Add a remote machine…**, or run
   `farloop remote add build-box`. Your phone asks whether to add it. Tap **Add**.
2. The computer shows two lines. Run them on the machine:

   ```sh
   curl -fsSL https://farloop.dev/install.sh | sh
   farloop join flkey1_…
   ```

From then on the machine's sign-ins come to your phone under the name you gave it. On
the machine, send a login through Farloop with `farloop run -- <command>`, or set
`BROWSER` to `farloop-browser` (a link to `farloop`). With no desktop session every login
goes to the phone.

- **One key sets up as many machines as you like.** They share the name on your phone,
  each request says which machine it comes from, and two of them can ask at once. Put the
  key in the image your agents' boxes are made from and you configure it once.
- **Machines made by a script** need no command: with `FARLOOP_SETUP_KEY` in the
  environment the installer pairs a machine, and so does Farloop the first time it starts.
- **The setup key works like a password for those machines.** Whoever has it can ask your
  phone to sign in under their name. It cannot sign in to anything: you still approve and
  sign in on the phone each time. It is shown once. Forget the name in the phone app to
  stop every machine set up with it.
- **It goes through a relay**: Farloop's, the default, or your own. A computer paired
  through its own tunnel cannot add machines, because they would depend on that computer
  staying on.

A machine can also pair by itself, with the code drawn in its terminal: `farloop pair`,
or `farloop pair --tunnel` for no relay at all (that needs `cloudflared`). The installer
leaves a systemd user unit switched off; `systemctl --user enable --now farloop` keeps
Farloop running after a restart.

## Pairing through a tunnel

The phone reaches the computer through Farloop's relay unless you choose otherwise. It can
also do without any relay. With `farloop pair --tunnel`
(or **Use a tunnel** when the app asks how the phone should reach the computer) the daemon runs the relay itself on a
loopback port and keeps a tunnel program running in front of it. The pairing code carries
the tunnel's public address, and the phone connects to it like to any relay.

```sh
brew install cloudflared      # the default tunnel: a Cloudflare quick tunnel, no account
farloop pair --tunnel         # opens the tunnel, then draws the code to scan
farloop status                # shows the tunnel's address and whether the phone can reach it
```

What stays true: everything between the two devices is sealed end to end, so the tunnel's
operator sees what a relay would see (mailbox IDs, sizes, timing) and nothing else. The
relay on the computer serves only the mailboxes of its own pairing: someone who finds the
address can leave nothing there. A code is shown only for an address that has been proven
to lead back to this computer.

What is different from a hosted relay:

- **A quick tunnel's address is new each time it starts.** After the computer or the
  daemon restarts, the phone cannot find the computer until it scans a new code
  (`farloop pair` again; the phone replaces the old entry). `farloop status` and the Mac
  app say when this is the case, and until then logins open on the computer instead of
  waiting for nobody.
- **No push.** The computer has no push credentials, so the phone hears of a request when
  the app is open. A request waits ten minutes.

For an address that stays, use a tunnel of your own and tell Farloop its command, with
`{port}` for the local port. With a Cloudflare tunnel you created and routed to a name of
yours (this follows `cloudflared`'s usage text and has not been run here):

```sh
farloop set tunnel command cloudflared tunnel --url http://127.0.0.1:{port} run my-tunnel
farloop set tunnel address https://farloop.example.com
```

Anything that gives a local port a public `https` address works the same way. When
something else keeps the tunnel open, `farloop set tunnel command none` with a fixed
`farloop set tunnel port`. `farloop set relay wss://…` goes back to a relay elsewhere.

## When a login expires during an unattended run

Claude Code and Codex do not open a login page when their token expires. They stop with
an error, so whatever supervises the run has to start the login again:

```sh
farloop run --phone -- claude auth login      # or: codex login
```

For `claude -p` in a script, run that when the command fails with `OAuth session expired`,
then run the command again. For an interactive Claude Code session, its `StopFailure` hook
can do the same. The matcher is in Claude Code's documentation; this snippet follows the
general hook format and has not been run, because a token cannot be made to expire on demand:

```json
{ "hooks": { "StopFailure": [ { "matcher": "authentication_failed",
    "hooks": [ { "type": "command", "command": "farloop run --phone -- claude auth login" } ] } ] } }
```

On macOS, Codex ignores `BROWSER`, so its login reaches Farloop only while Farloop is the
default browser.

## Running a relay

You do not have to: the apps use Farloop's relay, `relay.farloop.dev`, unless told
otherwise (`farloop set relay wss://…`, or Settings in the app). A relay holds sealed
envelopes for at most ten minutes and reads none of them. To run your own, one small
server is enough: [packaging/relay/README.md](packaging/relay/README.md) has the steps,
with TLS and push.

## More

- [ARCHITECTURE.md](ARCHITECTURE.md): how it works, and the two rules that are the security boundary.
- [DECISIONS.md](DECISIONS.md): each choice and why.
- [SECURITY.md](SECURITY.md): what is trusted with what, and how to report a problem.
- [docs/development.md](docs/development.md): building, trying it on one machine, releases.
- [docs/windows.md](docs/windows.md): how it works on Windows, and how to try it on a PC.
- [apps/desktop/README.md](apps/desktop/README.md): the Windows and Linux app.
- [docs/brand](docs/brand): the design the apps share.

## Licence

MIT: see [LICENSE](LICENSE). The typeface, Archivo, comes under the SIL Open Font License.

Created in [T3 Code](https://t3.codes).
