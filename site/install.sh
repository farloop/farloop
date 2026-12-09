#!/bin/sh
# Installs the `farloop` command for the current user, on Linux or macOS.
#
#   curl -fsSL https://farloop.dev/install.sh | sh
#
# What it does, and nothing else:
#   1. finds the newest release of Farloop on GitHub;
#   2. downloads the file for this system, and the release's list of checksums;
#   3. checks the file against that list, and stops if it does not match;
#   4. puts `farloop` in ~/.local/bin (and, on Linux with systemd, a user unit you can
#      turn on later). It asks for no password and writes nothing outside your home.
#
# Settings, all optional:
#   FARLOOP_VERSION      a release to install instead of the newest, for example v0.1.0
#   FARLOOP_INSTALL_DIR  where `farloop` goes (default: ~/.local/bin)
#   FARLOOP_SETUP_KEY    a setup key made in the Farloop app; with it, this machine is
#                        paired at the end, with no further step
#
# On a desktop you probably want the app instead: https://farloop.dev
set -eu

# Everything runs from one function called on the last line, so that a download cut
# short runs nothing at all.
main() {
    releases="${FARLOOP_RELEASES:-https://github.com/farloop/farloop/releases}"
    directory="${FARLOOP_INSTALL_DIR:-$HOME/.local/bin}"

    need curl
    need tar
    case "$(uname -s)" in
        Linux) system=linux ;;
        Darwin) system=macos ;;
        *) stop "this installer knows Linux and macOS, and this is $(uname -s). On Windows, get the app from https://farloop.dev" ;;
    esac
    case "$(uname -m)" in
        x86_64 | amd64) machine=x86_64 ;;
        aarch64 | arm64) machine=aarch64 ;;
        *) stop "there is no Farloop build for $(uname -m) yet" ;;
    esac

    version="${FARLOOP_VERSION:-}"
    if [ -z "$version" ]; then
        # The page of the newest release redirects to its tag.
        latest=$(curl -fsSL -o /dev/null -w '%{url_effective}' "$releases/latest") || stop "could not reach $releases"
        case "$latest" in
            */tag/*) version="${latest##*/tag/}" ;;
            *) stop "Farloop has no release yet. See https://farloop.dev" ;;
        esac
    fi
    case "$version" in
        *[!A-Za-z0-9._-]* | "") stop "that does not look like a version: $version" ;;
    esac

    if [ "$system" = linux ]; then
        file="farloop-$version-linux-$machine.tar.gz"
        folder="linux-$machine"
    else
        # One file for both kinds of Mac.
        file="farloop-$version-macos.tar.gz"
        folder="macos"
    fi

    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT INT TERM
    say "Downloading Farloop $version for $system ($machine)…"
    curl -fsSL -o "$work/$file" "$releases/download/$version/$file" || stop "could not download $file from release $version"
    curl -fsSL -o "$work/SHA256SUMS" "$releases/download/$version/SHA256SUMS" || stop "could not download the checksums of release $version"

    expected=$(awk -v name="$file" '$2 == name || $2 == "*" name { print $1 }' "$work/SHA256SUMS")
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$work/$file" | awk '{ print $1 }')
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 "$work/$file" | awk '{ print $1 }')
    else
        stop "neither sha256sum nor shasum is here, so the download cannot be checked. Nothing was installed"
    fi
    [ -n "$expected" ] || stop "release $version lists no checksum for $file. Nothing was installed"
    [ "$expected" = "$actual" ] || stop "the download does not match its checksum. Nothing was installed"

    tar -xzf "$work/$file" -C "$work"
    [ -f "$work/$folder/farloop" ] || stop "the download does not hold the farloop command. Nothing was installed"
    mkdir -p "$directory"
    # Written beside its place and moved in, so a running farloop is replaced in one step.
    cp "$work/$folder/farloop" "$directory/.farloop.new"
    chmod 755 "$directory/.farloop.new"
    mv -f "$directory/.farloop.new" "$directory/farloop"
    say "Installed $("$directory/farloop" --version) in $directory"

    # A user unit, ready and switched off: the daemon also starts by itself when needed.
    if [ "$system" = linux ] && [ -f "$work/$folder/farloop.service" ] && command -v systemctl >/dev/null 2>&1; then
        units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
        mkdir -p "$units"
        sed "s|%h/.local/bin/farloop|$directory/farloop|" "$work/$folder/farloop.service" > "$units/farloop.service"
        unit=yes
    else
        unit=no
    fi

    case ":$PATH:" in
        *":$directory:"*) run=farloop ;;
        *)
            run="$directory/farloop"
            say ""
            say "$directory is not on your PATH. Add it, for example:"
            say "  echo 'export PATH=\"$directory:\$PATH\"' >> ~/.profile"
            ;;
    esac

    say ""
    if [ -n "${FARLOOP_SETUP_KEY:-}" ]; then
        # The key is read from the environment by the command itself; it is never put
        # on a command line, where other users of this machine could see it.
        "$directory/farloop" join || stop "farloop is installed, but the setup key was not accepted"
    else
        say "Next, pair this machine with your phone:"
        say "  $run join            with a setup key from the Farloop app (Devices, Add a remote machine)"
        say "  $run pair --tunnel   or with a code drawn here, through a tunnel (needs cloudflared)"
    fi
    if [ "$unit" = yes ]; then
        say ""
        say "To keep Farloop running after a restart:  systemctl --user enable --now farloop"
    fi
}

say() {
    printf '%s\n' "$*"
}

stop() {
    printf 'farloop install: %s\n' "$*" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || stop "this needs the '$1' command"
}

main "$@"
