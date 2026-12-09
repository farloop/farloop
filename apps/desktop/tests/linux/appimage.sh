#!/bin/sh
# The AppImage in a clean Debian 12 that has only what every desktop has: it starts, it
# runs the `farloop` command inside itself, and it can become the default browser. An
# AppImage cannot install a link handler, so the app writes one that points at the
# AppImage file.
#
#   apps/desktop/tests/linux/appimage.sh [folder for the pictures]
#
# Run tests/linux/build.sh first: this runs the AppImage from apps/desktop/dist.
set -eu
if [ ! -f /.dockerenv ]; then
    cd "$(dirname "$0")/../.."
    out=${1:-/tmp/farloop-appimage}
    mkdir -p "$out"
    out=$(cd "$out" && pwd)
    exec docker run --rm -v "$PWD/dist":/dist:ro -v "$PWD/tests":/tests:ro -v "$out":/out debian:12 sh /tests/linux/appimage.sh /out
fi

out=$1
failed=0
ok() { echo "ok      $1"; }
bad() { echo "FAILED  $1"; failed=1; }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }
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

export DEBIAN_FRONTEND=noninteractive
apt-get update -qq >/dev/null
# What an AppImage leaves to the system, and every desktop has: X11, fonts, sound, and
# the graphics libraries that have to match the machine's own drivers.
apt-get install -y -qq --no-install-recommends \
    libx11-6 libx11-xcb1 libxcb1 libexpat1 libfontconfig1 libfreetype6 libfribidi0 libharfbuzz0b libasound2 \
    libdrm2 libgbm1 libegl1 libgl1 libgles2 libwayland-client0 libwayland-cursor0 libwayland-egl1 >/dev/null 2>&1
# What the test itself needs.
apt-get install -y -qq --no-install-recommends xvfb openbox dbus-x11 xdotool imagemagick x11-utils procps xdg-utils libgtk-3-bin fonts-cantarell >/dev/null 2>&1

mkdir -p "$HOME/Apps"
cp /dist/farloop-*.AppImage "$HOME/Apps/Farloop.AppImage"
chmod +x "$HOME/Apps/Farloop.AppImage"
image="$HOME/Apps/Farloop.AppImage"
# A container has no FUSE to mount the image with: it unpacks itself instead.
export APPIMAGE_EXTRACT_AND_RUN=1

check "the AppImage runs" '"$image" --version | grep -q "^farloop-app 0"'
check "it passes a link on to the farloop command inside it" '"$image" open 2>&1 | grep -q "usage: farloop open"'

printf '#!/bin/sh\necho "$@" >> /tmp/opened.log\n' > /usr/local/bin/testbrowser
chmod +x /usr/local/bin/testbrowser
printf '[Desktop Entry]\nType=Application\nName=Test Browser\nExec=testbrowser %%u\nMimeType=x-scheme-handler/http;x-scheme-handler/https;text/html;\n' > /usr/share/applications/testbrowser.desktop

export DISPLAY=:99
Xvfb :99 -screen 0 1100x760x24 -nolisten tcp >/dev/null 2>&1 &
sleep 1
eval "$(dbus-launch --sh-syntax)"
export DBUS_SESSION_BUS_ADDRESS
mkdir -p "$HOME/.config/gtk-3.0"
printf '[Settings]\ngtk-font-name=Cantarell 11\n' > "$HOME/.config/gtk-3.0/settings.ini"
openbox >/dev/null 2>&1 &
sleep 0.5
xdg-settings set default-web-browser testbrowser.desktop

mkdir -p "$HOME/.local/state/farloop" && chmod 700 "$HOME/.local/state/farloop"
echo '{"first_run_done": true, "first_run_step": 5}' > "$HOME/.local/state/farloop/desktop.json"

"$image" >/tmp/app.log 2>&1 &
check "the AppImage shows its window" 'wait_for 40 xdotool search --onlyvisible --name "^Farloop$"'
check "it started the daemon from inside itself" 'wait_for 8 test -S "$HOME/.local/state/farloop/daemon.sock" && pgrep -f "usr/bin/farloop daemon --exit-with-parent" >/dev/null'
sleep 2
window=$(xdotool search --onlyvisible --name '^Farloop$' | head -1)
[ -n "$window" ] && import -frame -window "$window" "$out/linux-appimage-home.png" 2>/dev/null || true

# Settings, then the first stop after the tabs: Make Farloop the default browser…
xdotool mousemove --window "$window" 60 28 click 1; sleep 0.2
key Tab; key Right; key Right
sleep 2.5
key Tab; key Return
check "the button made Farloop the default browser" 'wait_for 12 sh -c "[ \"\$(xdg-settings get default-web-browser)\" = farloop.desktop ]"'
handler="$HOME/.local/share/applications/farloop.desktop"
check "a link handler was written for this user" '[ -f "$handler" ]'
check "that handler runs the AppImage file, not a path inside it" 'grep -qx "Exec=$image open %u" "$handler"'
xdg-open "https://example.com/from-an-appimage" >/dev/null 2>&1 || true
check "an ordinary link went through the AppImage to the browser" 'wait_for 15 grep -q "https://example.com/from-an-appimage" /tmp/opened.log'
sleep 1
[ -n "$window" ] && import -frame -window "$window" "$out/linux-appimage-settings.png" 2>/dev/null || true

# The command for a terminal: copied out of the AppImage on request. It is the stop
# after the browsers and the switch.
key Tab; key Tab; key Tab; key Return
check "Put it in ~/.local/bin copied the command out" 'wait_for 8 test -x "$HOME/.local/bin/farloop"'
check "the copied command runs by itself" '"$HOME/.local/bin/farloop" --version | grep -q "^farloop 0"'

kill "$(pgrep -x farloop-app | head -1)" 2>/dev/null || true
[ "$failed" = 0 ] && echo "All checks passed." || echo "Some checks FAILED."
exit "$failed"
