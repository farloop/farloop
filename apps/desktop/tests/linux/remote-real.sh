#!/bin/sh
# Adding a remote machine on Linux, the whole way, with nothing played: the real app,
# the real daemon it starts, a relay in the same container and the terminal phone. Then
# "the machine": a second daemon in a folder of its own joins with the key copied from
# the window, and a sign-in started there reaches the same phone and comes back.
#
#   apps/desktop/tests/linux/remote-real.sh <folder for the pictures> [light|dark]
#
# Run tests/linux/build.sh first. Ends with an error if a check failed.
set -eu
if [ ! -f /.dockerenv ]; then
    cd "$(dirname "$0")/../../../.."
    mkdir -p "$1"
    out=$(cd "$1" && pwd)
    exec docker run --rm -v "$PWD":/src:ro -v farloop-desktop-target:/target:ro -v "$out":/out \
        -e DARK="$([ "${2:-light}" = dark ] && echo 1 || echo 0)" -e LOOK="${2:-light}" -w /src farloop-desktop-build \
        sh -c 'apt-get install -y -qq xclip >/dev/null 2>&1 || (apt-get update -qq >/dev/null && apt-get install -y -qq xclip >/dev/null); exec apps/desktop/tests/linux/session.sh apps/desktop/tests/linux/remote-real.sh /out'
fi

out=$1
look=${LOOK:-light}
app=/target/release/farloop-app
farloop=/target/release/farloop
export FARLOOP_HOME=/tmp/fl
machine=/tmp/fl-machine
failed=0
ok() { echo "ok      $1"; }
bad() { echo "FAILED  $1"; failed=1; }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }
shot() { sleep "${2:-0.8}"; /src/apps/desktop/tests/linux/shot.sh "$out/linux-real-$1-$look.png" || bad "picture $1"; }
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
# First run is over in this home, and pairing goes through the relay below.
echo '{"first_run_done": true, "first_run_step": 5}' > "$FARLOOP_HOME/desktop.json"
echo '{"policy":"auto","relay":"ws://127.0.0.1:8787/v1"}' > "$FARLOOP_HOME/config.json"
FARLOOP_RELAY_ADDR=127.0.0.1:8787 /target/release/farloop-relay >/tmp/relay.log 2>&1 &

"$app" >/tmp/app.log 2>&1 &
wait_for 20 xdotool search --onlyvisible --name '^Farloop$' || bad "the window came up"
check "the app started the real daemon beside it" 'wait_for 5 "$farloop" status && pgrep -f "farloop daemon --exit-with-parent" >/dev/null'

mkfifo /tmp/phone.in
"$farloop" dev phone --no-clipboard </tmp/phone.in >/tmp/phone.out 2>&1 &
exec 3>/tmp/phone.in
check "the terminal phone paired with that daemon" 'wait_for 15 grep -q "^Paired with" /tmp/phone.out'
sleep 3

# Devices: Tab reaches the tabs, the arrow moves to the second.
key Tab; key Right
shot devices 1.2
# Pair another phone, Forget this phone, then Add a remote machine.
key Tab; key Tab; key Tab; key Return
sleep 0.8
xdotool type --delay 30 "build-box"
key Return
check "the phone was really asked" 'wait_for 15 grep -q "asks to add a machine: build-box" /tmp/phone.out'
shot approve 0.8
echo add >&3
check "the phone agreed" 'wait_for 10 grep -q "^Added build-box" /tmp/phone.out || wait_for 2 grep -q "Added build-box" /tmp/phone.out'
shot key 2.2
# The key's screen opens with Copy in focus.
key Return
sleep 0.5
copied=$(xclip -o -selection clipboard 2>/dev/null || true)
setup_key=$(printf '%s\n' "$copied" | sed -n 's/^farloop join //p')
check "Copy put the install line first" 'printf "%s" "$copied" | head -1 | grep -q "^curl -fsSL https://farloop.dev/install.sh | sh$"'
check "and a whole setup key second" 'printf "%s" "$setup_key" | grep -Eq "^flkey1_[A-Za-z0-9_-]{150,}$"'
key Tab; key Return
shot devices-after 1.5
check "the daemon lists the machine" '"$farloop" remote list | grep -q "^build-box "'

# The machine: another folder, another daemon, given nothing but the key.
check "farloop join takes the key from the window" 'FARLOOP_HOME=$machine "$farloop" join "$setup_key" | grep -q "paired with Terminal phone"'
FARLOOP_HOME=$machine "$farloop" set policy phone
FARLOOP_HOME=$machine FARLOOP="$farloop" python3 /src/scripts/fake-cli.py >/tmp/cli.out 2>&1 &
check "a sign-in on the machine reached the phone under its name" 'wait_for 15 grep -q "on build-box" /tmp/phone.out'
callback=$(python3 -c 'import sys, urllib.parse as u; print(dict(u.parse_qsl(u.urlsplit(sys.argv[1]).query))["url"])' "$(grep '^https://' /tmp/phone.out | tail -1)")
echo "$callback" >&3
check "the CLI on the machine was signed in" 'wait_for 10 grep -q "fake-cli: signed in" /tmp/cli.out'
check "the key is in no file of the computer, and not in the app's output" '! grep -rqF "$setup_key" "$FARLOOP_HOME" "$HOME/.config" "$HOME/.local" /tmp/app.log 2>/dev/null'

FARLOOP_HOME=$machine "$farloop" stop >/dev/null 2>&1 || true
kill "$(pgrep -x farloop-app | head -1)" 2>/dev/null || true
cp /tmp/app.log "$out/linux-real-app-$look.log" 2>/dev/null || true
cp /tmp/phone.out "$out/linux-real-phone-$look.log" 2>/dev/null || true
[ "$failed" = 0 ] && echo "All checks passed." || echo "Some checks FAILED."
exit "$failed"
