#!/bin/sh
# Publishes the homepage: the `site` folder as it is, to Cloudflare, at farloop.dev.
#
#   scripts/site-deploy.sh
#
# Needs Node 20 or later and a Cloudflare sign-in for the account that holds the domain:
# `npx wrangler login` once on this computer, or CLOUDFLARE_API_TOKEN and
# CLOUDFLARE_ACCOUNT_ID in the environment (that is how the workflow does it).
#
# It first notes the latest release, so that the download buttons point at files that
# exist (scripts/site-release.mjs), then publishes the site and the small redirect from
# www.farloop.dev. What is served is packaging/site/wrangler.jsonc's business.
set -eu
cd "$(dirname "$0")/.."
# The tool reports how it is used to Cloudflare unless told not to.
export WRANGLER_SEND_METRICS="${WRANGLER_SEND_METRICS:-false}"

node scripts/site-release.mjs
npx --yes wrangler@4 deploy --config packaging/site/wrangler.jsonc
npx --yes wrangler@4 deploy --config packaging/site/www/wrangler.jsonc

echo "Published. Check: curl -sI https://farloop.dev/ | head -1"
