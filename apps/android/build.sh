#!/bin/sh
# Builds the debug APK: first the Rust engine for Android (the shared library and its
# generated Kotlin API, both git-ignored), then the app.
# Needs Homebrew's openjdk@21, gradle and android-commandlinetools with
# platforms;android-37.0, build-tools;37.0.0 and an NDK; and for the engine, rustup with the
# aarch64-linux-android and x86_64-linux-android targets and cargo-ndk.
set -eu
cd "$(dirname "$0")"
export JAVA_HOME="${JAVA_HOME:-/opt/homebrew/opt/openjdk@21}"
export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
# Java prefers IPv4 by default and fails on a network that only routes IPv6.
export JAVA_TOOL_OPTIONS="-Djava.net.preferIPv6Addresses=system"
../../crates/farloop-ffi/build-android.sh
gradle --quiet --console=plain :app:assembleDebug "$@"
echo "Built: $(pwd)/app/build/outputs/apk/debug/app-debug.apk"
