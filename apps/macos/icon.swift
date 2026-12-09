// Draws Farloop's app icon into an .iconset folder: `swift icon.swift <folder>`.
// build.sh runs this. The shapes and colours are those of docs/brand/app-icon.svg, on the
// rounded square macOS icons sit on.
import AppKit

let folder = URL(fileURLWithPath: CommandLine.arguments[1])
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)

func colour(_ hex: UInt32) -> CGColor {
    CGColor(srgbRed: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255, blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
}

func icon(_ pixels: Int) -> Data {
    let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    let context = NSGraphicsContext(bitmapImageRep: bitmap)!.cgContext
    let size = CGFloat(pixels)
    // Top-left origin, like the SVG.
    context.translateBy(x: 0, y: size)
    context.scaleBy(x: 1, y: -1)

    // The plate: the night sky, from deep blue at the top to warm black at the bottom.
    let inset = size * 100 / 1024
    let plate = CGRect(x: inset, y: inset, width: size - 2 * inset, height: size - 2 * inset)
    let corner = size * 185 / 1024
    context.addPath(CGPath(roundedRect: plate, cornerWidth: corner, cornerHeight: corner, transform: nil))
    context.clip()
    let night = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: [colour(0x0B1220), colour(0x17130E)] as CFArray, locations: [0, 1])!
    context.drawLinearGradient(night, start: CGPoint(x: plate.midX, y: plate.minY), end: CGPoint(x: plate.midX, y: plate.maxY), options: [])

    // The mark takes the middle 66 % of the plate. Its numbers are on a 32 by 32 grid,
    // turned 30 degrees to point up and away.
    let unit = plate.width * 0.66 / 32
    context.translateBy(x: plate.midX, y: plate.midY)
    context.rotate(by: -30 * .pi / 180)
    context.translateBy(x: -16 * unit, y: -16 * unit)
    let point = CGPoint(x: 26.5 * unit, y: 16 * unit)
    let circle = { (radius: CGFloat) in CGRect(x: point.x - radius * unit, y: point.y - radius * unit, width: 2 * radius * unit, height: 2 * radius * unit) }

    // The loop, in its own layer so that it can stop short of the point.
    context.beginTransparencyLayer(auxiliaryInfo: nil)
    context.setStrokeColor(colour(0xF2EFE8))
    context.setLineWidth(2.8 * unit)
    context.addPath(CGPath(roundedRect: CGRect(x: 4 * unit, y: 9 * unit, width: 22.5 * unit, height: 14 * unit), cornerWidth: 7 * unit, cornerHeight: 7 * unit, transform: nil))
    context.strokePath()
    context.setBlendMode(.clear)
    context.fillEllipse(in: circle(5.6))
    context.endTransparencyLayer()
    context.setBlendMode(.normal)
    context.setFillColor(colour(0x2FD08A))
    context.fillEllipse(in: circle(4.1))
    return bitmap.representation(using: .png, properties: [:])!
}

let sizes = [("16x16", 16), ("16x16@2x", 32), ("32x32", 32), ("32x32@2x", 64), ("128x128", 128), ("128x128@2x", 256), ("256x256", 256), ("256x256@2x", 512), ("512x512", 512), ("512x512@2x", 1024)]
for (name, pixels) in sizes {
    try icon(pixels).write(to: folder.appendingPathComponent("icon_\(name).png"))
}
