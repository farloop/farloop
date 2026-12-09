#!/bin/sh
# Adding a remote machine, on Linux, in the real app. The daemon's side of this is
# played by tests/fakedaemon.py: the app talks to it over the real socket, through the
# same code as it talks to the real daemon.
#
#   apps/desktop/tests/linux/remote-tour.sh <folder for the pictures> [light|dark]
#
# Run tests/linux/build.sh first. Ends with an error if a check failed.
set -eu
if [ ! -f /.dockerenv ]; then
    cd "$(dirname "$0")/../../../.."
    mkdir -p "$1"
    out=$(cd "$1" && pwd)
    exec docker run --rm -v "$PWD":/src:ro -v farloop-desktop-target:/target:ro -v "$out":/out \
        -e DARK="$([ "${2:-light}" = dark ] && echo 1 || echo 0)" -e LOOK="${2:-light}" -w /src farloop-desktop-build \
        sh -c 'apt-get install -y -qq xclip >/dev/null 2>&1 || (apt-get update -qq >/dev/null && apt-get install -y -qq xclip >/dev/null); exec apps/desktop/tests/linux/session.sh apps/desktop/tests/linux/remote-tour.sh /out'
fi

out=$1
look=${LOOK:-light}
app=/target/release/farloop-app
export FARLOOP_HOME=/tmp/fl
failed=0
ok() { echo "ok      $1"; }
bad() { echo "FAILED  $1"; failed=1; }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }
shot() { sleep "${2:-0.8}"; /src/apps/desktop/tests/linux/shot.sh "$out/linux-$1-$look.png" || bad "picture $1"; }
key() { xdotool key --clearmodifiers "$@"; sleep 0.25; }
wait_for() {
    limit=$1; shift
    i=0
    while ! "$@" >/dev/null 2>&1; do
        i=$((i + 1))
        [ "$i" -gt $((limit * 5)) ] && return 1
        sleep 0.2
    done
}

mkdir -p "$FARLOOP_HOME" && chmod 700 "$FARLOOP_HOME"
cat > "$FARLOOP_HOME/status.json" <<'EOF'
{"phone": "Sam's iPhone", "relay": "wss://relay.example.com/v1",
 "remotes": [{"id": "41aa", "name": "gpu-runner-2", "added": "2026-11-28T08:00:00Z"}],
 "recent": [{"at": "2026-12-02T09:58:00Z", "sign_in_host": "claude.ai", "cli": "claude auth login", "result": "accepted", "detail": ""}]}
EOF
# First run is over in this home: the window opens on its tabs.
echo '{"first_run_done": true, "first_run_step": 5}' > "$FARLOOP_HOME/desktop.json"
python3 /src/apps/desktop/tests/fakedaemon.py &
wait_for 5 test -S "$FARLOOP_HOME/daemon.sock"

"$app" >/tmp/app.log 2>&1 &
wait_for 20 xdotool search --onlyvisible --name '^Farloop$' || bad "the window came up"
check "the app left the daemon that was already answering alone" '! pgrep -f "farloop daemon" >/dev/null'
sleep 1.5

# Devices: Tab reaches the tabs, the arrow moves to the second.
key Tab; key Right
shot devices-with-remotes 1
# Pair another phone, Forget this phone, Remove from list, then Add a remote machine.
key Tab; key Tab; key Tab; key Tab; key Return
shot remote-name-empty 1
xdotool type --delay 30 "build-box"
shot remote-name 0.4
key Return
shot remote-approve 1.2
check "the phone was asked through the daemon" 'grep -q "^remote$" "$FARLOOP_HOME/asked.log"'
sleep 2.5
shot remote-key 0.6
# The key's screen opens with Copy in focus.
key Return
shot remote-key-copied 0.5
copied=$(xclip -o -selection clipboard 2>/dev/null || true)
check "Copy put both lines on the clipboard" '[ "$(printf "%s\n" "$copied" | wc -l)" = 2 ] && printf "%s" "$copied" | head -1 | grep -q "^curl -fsSL https://farloop.dev/install.sh | sh$"'
check "the copy holds the whole key" 'printf "%s" "$copied" | tail -1 | grep -Eq "^farloop join flkey1_[A-Za-z0-9_-]{150,}$"'
check "the window shows the key shortened" '! grep -q "flkey1_" /tmp/app.log'
key Tab; key Return
shot devices-after-adding 1.2
check "the key is not in any file of the app" '! grep -rq "flkey1_" "$FARLOOP_HOME" "$HOME/.config" "$HOME/.local" 2>/dev/null'

# Declined on the phone.
cat > "$FARLOOP_HOME/remote.json" <<'EOF'
[[0.2, {"event": "asking", "phone": "Sam's iPhone", "expires_in_seconds": 300}],
 [1.5, {"event": "error", "message": "it was declined on Sam's iPhone"}]]
EOF
key Return
xdotool type --delay 30 "build-box-2"
key Return
shot remote-declined 3

# Given up from the window while the phone is asked: the daemon has to hear of it.
cat > "$FARLOOP_HOME/remote.json" <<'EOF'
[[0.2, {"event": "asking", "phone": "Sam's iPhone", "expires_in_seconds": 300}],
 [60, {"event": "error", "message": "the phone did not answer in time"}]]
EOF
key Return
sleep 1.2
key Escape
check "giving up closed the connection, which takes the question back" 'wait_for 5 grep -q "^gave-up$" "$FARLOOP_HOME/asked.log"'

# Remove from list, for the machine added last: one stop back from the button that
# opened the dialog.
key shift+Tab; key Return
check "Remove from list reached the daemon" 'wait_for 5 grep -q "^forget_remote$" "$FARLOOP_HOME/asked.log"'
shot devices-after-removing 1.5

kill "$(pgrep -x farloop-app | head -1)" 2>/dev/null || true
cp /tmp/app.log "$out/linux-remote-app-$look.log" 2>/dev/null || true
[ "$failed" = 0 ] && echo "All checks passed." || echo "Some checks FAILED."
exit "$failed"
