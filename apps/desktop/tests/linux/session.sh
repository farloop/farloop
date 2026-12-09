#!/bin/sh
# Inside the test container: a display in memory, a session bus and a small window
# manager, then whatever command is given. This is the least a Linux desktop is made of.
#
#   tests/linux/session.sh <command…>
#
# DARK=1 asks GTK, and with it the web view, for the dark look.
set -eu
export DISPLAY=:99
Xvfb :99 -screen 0 1100x760x24 -nolisten tcp >/dev/null 2>&1 &
sleep 1
eval "$(dbus-launch --sh-syntax)"
export DBUS_SESSION_BUS_ADDRESS
# The font a GNOME desktop uses, so that the pictures look like one.
mkdir -p "$HOME/.config/gtk-3.0"
printf '[Settings]\ngtk-font-name=Cantarell 11\ngtk-application-prefer-dark-theme=%s\n' "${DARK:-0}" > "$HOME/.config/gtk-3.0/settings.ini"
[ "${DARK:-0}" = 1 ] && export GTK_THEME=Adwaita:dark
openbox >/dev/null 2>&1 &
sleep 0.5
exec "$@"
