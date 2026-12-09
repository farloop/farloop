#!/bin/sh
# The .deb in a clean Debian 12: it installs with what it says it needs, the files land,
# the `farloop` command works, the app starts, and the default-browser switch does what
# it says, checked with xdg-settings.
#
#   apps/desktop/tests/linux/install.sh [folder for the pictures]
#
# Run tests/linux/build.sh first: this installs the .deb from apps/desktop/dist.
set -eu
if [ ! -f /.dockerenv ]; then
    cd "$(dirname "$0")/../.."
    out=${1:-/tmp/farloop-install}
    mkdir -p "$out"
    out=$(cd "$out" && pwd)
    exec docker run --rm -v "$PWD/dist":/dist:ro -v "$PWD/tests":/tests:ro -v "$out":/out debian:12 sh /tests/linux/install.sh /out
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
# The package alone first: apt has to find everything it depends on by itself.
if apt-get install -y -qq --no-install-recommends /dist/farloop-*.deb >/tmp/install.log 2>&1; then ok "apt installed the package with its dependencies"; else bad "apt installed the package"; tail -20 /tmp/install.log; fi
# Then what the test itself needs: a display in memory, a window manager, a camera.
apt-get install -y -qq --no-install-recommends xvfb openbox dbus-x11 xdotool imagemagick x11-utils desktop-file-utils fonts-cantarell procps >/dev/null 2>&1

check "the app is at /usr/bin/farloop-app" '[ -x /usr/bin/farloop-app ]'
check "the command is at /usr/bin/farloop" '[ -x /usr/bin/farloop ]'
check "a terminal finds the command, and it runs" 'farloop --version | grep -q "^farloop 0"'
check "the launcher is installed and valid" 'desktop-file-validate /usr/share/applications/farloop-app.desktop'
check "the launcher is shown as Farloop and starts the app" 'grep -q "^Name=Farloop$" /usr/share/applications/farloop-app.desktop && grep -q "^Exec=farloop-app$" /usr/share/applications/farloop-app.desktop'
check "the link handler is installed and valid" 'desktop-file-validate /usr/share/applications/farloop.desktop'
check "the link handler runs the command" 'grep -q "^Exec=farloop open %u$" /usr/share/applications/farloop.desktop'
check "the systemd user unit is installed and runs the installed command" 'grep -q "^ExecStart=/usr/bin/farloop daemon$" /usr/lib/systemd/user/farloop.service'
check "the icon is installed" '[ -f /usr/share/icons/hicolor/128x128/apps/farloop-app.png ]'

# A stand-in for the person's browser: it writes down what it is asked to open.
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

# First run is taken as finished, so that the window opens on its tabs. This is the
# folder the app and the daemon use when nothing else is said.
mkdir -p "$HOME/.local/state/farloop" && chmod 700 "$HOME/.local/state/farloop"
echo '{"first_run_done": true, "first_run_step": 5}' > "$HOME/.local/state/farloop/desktop.json"

farloop-app >/tmp/app.log 2>&1 &
check "the installed app shows its window" 'wait_for 25 xdotool search --onlyvisible --name "^Farloop$"'
check "it started the installed command as its daemon" 'wait_for 5 farloop status && pgrep -f "^/usr/bin/farloop daemon --exit-with-parent" >/dev/null'
sleep 2
window=$(xdotool search --onlyvisible --name '^Farloop$' | head -1)
import -frame -window "$window" "$out/linux-installed-home.png" 2>/dev/null || true

# Settings: a click where nothing is, Tab to the tabs, two arrows to the third.
xdotool mousemove --window "$window" 60 28 click 1; sleep 0.2
key Tab; key Right; key Right
sleep 2.5
import -frame -window "$window" "$out/linux-installed-settings.png" 2>/dev/null || true
# The first stop after the tabs: Make Farloop the default browser…
key Tab; key Return
check "the button made Farloop the default browser" 'wait_for 10 sh -c "[ \"\$(xdg-settings get default-web-browser)\" = farloop.desktop ]"'
check "both kinds of link go to Farloop" '[ "$(xdg-mime query default x-scheme-handler/http)" = farloop.desktop ] && [ "$(xdg-mime query default x-scheme-handler/https)" = farloop.desktop ]'
check "the installed handler was used, and none was written for the user" '[ ! -e "$HOME/.local/share/applications/farloop.desktop" ]'
check "the daemon was told where ordinary links go" 'wait_for 8 sh -c "farloop status | grep -q testbrowser.desktop"'
xdg-open "https://example.com/after-install" >/dev/null 2>&1 || true
check "an ordinary link went through Farloop to the browser" 'wait_for 8 grep -q "https://example.com/after-install" /tmp/opened.log'
sleep 1
import -frame -window "$window" "$out/linux-installed-settings-default.png" 2>/dev/null || true
key Return
check "the same button gave the default back" 'wait_for 10 sh -c "[ \"\$(xdg-settings get default-web-browser)\" = testbrowser.desktop ]"'
check "the daemon was told to use the system's default again" 'wait_for 8 sh -c "! farloop status | grep -q testbrowser.desktop"'

kill "$(pgrep -x farloop-app | head -1)"
sleep 2.5
check "the daemon ended with the app" '! pgrep -f "farloop daemon" >/dev/null'
apt-get remove -y -qq farloop-app >/dev/null 2>&1
check "removing the package took its files away" '[ ! -e /usr/bin/farloop ] && [ ! -e /usr/bin/farloop-app ] && [ ! -e /usr/share/applications/farloop.desktop ]'

[ "$failed" = 0 ] && echo "All checks passed." || echo "Some checks FAILED."
exit "$failed"
