#!/bin/sh
# Publishes the relay to Fly.io. Fly builds the image on its own builders from this
# checkout's Dockerfile: nothing is built here, and no image is uploaded from here.
#
#   scripts/relay-deploy.sh
#
# Needs `fly auth login` once on this computer, or FLY_API_TOKEN in the environment.
# See packaging/relay/README.md, "On Fly.io".
set -eu
cd "$(dirname "$0")/.."
# One machine and no spare: the relay's mailboxes are in memory, so two machines would
# each hold half of them.
flyctl deploy --config packaging/relay/fly.toml --ha=false "$@"
echo "Published. Check: curl -s https://relay.farloop.dev/healthz"
