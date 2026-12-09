#!/bin/sh
# Builds build/FarloopSpike.app (ad-hoc signed, local use only).
set -eu
cd "$(dirname "$0")"
app=build/FarloopSpike.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp Info.plist "$app/Contents/Info.plist"
swiftc -O -swift-version 5 main.swift -o "$app/Contents/MacOS/FarloopSpike"
codesign --force --sign - "$app"
echo "built $(pwd)/$app"
