# Farloop on Windows

**Status: tested on a build server, not yet used by a person.** The tests that need
Windows pass on a real Windows, the build server's. Nobody has started Farloop on a
Windows PC and used it. The last section says how to try it, step by step, and what each
step should show.

For Windows 10 version 1809 or later and Windows 11, on 64-bit Intel and AMD processors.

## What is there

- **`farloop.exe`**: the daemon and the command, one program, as on the other systems.
- **`farloop-open.exe`**: a small program with no console window. Windows starts it with
  one link each time you click one, once Farloop is your default browser.
- **`farloop browser …`**: offers Farloop to Windows as a browser and opens the page in
  Settings where you choose it.

- **`farloop-app.exe`**: the app with a window and a tray icon (`apps/desktop`), which
  starts the daemon and calls the same functions as the commands above. Its installer
  carries all three programs. The release workflow builds the installer on Windows and,
  before it is offered, installs it, runs the command it installed and removes it again
  (`apps/desktop/tests/windows/installer.ps1`). Nobody has clicked through it.

## How it works

### The files

- They are in `%LOCALAPPDATA%\Farloop\Data`, or in `FARLOOP_HOME` if that is set. The
  app's installer puts the programs one level up, in `%LOCALAPPDATA%\Farloop`.
- The folder gets an access rule that names your account and nobody else. Nothing is
  inherited from the folder above. This is what mode `0700` means on a Mac.
- The key, the pairing, the settings and the log each get the same rule of their own.
- An administrator can still take the files, as `root` can on a Mac.
- A folder that already exists must belong to your account. If it lets anyone else in,
  Farloop replaces its rule.

### Reaching the daemon

- The daemon answers on a named pipe, not a socket file. Its name holds your account's
  identifier and a number made from the folder's path.
- The pipe has an access rule that names your account alone.
- It refuses connections from other computers.
- The daemon insists on making the pipe first. If the name exists, it does not join in.
- The daemon asks Windows who is at the other end of each connection, and answers only
  your account. Windows lets a client be identified without letting the daemon act as it,
  and Farloop's clients ask for exactly that.
- A client checks that the pipe is owned by your account before it sends anything. Pipe
  names are open to everyone on the PC, so another account could make a pipe with this
  name while the daemon is not running. It cannot make one that your account owns.
- A pipe leaves nothing behind. There is no stale socket file after a crash.

### Being the default browser

- Windows does not let a program make itself the default. It can only offer itself. You
  choose it in Settings.
- `farloop browser register` writes the offer under your account in the registry: a
  handler named `FarloopURL`, and an application named `Farloop` that says it opens `http`
  and `https` links. Nothing is written for the whole PC, and no administrator is needed.
- It claims no file types. A page saved on disk still opens in your browser.
- `farloop browser settings` opens Settings. On Windows 11 it opens Farloop's own page.
  On Windows 10 it opens **Default apps**.
- Before that, Farloop notes which browser is the default now. Ordinary links keep going
  there.
- `farloop browser unregister` removes everything again.

### What happens to a link

1. You click a link. Windows starts `farloop-open.exe` with it.
2. Anything that is not an `http` or `https` link is dropped.
3. A link without the word "redirect" in it cannot be a login. It goes to your browser at
   once. The daemon is not asked and never sees it.
4. A link that might be a login is shown to the daemon. The daemon has 0.3 seconds, as on
   the Mac.
5. If the daemon says the phone has it, nothing opens. In every other case the link opens
   in your browser: no daemon, a slow daemon, or "open it here".
6. If no daemon was running, one is started for the next login.

Where ordinary links go, in this order:

1. the browser you chose with `farloop set browser <id>`;
2. the default browser, if that is not Farloop;
3. the browser that was the default before Farloop;
4. any other browser on the PC.

`farloop browser list` shows the browsers and their ids. An id is the name of the
browser's handler in the registry, such as `ChromeHTML` or `MSEdgeHTM`.

Two rules are checked in more than one place:

- **A link never goes back to Farloop.** Farloop's own handler is refused by name. So are
  `http` and `https`, which to Windows mean "the default". So is any handler whose program
  is `farloop-open.exe`.
- **The link reaches the browser as it arrived.** Farloop does not build a command line.
  It asks the Windows shell to open the link with one named handler, the same way the
  shell opens every link you click. On its own command line the link comes last, after a
  marker, and is read as one piece whatever it holds.

### Who is at the computer

- **Is there a desktop session?** Yes when your session is the one in use. No over SSH, and
  no after you switched to another account or closed a remote desktop.
- **Is the screen locked?** Asked from the session.
- **Is the display off?** Windows tells the daemon when it changes.
- **How long since a key or the pointer?** Asked from the session.

The decision made from these is the same as on the other systems.

### Which program is waiting for a login

- Windows lists every listening socket with the program that opened it. The daemon reads
  that list. It never connects to the port.
- Only your own programs count. Two programs on one port count as none.
- A program is told apart by its number and its start time.
- The phone is shown the command line, shortened: `claude auth login`.

### The tunnel

- The tunnel program is put in a Windows "job" that ends when the daemon lets go of it.
- The daemon holds the only handle. When the daemon ends, in any way at all, Windows stops
  the tunnel program and whatever it started.
- No guard process is needed on Windows.
- `cloudflared` is found on the `PATH` and in the folders its installer uses.

### Starting and stopping

- A `farloop` command starts the daemon when it needs it. The daemon gets no window and
  keeps running after the command ends and the terminal closes.
- `farloop stop` stops it. So do Ctrl-C and closing the window, when it runs in one
  (`farloop daemon`).
- `farloop daemon --exit-with-parent` ends when the program that started it ends. A future
  app starts the daemon this way.
- `farloop run -- <command>` works as elsewhere. When the phone denies a device code, the
  command is stopped together with the programs it started.

## What differs from the Mac

- Farloop cannot make itself the default browser. You do it in Settings.
- There is no menu bar app yet: no panel, no pairing window. Pairing is `farloop pair`.
- Nothing starts the daemon when you sign in to Windows. The first `farloop` command does,
  or the first link that looks like a login. That first login is not carried.
- Fewer tools read the `BROWSER` variable on Windows, so `farloop run` catches fewer
  logins there. Being the default browser catches them all.
- A tunnel command with a space in the program's path does not work, on any system. Put
  the program on the `PATH`.

## What has not been run

No person has used any of this on a PC.

The build server runs the tests that need Windows on `windows-latest` at each push, and
they pass. They cover the pipe, the access rules, the registry (under a key of their
own), the listening sockets, the job, and the real `farloop.exe` and `farloop-open.exe`.
They do not change the default browser and open no browser. The first time they ran, they
found that a daemon started by a command kept that command's output open: corrected, and
recorded as decision 056.

What no test there shows, and nobody has looked at:

- the lock, display and idle readings on a desktop someone sits at;
- `farloop-open.exe`: how fast a link opens through it by a real click, and whether the
  browser then comes to the front;
- whether Settings lists Farloop for HTTP and HTTPS once it is registered, on Windows 10
  and on Windows 11;
- the name Settings shows for Farloop (the programs carry no icon and no version details);
- the QR code in Windows Terminal and in the old console window;
- the app's window and its tray icon;
- a build for ARM processors.

What ran on the Mac: every test that does not need Windows, and a complete build of both
programs and of every test for Windows with the GNU compiler. The build server uses
Microsoft's.

Doubtful points, each worth a look during the first test:

- **Run as administrator.** A `farloop` command in an administrator's terminal should
  reach a daemon started normally. Untested.
- **A login tool run as administrator.** The daemon may not be allowed to ask whose it is.
  Its login then opens in the browser, as without Farloop.
- **Windows 10 and the "Web browser" choice.** Farloop offers itself for links only, not
  for `.html` files. Windows 10 may list it only under **Choose default apps by protocol**.
- **The command line of another program.** Windows has no documented call for it. The one
  used exists since Windows 8.1. If it fails, the phone shows the program's name alone.
- **Very long links.** Windows limits a command line to about 32,000 characters. The
  shell may stop earlier.

## Try it on a PC

You need a PC with Windows 10 or 11, Git, and Rust from <https://rustup.rs> (it offers to
install Microsoft's build tools; accept). Use **Windows Terminal** or PowerShell.

### 1. Build and test

```powershell
git clone <the repository> farloop
cd farloop
cargo test --workspace
cargo build --release -p farloop
$env:Path = "$PWD\target\release;$env:Path"
```

Expect: every test passes. `target\release` holds `farloop.exe` and `farloop-open.exe`.
A failing test here is the most useful thing to send back: copy its output whole.

### 2. The daemon

```powershell
farloop status
farloop set policy phone
farloop status
```

Expect: first `farloop: the daemon is not running`. Then no output from `set`, and no
window appears. Then `Farloop 0.1.0 is running.` and `Logins go to: always the phone`.
Task Manager shows one `farloop.exe`.

```powershell
icacls "$env:LOCALAPPDATA\Farloop\Data"
icacls "$env:LOCALAPPDATA\Farloop\Data\identity.json"
```

Expect: each lists your account alone, with `(F)`. The folder's line also has `(OI)(CI)`.

### 3. Pair with a phone played in the terminal

In a second terminal, in the same folder:

```powershell
cargo run -p farloop-relay
```

Back in the first:

```powershell
farloop set relay ws://127.0.0.1:8787/v1
farloop dev phone
```

Expect: `Paired with <this PC's name>. Logins sent to the phone appear here; Ctrl-C to
stop.` Leave it running. Open a third terminal for the next steps, and set its `Path` as
in step 1.

### 4. Offer Farloop as a browser

```powershell
farloop browser list
farloop browser register
farloop browser status
```

Expect: your browsers with their ids. Then two lines that say Farloop is now offered.
Then `Offered to Windows as a browser: yes`, your present browser as the default for both
kinds of link, and `Ordinary links open in:` with that same browser.

```powershell
farloop browser settings
```

Expect on Windows 11: Settings opens on a page titled **Farloop**. Set **HTTP** and
**HTTPS** to Farloop. Expect on Windows 10: **Default apps** opens. Choose Farloop under
**Web browser**, or under **Choose default apps by protocol** for HTTP and HTTPS.

```powershell
farloop browser status
```

Expect: `Default for http links: Farloop`, the same for https, `The default before
Farloop:` with your browser, and `Ordinary links open in:` with your browser.

### 5. Ordinary links

Click a link in any program, or run:

```powershell
Start-Process "https://example.com/?q=one two&x=%22quoted%22"
```

Expect: the page opens in your browser, in front, with exactly that address. No black
window flashes. It should feel as quick as before. The terminal phone shows nothing.

### 6. A login

With `claude` installed, and a throwaway settings folder:

```powershell
$env:CLAUDE_CONFIG_DIR = "$env:TEMP\farloop-try"
claude auth login
```

Expect: no browser tab opens. The terminal phone prints `Sign-in at claude.com, asked for
by: claude auth login on <this PC>`, and the sign-in address is on the clipboard. Open it
on a real phone, sign in, and paste the `http://localhost…` address the phone ends on into
the terminal phone. Expect `Result: delivered: the CLI's listener answered 200`, and
Claude Code reports the login.

Then:

```powershell
farloop set policy auto
claude auth login
```

Expect: you are at the PC, so the login opens in your browser as it always did.

To see the lock: run `Start-Sleep 10; claude auth login`, press Win+L within ten seconds,
wait, and unlock. Expect: no browser tab, and the request printed by the terminal phone.

### 7. A device code

With `gh` installed:

```powershell
farloop run --phone --codes -- gh auth login --web
```

Expect: `gh` prints its code as usual. The terminal phone prints the code and the page.
Type `deny` there. Expect `gh` to stop.

### 8. A tunnel and a real phone

Install `cloudflared` from Cloudflare's downloads page (the `.msi`). Then:

```powershell
farloop pair --tunnel
```

Expect: `Opening a tunnel to this computer…`, then the address, then a QR code drawn in
black on white. Do it once in Windows Terminal and once in the old console (press Win+R,
run `conhost.exe powershell`). Scan it with the phone app. Expect `Paired with <phone>.`

Then end `farloop.exe` in Task Manager. Expect: `cloudflared.exe` is gone within two
seconds.

### 9. Undo

```powershell
farloop browser unregister
farloop stop
```

Expect: Farloop is gone from Settings. The next link you click makes Windows ask which
browser to use, or opens in the one it falls back to. To remove every trace, delete
`%LOCALAPPDATA%\Farloop`.

## For the app that comes later

The functions are in `farloop::browser::windows`:

| To do this | Call | From a terminal |
|---|---|---|
| Offer Farloop as a browser | `register()` | `farloop browser register` |
| Take the offer back | `unregister()` | `farloop browser unregister` |
| Is it offered, is it the default | `is_registered()`, `is_default()` | `farloop browser status --json` |
| The default before Farloop | `previous_default()` | `farloop browser status --json` |
| The browsers on this PC | `installed()` | `farloop browser list --json` |
| Open Settings at the right page | `open_settings()` | `farloop browser settings` |
| Open a link in one browser | `open_in(id, url)` | `farloop browser open <url> --in <id>` |
| Where ordinary links go now | `target(None)` | `farloop browser status --json` |

- The choice for "Open ordinary links in" is the daemon's `browser` setting:
  `farloop set browser <id>`, or `default` to clear it.
- Start the daemon as `farloop.exe daemon --exit-with-parent`, with no window
  (`CREATE_NO_WINDOW`).
- Talk to the daemon with `farloop::client::Connection`, or with any named pipe client
  opened on the name in `Paths::for_user()?.socket`. One JSON object per line, as on the
  Mac.
- Ship `farloop-open.exe` next to `farloop.exe`. Registering names its full path, so
  register again after the programs move.
- To see what the link handler decides without opening anything, set `FARLOOP_OPEN_TRACE`
  to a file. Each decision is added there, with the site and never the link.
