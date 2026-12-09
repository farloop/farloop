#!/usr/bin/env python3
"""Farloop spike (throwaway): carry the two URLs by hand.

Starts a CLI login, hands you the authorize URL to open on your phone, takes back the
localhost URL the phone ended on, checks it against the attempt, and replays it against
the CLI's own listener. No app and no relay: you are the transport.

    python3 relay.py claude                 # Claude Code, in a throwaway config directory
    python3 relay.py -- codex login         # any command that starts a loopback login
    python3 relay.py claude --android       # USB is the transport: the Android spike app
                                            # gets the URL and its captured callback comes back

It proves two things an app cannot fix later if they are false: the identity provider
lets a different device finish the sign-in, and the CLI accepts the replayed callback.
"""

import argparse
import base64
import hmac
import http.client
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from urllib.parse import parse_qsl, urlsplit

LOOPBACK_HOSTS = {"localhost", "127.0.0.1", "::1"}
SPIKE_HOME = os.path.expanduser("~/.farloop-spike")
ADB = shutil.which("adb") or "/opt/homebrew/share/android-commandlinetools/platform-tools/adb"
ANDROID_APP = "dev.farloop.spike.loopback"


class Attempt:
    """What the authorize URL says about the login the CLI is waiting for."""

    def __init__(self, authorize_url):
        self.authorize_url = authorize_url
        parts = urlsplit(authorize_url)
        query = dict(parse_qsl(parts.query))
        redirect = urlsplit(query.get("redirect_uri", ""))
        if parts.scheme != "https":
            raise ValueError("authorize URL is not https")
        if redirect.scheme != "http" or redirect.hostname not in LOOPBACK_HOSTS or not redirect.port:
            raise ValueError("redirect_uri is not http://<loopback>:<port>")
        if not query.get("state"):
            raise ValueError("authorize URL has no state, so a callback could not be matched to it")
        self.service = parts.hostname
        self.host, self.port, self.path = redirect.hostname, redirect.port, redirect.path or "/"
        self.state = query["state"]

    def check(self, callback_url):
        """Returns None when the callback belongs to this attempt, else the reason it does not."""
        parts = urlsplit(callback_url.strip())
        try:
            port = parts.port
        except ValueError:
            return "the port is not a number"
        query = parse_qsl(parts.query, keep_blank_values=True)
        states = [value for name, value in query if name == "state"]
        if parts.scheme != "http":
            return "it is not an http:// URL"
        if parts.username or parts.password:
            return "it carries a user name or password"
        if parts.hostname not in LOOPBACK_HOSTS:
            return f"host {parts.hostname!r} is not this computer's loopback"
        if port != self.port:
            return f"port {port} is not the port this login listens on ({self.port})"
        if (parts.path or "/") != self.path:
            return f"path {parts.path!r} is not the callback path ({self.path})"
        if len(states) != 1 or not hmac.compare_digest(states[0], self.state):
            return "its state does not match the login that was started here"
        if not any(name in ("code", "error") for name, _ in query):
            return "it has neither a code nor an error"
        return None

    def replay(self, callback_url):
        """One GET against the CLI's listener; follows a redirect only back to that listener."""
        parts = urlsplit(callback_url.strip())
        target = (parts.path or "/") + ("?" + parts.query if parts.query else "")
        trail = []
        for _ in range(2):
            status, location = self._get(target)
            trail.append(f"{status}" + (f" -> {urlsplit(location).hostname}{urlsplit(location).path}" if location else ""))
            again = urlsplit(location or "")
            if status in (301, 302, 303, 307) and again.hostname in LOOPBACK_HOSTS and again.port == self.port:
                target = (again.path or "/") + ("?" + again.query if again.query else "")
            else:
                break
        return ", then ".join(trail)

    def _get(self, target):
        # Never resolve "localhost" through DNS: connect to the loopback addresses themselves.
        last_error = None
        for address in ("127.0.0.1", "::1"):
            try:
                connection = http.client.HTTPConnection(address, self.port, timeout=30)
                connection.request("GET", target, headers={"Host": f"{self.host}:{self.port}"})
                response = connection.getresponse()
                response.read()
                return response.status, response.getheader("Location")
            except OSError as error:
                last_error = error
        raise last_error


def find_authorize_url(text):
    for candidate in re.findall(r"https://[^\s\"'<>]+", text):
        try:
            return Attempt(candidate)
        except ValueError:
            continue
    return None


def listener_description(port):
    out = subprocess.run(["lsof", "-nP", f"-iTCP:{port}", "-sTCP:LISTEN", "-Fp"], capture_output=True, text=True).stdout
    pids = [line[1:] for line in out.splitlines() if line.startswith("p")]
    if not pids:
        return "nobody is listening on that port"
    command = subprocess.run(["ps", "-o", "args=", "-p", pids[0]], capture_output=True, text=True).stdout.strip()
    return f"pid {pids[0]} ({command[:60]})"


def android_start(authorize_url):
    """Hands the authorize URL to the spike app on the phone plugged in over USB."""
    subprocess.run([ADB, "shell", "run-as", ANDROID_APP, "rm", "-f", "files/captured.txt"], capture_output=True)
    encoded = base64.urlsafe_b64encode(authorize_url.encode()).decode()
    started = subprocess.run([ADB, "shell", "am", "start", "-n", f"{ANDROID_APP}/.MainActivity", "--es", "authorize_b64", encoded],
                             capture_output=True, text=True)
    if started.returncode != 0 or "Error" in started.stdout + started.stderr:
        sys.exit(f"Could not start the spike app on the phone:\n{started.stdout}{started.stderr}")


def android_wait(child, timeout=600):
    """Polls the app's private directory for the callback URL it captured."""
    deadline = time.time() + timeout
    while time.time() < deadline and child.poll() is None:
        time.sleep(1)
        out = subprocess.run([ADB, "shell", "run-as", ANDROID_APP, "cat", "files/captured.txt"], capture_output=True, text=True).stdout.strip()
        if out.startswith("http"):
            return out
    return None


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("command", nargs="+", help="'claude', or a login command after --")
    parser.add_argument("--real", action="store_true", help="claude preset: use your real Claude Code config instead of a throwaway one")
    parser.add_argument("--no-clipboard", action="store_true", help="do not touch the clipboard; print the URL and read the callback from stdin")
    parser.add_argument("--android", action="store_true", help="send the URL to the Android spike app over USB and read back what it captures")
    options = parser.parse_args()

    env = dict(os.environ)
    preset = options.command == ["claude"]
    command = ["claude", "auth", "login"] if preset else options.command
    isolated = preset and not options.real
    if isolated:
        env["CLAUDE_CONFIG_DIR"] = os.path.join(SPIKE_HOME, "claude-config")
        os.makedirs(env["CLAUDE_CONFIG_DIR"], exist_ok=True)

    # CLIs that honor BROWSER (Claude Code, gh, anything Python) hand the URL to this
    # helper instead of a local browser. Others print it, and the output is scanned.
    work = tempfile.mkdtemp(prefix="farloop-spike-")
    url_file = os.path.join(work, "url")
    opener = os.path.join(work, "opener")
    with open(opener, "w") as handle:
        handle.write('#!/bin/sh\nprintf "%s\\n" "$1" > "$FARLOOP_URL_FILE"\n')
    os.chmod(opener, 0o700)
    env.update(BROWSER=opener, FARLOOP_URL_FILE=url_file)

    print(f"Starting: {' '.join(command)}")
    child = subprocess.Popen(command, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    output = []

    def pump():
        for line in child.stdout:
            output.append(line)
    threading.Thread(target=pump, daemon=True).start()

    attempt = None
    deadline = time.time() + 30
    while attempt is None and time.time() < deadline and child.poll() is None:
        time.sleep(0.2)
        seen = (open(url_file).read() if os.path.exists(url_file) else "") + "".join(output)
        attempt = find_authorize_url(seen)
    if attempt is None:
        sys.exit("No authorize URL with a loopback redirect appeared within 30 s.\n" + "".join(output))

    print(f"\nLogin attempt seen: {attempt.service} -> http://{attempt.host}:{attempt.port}{attempt.path}")
    print(f"Waiting for the callback: {listener_description(attempt.port)}")
    if options.android:
        android_start(attempt.authorize_url)
        print("\nThe sign-in page is opening in the spike app on the phone. Sign in there.")
    elif options.no_clipboard:
        print(f"\nAuthorize URL:\n{attempt.authorize_url}\n")
    else:
        subprocess.run(["pbcopy"], input=attempt.authorize_url, text=True)
        print("\n1. The authorize URL is on the clipboard. Paste it into the browser on your phone")
        print("   (Universal Clipboard, AirDrop or a message to yourself) and sign in there.")
        print("2. The phone ends on a page that cannot load, at http://localhost… Copy that address")
        print("   from the address bar.")

    while options.android:
        callback = android_wait(child)
        problem = "nothing was captured on the phone" if callback is None else attempt.check(callback)
        if problem is None:
            print("The phone captured a callback URL.")
            break
        child.kill()
        sys.exit(f"Not replayed: {problem}.")

    while not options.android:
        try:
            typed = input("\nPress Enter when the phone's localhost URL is on the clipboard (or paste it here): ").strip()
        except EOFError:
            child.kill()
            sys.exit("\nNo callback given; login abandoned.")
        callback = typed or subprocess.run(["pbpaste"], capture_output=True, text=True).stdout.strip()
        problem = attempt.check(callback)
        if problem is None:
            break
        print(f"Not replayed: {problem}.")

    print("Callback matches the attempt. Replaying it once against the CLI's listener…")
    print(f"Listener answered: {attempt.replay(callback)}")
    try:
        child.wait(timeout=45)
    except subprocess.TimeoutExpired:
        child.kill()
    time.sleep(0.3)
    tail = [line.rstrip() for line in output if line.strip() and "http" not in line][-4:]
    print(f"CLI exited with {child.returncode}; it said: {' / '.join(tail)}")

    if isolated:
        status = subprocess.run(["claude", "auth", "status"], env=env, capture_output=True, text=True)
        print(f"claude auth status (throwaway config): {'LOGGED IN' if status.returncode == 0 else 'not logged in'}")
        subprocess.run(["claude", "auth", "logout"], env=env, capture_output=True, text=True)
        print("Throwaway login signed out again; your real Claude Code login was never touched.")


if __name__ == "__main__":
    main()
