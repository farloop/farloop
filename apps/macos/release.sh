#!/bin/sh
# Builds the Farloop.app that other Macs will open: for Apple silicon and Intel, signed
# with a Developer ID, notarised by Apple, in a disk image.
#
# It needs a paid Apple developer account, and once on this Mac:
#   1. a "Developer ID Application" certificate in the keychain (Xcode > Settings >
#      Accounts > Manage Certificates), and
#   2. credentials for the notary service, stored under a name of your choice:
#        xcrun notarytool store-credentials farloop-notary --apple-id <you> --team-id <TEAMID>
#
# Then:
#   FARLOOP_SIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)" \
#   FARLOOP_NOTARY_PROFILE=farloop-notary \
#   FARLOOP_DEFAULT_RELAY=wss://relay.example.com/v1 \
#   apps/macos/release.sh
#
# Not run yet: there is no developer account to run it with.
set -eu
cd "$(dirname "$0")"
: "${FARLOOP_SIGN_IDENTITY:?set FARLOOP_SIGN_IDENTITY to your Developer ID Application certificate}"
: "${FARLOOP_NOTARY_PROFILE:?set FARLOOP_NOTARY_PROFILE to the name given to notarytool store-credentials}"

FARLOOP_ARCHS="${FARLOOP_ARCHS:-arm64 x86_64}" ./build.sh
app=build/Farloop.app
# The hardened runtime and a timestamp are what notarisation asks for. Inside first.
codesign --force --options runtime --timestamp --sign "$FARLOOP_SIGN_IDENTITY" "$app/Contents/Helpers/farloop"
codesign --force --options runtime --timestamp --sign "$FARLOOP_SIGN_IDENTITY" "$app"
codesign --verify --strict --verbose=2 "$app"

version=$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$app/Contents/Info.plist")
image="build/Farloop-$version.dmg"
# The app beside the Applications folder, to drag one onto the other.
./dmg.sh "$app" "$image"
codesign --force --timestamp --sign "$FARLOOP_SIGN_IDENTITY" "$image"
xcrun notarytool submit "$image" --keychain-profile "$FARLOOP_NOTARY_PROFILE" --wait
xcrun stapler staple "$image"
spctl --assess --type open --context context:primary-signature --verbose=2 "$image"
echo "Ready: $(pwd)/$image"
shasum -a 256 "$image"
