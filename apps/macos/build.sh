#!/bin/sh
# Builds build/Farloop.app with the farloop command inside it. Ad-hoc signed: for this
# Mac only. release.sh makes the one for other Macs.
#
# FARLOOP_ARCHS chooses what it runs on: "arm64" or "x86_64" (default: this Mac's), or
# "arm64 x86_64" for both in one app. FARLOOP_DEFAULT_RELAY, if set, is built in as the
# relay that pairing goes through when the person has chosen none.
set -eu
cd "$(dirname "$0")"
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
archs="${FARLOOP_ARCHS:-$(uname -m)}"
app=build/Farloop.app
rm -rf "$app" build/slices
mkdir -p "$app/Contents/MacOS" "$app/Contents/Helpers" "$app/Contents/Resources" build/slices
cp Info.plist "$app/Contents/Info.plist"
# The display typeface, with its licence beside it.
cp "../../docs/brand/fonts/Archivo[wdth,wght].ttf" "$app/Contents/Resources/Archivo.ttf"
cp ../../docs/brand/fonts/OFL.txt "$app/Contents/Resources/Archivo-OFL.txt"
# The icon is drawn from the same numbers as docs/brand/app-icon.svg.
rm -rf build/Farloop.iconset
swift icon.swift build/Farloop.iconset
iconutil -c icns build/Farloop.iconset -o "$app/Contents/Resources/AppIcon.icns"

for arch in $archs; do
    case "$arch" in
    arm64) triple=aarch64-apple-darwin ;;
    x86_64) triple=x86_64-apple-darwin ;;
    *) echo "unknown architecture: $arch" >&2; exit 1 ;;
    esac
    (cd ../.. && cargo build --release -p farloop --quiet --target "$triple")
    cp "../../target/$triple/release/farloop" "build/slices/helper-$arch"
    swiftc -O -swift-version 5 -target "$arch-apple-macos13.0" Sources/*.swift -o "build/slices/app-$arch"
done
# One file per program, holding every architecture that was built. (The two programs'
# names differ only in case, which this disk does not tell apart: hence other names here.)
lipo -create build/slices/helper-* -output "$app/Contents/Helpers/farloop"
lipo -create build/slices/app-* -output "$app/Contents/MacOS/Farloop"
rm -rf build/slices

codesign --force --sign - "$app/Contents/Helpers/farloop"
codesign --force --sign - "$app"
echo "Built: $(pwd)/$app ($(lipo -archs "$app/Contents/MacOS/Farloop"))"
