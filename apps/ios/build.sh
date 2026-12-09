#!/bin/sh
# Builds Farloop for the iOS simulator: first the Rust engine (apps/ios/Core, which is
# build output and not in git), then the app.
#
# The app is signed ad hoc ("Sign to Run Locally"), which needs no team and no account.
# Do not add CODE_SIGNING_ALLOWED=NO: an unsigned build has no application identifier,
# and the Keychain then refuses it with error -34018, so the app cannot keep its pairing.
#
#   apps/ios/build.sh            a debug build
#   apps/ios/build.sh Release    a release build
set -eu
cd "$(dirname "$0")"
configuration="${1:-Debug}"
../../crates/farloop-ffi/build-ios.sh
xcodebuild -project Farloop.xcodeproj -scheme Farloop -configuration "$configuration" \
    -sdk iphonesimulator -destination 'generic/platform=iOS Simulator' \
    -derivedDataPath build CODE_SIGN_IDENTITY=- -quiet build
echo "Built: $(pwd)/build/Build/Products/$configuration-iphonesimulator/Farloop.app"
