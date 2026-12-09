#!/bin/sh
# Builds the phone engine for iOS: apps/ios/Core/FarloopCore.xcframework (device and
# Apple Silicon simulator) and apps/ios/Core/FarloopCore.swift, the generated Swift API.
# Needs: rustup target add aarch64-apple-ios aarch64-apple-ios-sim
set -eu
cd "$(dirname "$0")/../.."
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
out=apps/ios/Core
cargo build --quiet -p farloop-ffi --release --target aarch64-apple-ios --target aarch64-apple-ios-sim
# The generator reads the API out of a library built for this Mac.
cargo build --quiet -p farloop-ffi
rm -rf "$out"
mkdir -p "$out/headers"
cargo run --quiet -p farloop-ffi --bin uniffi-bindgen -- generate --library target/debug/libfarloop_ffi.dylib --language swift --out-dir "$out/generated"
mv "$out/generated/farloop_ffiFFI.h" "$out/headers/"
mv "$out/generated/farloop_ffiFFI.modulemap" "$out/headers/module.modulemap"
mv "$out/generated/farloop_ffi.swift" "$out/FarloopCore.swift"
rm -rf "$out/generated"
xcodebuild -create-xcframework \
    -library target/aarch64-apple-ios/release/libfarloop_ffi.a -headers "$out/headers" \
    -library target/aarch64-apple-ios-sim/release/libfarloop_ffi.a -headers "$out/headers" \
    -output "$out/FarloopCore.xcframework" >/dev/null
echo "Built: $(pwd)/$out"
