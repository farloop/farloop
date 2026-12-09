"""Stands in for the farloop daemon, so that every state of the app can be looked at.

It answers on $FARLOOP_HOME/daemon.sock, one JSON object per line, as the real daemon
does. The app does not start the real daemon when something already answers there.

What it says comes from files in $FARLOOP_HOME that a test writes and rewrites:

  status.json   merged over a plain "nothing paired" status. A waiting sign-in given
                with "since" (a time in seconds) gets its "seconds" from the clock.
  pair.json     what a `pair` request is answered with: a list of [seconds to wait, event].
  remote.json   the same for a `remote` request.

Without those two files a pairing and a remote machine go well: a code after half a
second and "paired" five seconds later; the phone asked at once and a key three seconds
later. `set`, `unpair` and `forget_remote` change what later `status` answers say.

It also writes what it was asked, one word per line, to $FARLOOP_HOME/asked.log, with
"gave-up" when a connection closed before its answer. No key or code is written there.
"""
import json, os, select, signal, socket, sys, threading, time

home = os.environ["FARLOOP_HOME"]
path = os.path.join(home, "daemon.sock")
lock = threading.Lock()
changed = {}  # what `set` and the like changed, over status.json
remotes = None  # the list of remote machines, once it differs from status.json
MADE_UP_KEY = "flkey1_" + "Zm9yLXBpY3R1cmVzLW9ubHktbm90LWEta2V5" * 8
MADE_UP_CODE = "https://farloop.dev/pair#v=1&r=wss%3A%2F%2Frelay.example.com%2Fv1&k=" + "Zm9yLXBpY3R1cmVzLW9ubHk" * 3 + "&s=" + "bWFkZS11cA" * 4


def read(name, fallback):
    try:
        with open(os.path.join(home, name)) as file:
            return json.load(file)
    except (OSError, ValueError):
        return fallback


def note(word):
    with lock, open(os.path.join(home, "asked.log"), "a") as file:
        file.write(word + "\n")


def status():
    answer = {"event": "status", "version": "0.1.0", "policy": "auto", "waiting": [], "recent": [], "remotes": []}
    answer.update(read("status.json", {}))
    with lock:
        answer.update(changed)
        if remotes is not None:
            answer["remotes"] = list(remotes)
    for key in [key for key, value in answer.items() if value is None]:
        del answer[key]
    for login in answer["waiting"]:
        if "since" in login:
            login["seconds"] = int(time.time() - login.pop("since"))
    return answer


def gone(connection):
    """Whether the other side closed the connection."""
    readable, _, _ = select.select([connection], [], [], 0)
    if not readable:
        return False
    try:
        return connection.recv(1, socket.MSG_PEEK) == b""
    except OSError:
        return True


def play(connection, say, script):
    """Sends each event after its wait. Returns False when the other side gave up."""
    for wait, event in script:
        until = time.time() + wait
        while time.time() < until:
            if gone(connection):
                return False
            time.sleep(0.05)
        say(event)
    return True


def serve(connection):
    global remotes
    with connection, connection.makefile("rwb") as stream:
        line = stream.readline()
        if not line:
            return
        request = json.loads(line)
        op = request.get("op")
        note(op or "?")

        def say(event):
            stream.write(json.dumps(event).encode() + b"\n")
            stream.flush()

        try:
            if op == "status":
                say(status())
            elif op == "set":
                with lock:
                    for key in ("policy", "browser", "relay"):
                        if key in request:
                            changed[key] = request[key] or None
                    if request.get("relay") == "tunnel":
                        changed["relay"] = None
                        changed["tunnel"] = {"state": "waiting"}
                say({"event": "done"})
            elif op == "pair":
                phone = read("phone.json", "Sam's iPhone")
                script = read("pair.json", [
                    [0.5, {"event": "pairing_code", "code": MADE_UP_CODE, "expires_in_seconds": 120, "relay": status().get("relay", "wss://relay.example.com/v1"), "hosted": False}],
                    [5, {"event": "paired", "phone": phone}],
                ])
                if not play(connection, say, script):
                    return note("gave-up")
                if script and script[-1][1].get("event") == "paired":
                    with lock:
                        changed["phone"] = script[-1][1]["phone"]
            elif op == "unpair":
                with lock:
                    changed["phone"] = None
                    changed["phone_problem"] = None
                say({"event": "done"})
            elif op == "remote":
                now = status()
                name = request.get("name", "")
                script = read("remote.json", None)
                if script is None:
                    if not now.get("phone"):
                        script = [[0.1, {"event": "error", "message": "no phone is paired"}]]
                    else:
                        script = [
                            [0.2, {"event": "asking", "phone": now["phone"], "expires_in_seconds": 300}],
                            [3, {"event": "setup_key", "key": MADE_UP_KEY, "name": name}],
                        ]
                if not play(connection, say, script):
                    return note("gave-up")
                if script and script[-1][1].get("event") == "setup_key":
                    with lock:
                        remotes = list(now["remotes"]) + [{"id": "%08x" % (int(time.time() * 1000) & 0xFFFFFFFF), "name": name, "added": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}]
            elif op == "forget_remote":
                now = status()
                with lock:
                    remotes = [remote for remote in now["remotes"] if remote["id"] != request.get("id")]
                say({"event": "done"})
            elif op == "stop":
                say({"event": "done"})
                os.remove(path)
                os._exit(0)
            else:
                say({"event": "error", "message": "the stand-in daemon does not know this request"})
        except (BrokenPipeError, ConnectionResetError):
            note("gave-up")


if os.path.exists(path):
    os.remove(path)
server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
server.bind(path)
server.listen(16)
signal.signal(signal.SIGTERM, lambda *_: (os.path.exists(path) and os.remove(path), sys.exit(0)))
while True:
    connection, _ = server.accept()
    threading.Thread(target=serve, args=(connection,), daemon=True).start()
