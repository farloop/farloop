# What it takes to build Farloop's Linux packages and to run the app without a real
# screen: Rust, Tauri's build needs, a display in memory with a small window manager,
# and tools to look at the result. Used by tests/linux/*.sh; nothing here ships.
#
# Debian 12 is the oldest Debian with the web view Tauri 2 needs (WebKitGTK 4.1), so
# what is built here runs on newer systems too.
FROM rust:1-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends \
        libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev \
        build-essential curl wget file rpm \
        xvfb openbox dbus-x11 xdg-utils libgtk-3-bin desktop-file-utils \
        xdotool imagemagick zbar-tools x11-utils python3 \
        fonts-cantarell fonts-dejavu-core \
    && rm -rf /var/lib/apt/lists/*
RUN cargo install tauri-cli --version "^2" --locked && rm -rf /usr/local/cargo/registry
