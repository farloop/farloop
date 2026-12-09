#!/bin/sh
# On a computer with Docker: builds the Linux packages inside the test image, for the
# architecture Docker runs. They land in apps/desktop/dist. The first run takes a
# while: it builds the image (tests/linux/Dockerfile) and every dependency.
#
#   apps/desktop/tests/linux/build.sh [options for package.sh]
set -eu
cd "$(dirname "$0")/../../../.."
docker build -q -t farloop-desktop-build apps/desktop/tests/linux >/dev/null
docker run --rm \
    -v "$PWD":/src -v farloop-desktop-cargo:/usr/local/cargo/registry -v farloop-desktop-target:/target \
    -e CARGO_TARGET_DIR=/target -e APPIMAGE_EXTRACT_AND_RUN=1 -e FARLOOP_TAG="${FARLOOP_TAG:-}" -e FARLOOP_DEFAULT_RELAY="${FARLOOP_DEFAULT_RELAY:-}" \
    -w /src farloop-desktop-build \
    sh -c 'cargo build --release --locked -p farloop-relay && apps/desktop/package.sh "$@"' package "$@"
