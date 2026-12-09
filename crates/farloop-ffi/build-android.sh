#!/bin/sh
# Builds the phone engine for Android: the shared library under
# apps/android/app/src/main/jniLibs and the generated Kotlin API under
# apps/android/app/src/main/java/uniffi.
# Needs: cargo install cargo-ndk; rustup target add aarch64-linux-android x86_64-linux-android;
# and an NDK installed with sdkmanager.
set -eu
cd "$(dirname "$0")/../.."
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$(ls -d "$ANDROID_HOME"/ndk/* | sort | tail -1)}"
app=apps/android/app/src/main
cargo ndk --target arm64-v8a --target x86_64 --output-dir "$app/jniLibs" build --quiet --release -p farloop-ffi
cargo build --quiet -p farloop-ffi
rm -rf "$app/java/uniffi"
cargo run --quiet -p farloop-ffi --bin uniffi-bindgen -- generate --library target/debug/libfarloop_ffi.dylib --language kotlin --no-format --out-dir "$app/java"
echo "Built: $(pwd)/$app/jniLibs and $app/java/uniffi"
