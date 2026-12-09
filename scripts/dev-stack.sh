#!/bin/sh
# Runs a relay and a daemon on this Mac for trying the phone apps, apart from any real
# Farloop setup: its files live in /tmp/farloop-dev. Ctrl-C stops both.
#
#   scripts/dev-stack.sh            then, in another terminal:
#   export FARLOOP_HOME=/tmp/farloop-dev
#   target/debug/farloop pair --text      # a pairing code to paste into a simulator
#   scripts/fake-cli.py --consent         # a login to approve on the phone
set -eu
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cargo build --quiet -p farloop -p farloop-relay
export FARLOOP_HOME=/tmp/farloop-dev FARLOOP_RELAY_ADDR=127.0.0.1:8787
rm -rf "$FARLOOP_HOME"
target/debug/farloop-relay &
relay=$!
target/debug/farloop daemon &
daemon=$!
trap 'kill $relay $daemon 2>/dev/null; rm -rf "$FARLOOP_HOME"' EXIT INT TERM
sleep 1
target/debug/farloop set relay ws://127.0.0.1:8787/v1
target/debug/farloop set policy phone
echo "Relay on ws://127.0.0.1:8787/v1, daemon in $FARLOOP_HOME. Logins always go to the phone."
echo "Android emulator: adb reverse tcp:8787 tcp:8787 && adb reverse tcp:8765 tcp:8765"
wait
