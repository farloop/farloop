#!/bin/sh
# Inside the test container: saves a picture of the Farloop window, with its frame.
#   tests/linux/shot.sh <file.png>
set -eu
window=$(xdotool search --onlyvisible --name '^Farloop$' | head -1)
if [ -z "$window" ]; then
    echo "no Farloop window is on screen" >&2
    import -window root "$1"
    exit 1
fi
import -frame -window "$window" "$1"
