#!/bin/sh
# Builds the packages people download, for the system this runs on:
#
#   Linux    dist/farloop-<tag>-linux-<arch>.deb, .rpm and .AppImage
#   Windows  dist/farloop-<tag>-windows-x64-setup.exe   (run it from Git Bash)
#
# Each holds the app, the `farloop` command, and on Linux the link handler and the
# systemd user unit from packaging/linux.
#
#   apps/desktop/package.sh [--cli <farloop program>] [--bundles deb,rpm,appimage] [--debug]
#
# --cli      bundle this `farloop` instead of building one (CI passes the static build)
# --bundles  build only these kinds
# --debug    a debug build, for trying the packaging quickly
#
# FARLOOP_TAG names the files (default: v<version>). FARLOOP_DEFAULT_RELAY, if set, is
# built into the `farloop` command as the relay pairing goes through by default.
# Needs Rust, `cargo install tauri-cli --version "^2" --locked`, and on Linux the
# packages listed in README.md.
set -eu
cd "$(dirname "$0")"

cli=""
bundles=""
profile="release"
while [ $# -gt 0 ]; do
    case "$1" in
    --cli) cli="$2"; shift 2 ;;
    --bundles) bundles="$2"; shift 2 ;;
    --debug) profile="debug"; shift ;;
    *) echo "unknown option: $1" >&2; exit 1 ;;
    esac
done

triple=$(rustc --print host-tuple)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
tag="${FARLOOP_TAG:-v$version}"
case "$triple" in
*windows*) system=windows; : "${bundles:=nsis}" ;;
*linux*) system=linux; : "${bundles:=deb,rpm,appimage}" ;;
*) echo "packages are made for Linux and Windows; this is $triple" >&2; exit 1 ;;
esac

# The `farloop` command, the link handler and the unit, where the bundler looks for them.
if [ "$profile" = release ]; then
    ./build.sh --prepare --release ${cli:+--cli "$cli"}
else
    ./build.sh --prepare ${cli:+--cli "$cli"}
fi
mkdir -p dist

mode=""
[ "$profile" = debug ] && mode="--debug"
cargo tauri build $mode --bundles "$bundles"

out="${CARGO_TARGET_DIR:-target}/$profile/bundle"
if [ "$system" = linux ]; then
    arch=$(uname -m)
    for kind in deb rpm AppImage; do
        folder=$(echo "$kind" | tr 'A-Z' 'a-z')
        for file in "$out/$folder"/*."$kind"; do
            [ -f "$file" ] && cp "$file" "dist/farloop-$tag-linux-$arch.$kind"
        done
    done
else
    for file in "$out"/nsis/*-setup.exe; do
        [ -f "$file" ] && cp "$file" "dist/farloop-$tag-windows-x64-setup.exe"
    done
fi
ls -l dist
