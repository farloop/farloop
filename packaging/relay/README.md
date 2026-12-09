# Running the relay

The relay holds sealed envelopes for at most ten minutes and reads none of them. It needs
very little: any small Linux server with Docker will do.

## On a server

1. Point a DNS record at the server, for example `relay.example.com`. Ports 80 and 443
   must be open: Caddy uses them to get a certificate and to serve.
2. Copy this repository to the server, then in `packaging/relay`:

   ```sh
   cp env.example .env        # set RELAY_DOMAIN
   docker compose up -d --build
   ```

3. Check it: `curl https://relay.example.com/healthz` answers `ok`.
4. Use it: `farloop set relay wss://relay.example.com/v1`, then `farloop pair`.

The apps use `wss://relay.farloop.dev/v1` when a person has chosen nothing else. That
relay runs on Fly.io (next section). A fork that wants another default builds with
`FARLOOP_DEFAULT_RELAY=wss://relay.example.com/v1`.

## On Fly.io

No server to look after: one small machine that is never stopped, and a 1 GB disk for
`/data`. Fly ends TLS, so Caddy is not used. The settings are in `fly.toml`.

1. Once: `fly auth login`, then `fly apps create farloop-relay`. Another name goes in
   `fly.toml` too.
2. `scripts/relay-deploy.sh`. Fly builds the image from the Dockerfile on its own
   builders, and the first run makes the disk.
3. Once: `fly certs add relay.example.com -a farloop-relay`, then add the DNS record it
   names. At Cloudflare the record must be "DNS only": Fly cannot get a certificate
   through Cloudflare's proxy.
4. Check it: `curl https://relay.example.com/healthz` answers `ok`.

`.github/workflows/relay.yml` does step 2 when the relay's code changes on `main`, once
the repository has the secret `FLY_API_TOKEN` (`fly tokens create deploy -a farloop-relay`).

One machine, always. The mailboxes are in memory, so a second machine would hold half of
them: the script passes `--ha=false`, and nothing should scale the app up.

## Push

Without push settings the relay still carries sign-ins, and phones get them when the app
is opened. To wake the phones, put the key files in `secrets/` and uncomment the matching
lines in `.env` (see `env.example`), then `docker compose up -d`. The relay runs as an
unprivileged user: the key files must be readable by others (`chmod 644`), and the folder
is mounted read-only. The relay's log says at start which push services it has.

The container starts as root for one thing, to give `/data` to that user when the volume
arrives owned by root (`start.sh`), and then becomes that user.

A push says only "open Farloop". It never names a site, a computer or a command.

## What it keeps

In memory: sealed envelopes, for ten minutes at most, under mailbox IDs that are hashes.
On disk (`/data/push.json` in the `relay-data` volume): which push token belongs to which
mailbox ID, so that a restart does not silence the phones. Nothing else is stored, and the
relay writes no log of connections. Caddy and the hosting provider see IP addresses, as
any web server does.

## Updating

On a server: `git pull && docker compose up -d --build`. On Fly.io:
`scripts/relay-deploy.sh`. Sign-ins under way at that moment are lost; phones and
computers reconnect by themselves.
