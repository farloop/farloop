#!/bin/sh
# Puts Farloop.app in a disk image. Opened, the image shows the app beside the
# Applications folder, so that installing is dragging one onto the other.
#
# usage: dmg.sh [app] [image]     (default: build/Farloop.app into build/Farloop-<version>.dmg)
#
# The image is not signed here: release.sh does that. dmg/DS_Store holds how the Finder
# shows the image's window (icons, their size and their places); dmg/layout.py is what
# wrote it, and is run again only to change that.
set -eu
cd "$(dirname "$0")"
app="${1:-build/Farloop.app}"
[ -d "$app" ] || { echo "no app at $app: run build.sh first" >&2; exit 1; }
version=$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$app/Contents/Info.plist")
image="${2:-build/Farloop-$version.dmg}"
stage=$(mktemp -d "${TMPDIR:-/tmp}/farloop-dmg.XXXXXX")
trap 'rm -rf "$stage"' EXIT

# ditto keeps the app's signature and attributes as they are.
ditto "$app" "$stage/Farloop.app"
ln -s /Applications "$stage/Applications"
cp dmg/DS_Store "$stage/.DS_Store"

rm -f "$image"
hdiutil create -quiet -volname Farloop -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$image"
echo "Image: $(pwd)/$image"
