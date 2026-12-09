#!/bin/sh
# The app on Linux, for real: runs it inside the test container on a display in memory,
# against the real daemon, a relay in the same container and the terminal phone, and
# saves pictures of the window on the way. It is driven with the keyboard only.
#
#   apps/desktop/tests/linux/tour.sh <folder for the pictures> [light|dark]
#
# Run tests/linux/build.sh first: this uses what it built. What is checked is printed
# as "ok …" or "FAILED …", and the script ends with an error if anything failed.
set -eu
if [ ! -f /.dockerenv ]; then
    # On the computer with Docker: go inside.
    cd "$(dirname "$0")/../../../.."
    mkdir -p "$1"
    out=$(cd "$1" && pwd)
    exec docker run --rm -v "$PWD":/src:ro -v farloop-desktop-target:/target:ro -v "$out":/out \
        -e DARK="$([ "${2:-light}" = dark ] && echo 1 || echo 0)" -e LOOK="${2:-light}" -w /src farloop-desktop-build \
        apps/desktop/tests/linux/session.sh apps/desktop/tests/linux/tour.sh /out
fi

out=$1
look=${LOOK:-light}
app=/target/release/farloop-app
farloop=/target/release/farloop
export FARLOOP_HOME=/tmp/fl
failed=0
ok() { echo "ok      $1"; }
bad() { echo "FAILED  $1"; failed=1; }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }
shot() { sleep "${2:-0.8}"; /src/apps/desktop/tests/linux/shot.sh "$out/linux-$1-$look.png" || bad "picture $1"; }
key() { xdotool key --clearmodifiers "$@"; sleep 0.25; }
# A click on the window's top left corner, where nothing is: the next Tab then reaches
# the first thing in the window, the tabs.
top() { xdotool mousemove --window "$(xdotool search --onlyvisible --name '^Farloop$' | head -1)" 60 28 click 1; sleep 0.2; }
wait_for() { # wait_for <seconds> <command…>: until the command succeeds
    limit=$1; shift
    i=0
    while ! "$@" >/dev/null 2>&1; do
        i=$((i + 1))
        [ "$i" -gt $((limit * 5)) ] && return 1
        sleep 0.2
    done
}

# A stand-in for the person's browser: it writes down what it is asked to open.
cat > /usr/local/bin/testbrowser <<'EOF'
#!/bin/sh
echo "$@" >> /tmp/opened.log
EOF
chmod +x /usr/local/bin/testbrowser
cat > /usr/share/applications/testbrowser.desktop <<'EOF'
[Desktop Entry]
Type=Application
Name=Test Browser
Exec=testbrowser %u
MimeType=x-scheme-handler/http;x-scheme-handler/https;text/html;
EOF
cat > /usr/share/applications/otherbrowser.desktop <<'EOF'
[Desktop Entry]
Type=Application
Name=Other Browser
Exec=testbrowser --other %u
MimeType=x-scheme-handler/http;x-scheme-handler/https;text/html;
EOF
xdg-settings set default-web-browser testbrowser.desktop
check "the stand-in browser is the default before Farloop" '[ "$(xdg-settings get default-web-browser)" = testbrowser.desktop ]'

# A relay in the same container, as scripts/dev-stack.sh runs one.
FARLOOP_RELAY_ADDR=127.0.0.1:8787 /target/release/farloop-relay >/tmp/relay.log 2>&1 &

"$app" >/tmp/app.log 2>&1 &
wait_for 20 xdotool search --onlyvisible --name '^Farloop$' || bad "the window came up"
check "the app started the daemon beside it" 'wait_for 5 "$farloop" status'
check "that daemon follows the app" 'pgrep -f "farloop daemon --exit-with-parent" >/dev/null'
"$farloop" set relay ws://127.0.0.1:8787/v1

# First run, step by step. Tab reaches the one button of a step; Return presses it.
shot first-run-1 1.5
key Tab; key Return
shot first-run-2 1.2
key Return
# Step 3 shows the pairing code. It is read back from the picture, as a phone would.
sleep 2.5
shot first-run-3 0.5
code=$(zbarimg --raw -q "$out/linux-first-run-3-$look.png" 2>/dev/null | head -1 || true)
check "the pairing code on screen can be scanned" '[ -n "$code" ]'
mkfifo /tmp/phone.in
"$farloop" dev phone "$code" --no-clipboard </tmp/phone.in >/tmp/phone.out 2>&1 &
exec 3>/tmp/phone.in
check "the terminal phone paired with the code from the window" 'wait_for 15 grep -q "^Paired with" /tmp/phone.out'
shot first-run-3-paired 2.2
# The keyboard is already at Continue: it follows each step to its button.
key Return
shot first-run-4 1.2
key Return
check "the button made Farloop the default browser" 'wait_for 8 sh -c "[ \"\$(xdg-settings get default-web-browser)\" = farloop.desktop ]"'
check "the link handler was written for this user" '[ -f "$HOME/.local/share/applications/farloop.desktop" ]'
check "the window moved on to the last step" 'wait_for 10 grep -q "\"first_run_step\": 5" "$FARLOOP_HOME/desktop.json"'
shot first-run-5 1.2
key Return
wait_for 5 grep -q '"first_run_done": true' "$FARLOOP_HOME/desktop.json" || true
shot home 1.5
check "first run is remembered as finished" 'grep -q "\"first_run_done\": true" "$FARLOOP_HOME/desktop.json"'
check "the daemon was told where ordinary links go" '"$farloop" status | grep -q "testbrowser.desktop"'

# An ordinary link, the way any program opens one: it has to reach the browser.
xdg-open "https://example.com/ordinary" >/dev/null 2>&1 || true
check "an ordinary link went on to the browser" 'wait_for 6 grep -q "https://example.com/ordinary" /tmp/opened.log'

# A real sign-in: the stand-in CLI asks, the phone gets it, the answer comes back.
FARLOOP="$farloop" python3 /src/scripts/fake-cli.py >/tmp/cli.out 2>&1 &
check "the sign-in reached the phone" 'wait_for 15 grep -q "^https://" /tmp/phone.out'
shot home-waiting 2.4
callback=$(python3 -c 'import sys, urllib.parse as u; print(dict(u.parse_qsl(u.urlsplit(sys.argv[1]).query))["url"])' "$(grep '^https://' /tmp/phone.out | tail -1)")
echo "$callback" >&3
check "the CLI was signed in" 'wait_for 10 grep -q "fake-cli: signed in" /tmp/cli.out'
shot home-signed-in 2.6
shot home-after 3

# The other tabs. Finishing first run left the keyboard on the tabs; the arrows move
# between them.
key Right
shot devices 1
key Right
shot settings 1.2
# "Open at login" is the third stop after the tabs: the button, the browsers, the switch.
key Tab; key Tab; key Tab; key space
check "Open at login wrote an autostart entry" 'wait_for 5 sh -c "ls \"\$HOME\"/.config/autostart/*.desktop"'
check "that entry starts the app in the background" 'grep -q -- "--background" "$HOME"/.config/autostart/*.desktop'
window=$(xdotool search --onlyvisible --name '^Farloop$' | head -1)
xdotool mousemove --window "$window" 360 330 click --repeat 12 --delay 30 5
shot settings-lower 1

# Closing the window keeps the app; starting it again shows the window of the same copy.
before=$(pgrep -x farloop-app | head -1)
key alt+F4
sleep 1
check "closing the window hid it" '! xdotool search --onlyvisible --name "^Farloop$" >/dev/null 2>&1'
check "the app kept running" '[ "$(pgrep -x farloop-app | head -1)" = "$before" ]'
timeout 10 "$app" >/dev/null 2>&1 || true
check "starting it again showed the same copy" 'wait_for 8 xdotool search --onlyvisible --name "^Farloop$" && [ "$(pgrep -x farloop-app | wc -l)" = 1 ]'

# Giving the default back, from Settings: the button is the first stop after the tabs.
top
key Tab; key Tab; key Return
check "the button gave the default back to the browser" 'wait_for 8 sh -c "[ \"\$(xdg-settings get default-web-browser)\" = testbrowser.desktop ]"'
shot settings-given-back 1

kill "$(pgrep -x farloop-app | head -1)"
sleep 2.5
check "the daemon the app started ended with it" '! pgrep -f "farloop daemon --exit-with-parent" >/dev/null'

cp /tmp/app.log "$out/linux-app-$look.log" 2>/dev/null || true
[ "$failed" = 0 ] && echo "All checks passed." || echo "Some checks FAILED."
exit "$failed"
