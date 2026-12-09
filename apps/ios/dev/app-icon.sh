#!/bin/sh
# Renders the app icon from the brand file: docs/brand/app-icon.svg becomes the 1024 px
# PNG in the asset catalog. Run it again whenever the brand file changes.
#
# Quick Look draws the SVG. Its PNG has an alpha channel, which an app icon must not
# have, so a few lines of CoreGraphics redraw it without one.
set -eu
cd "$(dirname "$0")/../../.."
out=apps/ios/Farloop/Assets.xcassets/AppIcon.appiconset/icon-1024.png
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
qlmanage -t -s 1024 -o "$work" docs/brand/app-icon.svg >/dev/null
cat > "$work/opaque.swift" <<'SWIFT'
import AppKit

let arguments = CommandLine.arguments
guard let picture = NSImage(contentsOfFile: arguments[1])?.cgImage(forProposedRect: nil, context: nil, hints: nil),
      let context = CGContext(data: nil, width: 1024, height: 1024, bitsPerComponent: 8, bytesPerRow: 0,
                              space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
else { fatalError("could not read \(arguments[1])") }
context.draw(picture, in: CGRect(x: 0, y: 0, width: 1024, height: 1024))
let png = NSBitmapImageRep(cgImage: context.makeImage()!).representation(using: .png, properties: [:])!
try! png.write(to: URL(fileURLWithPath: arguments[2]))
SWIFT
swift "$work/opaque.swift" "$work/app-icon.svg.png" "$out"
echo "Wrote: $(pwd)/$out"
