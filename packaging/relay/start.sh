#!/bin/sh
# Starts the relay in its container as the unprivileged user `relay`.
#
# A volume can arrive owned by root: Fly.io's do, and so does a folder mounted from the
# host. The relay could then not write its state file, and it would lose the push
# registrations at every restart without saying so. So the container starts as root for
# one thing only, to hand /data to the relay's user, and then becomes that user.
#
# Started as another user already (`docker run --user`), it changes nothing.
set -eu
if [ "$(id -u)" = 0 ]; then
    chown relay /data
    exec su-exec relay "$@"
fi
exec "$@"
