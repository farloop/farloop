#!/bin/sh
# Builds the debug APK. Needs Homebrew's openjdk@21, gradle and android-commandlinetools,
# plus the SDK packages platforms;android-37.0 and build-tools;37.0.0.
set -e
cd "$(dirname "$0")"
export JAVA_HOME="${JAVA_HOME:-/opt/homebrew/opt/openjdk@21}"
export ANDROID_HOME="${ANDROID_HOME:-/opt/homebrew/share/android-commandlinetools}"
# Java prefers IPv4 by default and fails on a network that only routes IPv6.
export JAVA_TOOL_OPTIONS="-Djava.net.preferIPv6Addresses=system"
gradle --quiet --console=plain :app:assembleDebug
echo "Built: $(pwd)/app/build/outputs/apk/debug/app-debug.apk"
