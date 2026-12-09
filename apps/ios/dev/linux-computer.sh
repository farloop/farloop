#!/bin/sh
# Plays the computer (the Farloop daemon and scripts/fake-cli.py) in a Linux container,
# so that the whole loop can be tried with the iOS simulator on one Mac.
#
# Why: the simulator shares the Mac's loopback. A CLI on the same Mac already listens on
# the redirect port, so the app cannot listen on it (it says so and denies), and the
# daemon treats two listeners on one port as none. With a real phone the two loopbacks
# are different machines. A container gives the computer's side a loopback of its own.
#
#   scripts/dev-stack.sh                          in another terminal, for its relay
#   apps/ios/dev/linux-computer.sh up             build the image and start the daemon
#   apps/ios/dev/linux-computer.sh pair           print a pairing code, wait for the phone
#   apps/ios/dev/linux-computer.sh login          scripts/fake-cli.py; also --consent, --device
#   apps/ios/dev/linux-computer.sh down
#
# The daemon reaches the Mac's relay at ws://127.0.0.1:8787/v1 through a forward inside the
# container, so the pairing code names the address the simulator can reach too. During
# `login --consent`, the Mac's 127.0.0.1:8765 leads to the demo consent page in the
# container, because that is where the simulator's browser looks for it.
# FARLOOP_RELAY_PORT picks another relay port. FARLOOP_COMPUTER_NAME gives the computer
# another name than linux-box (the app shows a computer under its host name).
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
name=farloop-ios-computer
port="${FARLOOP_RELAY_PORT:-8787}"
host="${FARLOOP_COMPUTER_NAME:-linux-box}"

case "${1:-}" in
up)
    docker build -f "$here/computer.Dockerfile" -t "$name" "$here/../../.."
    docker rm -f "$name" >/dev/null 2>&1 || true
    docker run -d --name "$name" --hostname "$host" --add-host host.docker.internal:host-gateway \
        -p 127.0.0.1::8766 "$name" sh -c "
            socat TCP-LISTEN:$port,bind=127.0.0.1,fork,reuseaddr TCP:host.docker.internal:$port &
            socat TCP-LISTEN:8766,fork,reuseaddr TCP:127.0.0.1:8765 &
            farloop daemon &
            sleep 1
            farloop set relay ws://127.0.0.1:$port/v1
            farloop set policy phone
            wait" >/dev/null
    sleep 2
    docker exec "$name" farloop status
    ;;
pair)
    docker exec "$name" farloop pair --text
    ;;
login)
    shift
    case " $* " in
    *" --consent "*)
        python3 "$here/forward.py" "$(docker port "$name" 8766/tcp | head -1 | sed 's/.*://')" &
        forward=$!
        trap 'kill $forward 2>/dev/null' EXIT INT TERM
        sleep 1
        kill -0 $forward 2>/dev/null || exit 1
        ;;
    esac
    docker exec "$name" python3 /opt/farloop/scripts/fake-cli.py "$@"
    ;;
down)
    docker rm -f "$name" >/dev/null
    ;;
*)
    echo "usage: $0 up | pair | login [--consent|--device] | down" >&2
    exit 2
    ;;
esac
