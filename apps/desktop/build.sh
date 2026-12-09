#!/bin/sh
# Builds the app for the system this runs on, with the `farloop` command beside it.
# No installer is made: package.sh does that.
#
#   apps/desktop/build.sh [--release] [--cli <farloop program>] [--prepare]
#
# --release  an optimised build (default: a debug build)
# --cli      put this `farloop` beside the app instead of building one
# --prepare  only put the files in place that the build expects, and stop
#
# The result is target/<debug|release>/farloop-app, with `farloop` next to it. Run it
# with FARLOOP_HOME set to a short folder of its own to keep clear of a real setup.
# CARGO_TARGET_DIR, if set, has to be a full path: two builds in two folders use it.
set -eu
cd "$(dirname "$0")"

cli=""
profile="debug"
prepare=""
while [ $# -gt 0 ]; do
    case "$1" in
    --release) profile="release"; shift ;;
    --cli) cli="$2"; shift 2 ;;
    --prepare) prepare=1; shift ;;
    *) echo "unknown option: $1" >&2; exit 1 ;;
    esac
done
flag=""
[ "$profile" = release ] && flag="--release"

triple=$(rustc --print host-tuple)
exe=""
case "$triple" in *windows*) exe=.exe ;; esac

# The `farloop` command, where Tauri looks for it: bin/farloop-<triple>.
mkdir -p bin
if [ -z "$cli" ]; then
    (cd ../.. && cargo build $flag --locked -p farloop)
    cli="${CARGO_TARGET_DIR:-../../target}/$profile/farloop$exe"
fi
cp "$cli" "bin/farloop-$triple$exe"
# On Windows the link handler ships too: Windows starts it with each clicked link once
# Farloop is the default browser. It is built with the command, and sits beside it.
if [ -n "$exe" ]; then
    cp "$(dirname "$cli")/farloop-open$exe" "bin/farloop-open-$triple$exe"
fi

# The link handler and the systemd unit, as the Linux packages carry them. There is one
# source for both: packaging/linux. In a package the command is in /usr/bin.
mkdir -p gen/linux
cp ../../packaging/linux/farloop.desktop gen/linux/farloop.desktop
sed 's|^ExecStart=.*|ExecStart=/usr/bin/farloop daemon|; s|^#   cp packaging/linux/farloop.service.*|#   (installed by the Farloop package in /usr/lib/systemd/user)|' \
    ../../packaging/linux/farloop.service > gen/linux/farloop.service

[ -n "$prepare" ] && exit 0
cargo build $flag --locked
echo "Built: ${CARGO_TARGET_DIR:-$(pwd)/target}/$profile/farloop-app$exe"
