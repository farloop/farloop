#!/bin/sh
# Builds the Android app that other people install: the release build, signed with your key.
#
# Make the key once and keep it somewhere safe, with its passwords. An update can only
# replace the app on a phone if it is signed with the same key.
#   keytool -genkeypair -v -keystore farloop-release.jks -alias farloop \
#       -keyalg RSA -keysize 4096 -validity 10000
#
# Then:
#   FARLOOP_ANDROID_KEYSTORE=/path/to/farloop-release.jks \
#   FARLOOP_ANDROID_KEYSTORE_PASSWORD=... FARLOOP_ANDROID_KEY_ALIAS=farloop \
#   FARLOOP_ANDROID_KEY_PASSWORD=... apps/android/release.sh
set -eu
cd "$(dirname "$0")"
: "${FARLOOP_ANDROID_KEYSTORE:?set FARLOOP_ANDROID_KEYSTORE to the key file (see the top of this script)}"
export JAVA_HOME="${JAVA_HOME:-/opt/homebrew/opt/openjdk@21}"
export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
export JAVA_TOOL_OPTIONS="-Djava.net.preferIPv6Addresses=system"
../../crates/farloop-ffi/build-android.sh
gradle --quiet --console=plain :app:assembleRelease "$@"
apk="app/build/outputs/apk/release/app-release.apk"
# Says who signed it, so that a wrong key is noticed before the file is published.
"$(ls -d "$ANDROID_HOME"/build-tools/* | sort | tail -1)/apksigner" verify --print-certs "$apk" | head -3
echo "Built: $(pwd)/$apk"
