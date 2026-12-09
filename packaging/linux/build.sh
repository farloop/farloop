#!/bin/sh
# Builds static Linux binaries of farloop and farloop-relay with Docker, for the
# architecture Docker runs (pass --platform linux/amd64 or linux/arm64 as the first
# argument for the other). They land in dist/linux-<arch>/ and need nothing installed.
# FARLOOP_DEFAULT_RELAY, if set, is built in as the relay pairing goes through by default.
set -eu
cd "$(dirname "$0")/../.."
platform="${1:-}"
arch=$(docker run --rm ${platform:+--platform "${platform#--platform }"} alpine:3 uname -m)
out="dist/linux-$arch"
mkdir -p "$out"
docker run --rm ${platform:+--platform "${platform#--platform }"} \
    -v "$PWD":/src:ro -v "$PWD/$out":/out -v farloop-musl-cargo:/usr/local/cargo/registry -v "farloop-musl-target-$arch":/target \
    -e CARGO_TARGET_DIR=/target -e FARLOOP_DEFAULT_RELAY="${FARLOOP_DEFAULT_RELAY:-}" -w /src rust:1-alpine \
    sh -c 'apk add --no-cache musl-dev >/dev/null && cargo build --release --locked -p farloop -p farloop-relay && cp /target/release/farloop /target/release/farloop-relay /out/'
ls -l "$out"
