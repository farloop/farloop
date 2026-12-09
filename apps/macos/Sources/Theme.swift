import AppKit
import CoreText
import SwiftUI

/// Farloop's look, shared with the phone apps. The idea is a loop pulled far: a track
/// between this Mac and the phone that shows where a sign-in is. See `docs/brand`.
enum Theme {
    private static func color(light: UInt32, dark: UInt32, lightAlpha: CGFloat = 1, darkAlpha: CGFloat = 1) -> Color {
        let pick = { (appearance: NSAppearance) -> NSColor in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let hex = isDark ? dark : light
            return NSColor(
                srgbRed: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255, blue: CGFloat(hex & 0xFF) / 255,
                alpha: isDark ? darkAlpha : lightAlpha)
        }
        return Color(nsColor: NSColor(name: nil, dynamicProvider: pick))
    }

    // The background runs from a pale sky down to warm paper; at night, deep blue to warm black.
    static let sky = color(light: 0xE3EAF1, dark: 0x0B1220)
    static let mid = color(light: 0xEEEDE8, dark: 0x111318)
    static let ground = color(light: 0xF6F1E7, dark: 0x17130E)

    /// Text, the loop's line, and primary buttons.
    static let ink = color(light: 0x14161A, dark: 0xF2EFE8)
    static let ink2 = color(light: 0x575C64, dark: 0xA7A9AD)
    /// Dotted lines and what is switched off.
    static let ink3 = color(light: 0x9AA0A8, dark: 0x62666C)
    /// The label on a primary button.
    static let onInk = color(light: 0xF6F1E7, dark: 0x14161A)
    static let surface = color(light: 0xFFFFFF, dark: 0xFFFFFF, lightAlpha: 0.62, darkAlpha: 0.065)
    static let tonal = color(light: 0x14161A, dark: 0xFFFFFF, lightAlpha: 0.07, darkAlpha: 0.10)
    static let hairline = color(light: 0x14161A, dark: 0xFFFFFF, lightAlpha: 0.09, darkAlpha: 0.09)
    /// The one colour: what is live.
    static let go = color(light: 0x00A865, dark: 0x2FD08A)
    static let goSoft = color(light: 0x00A865, dark: 0x2FD08A, lightAlpha: 0.16, darkAlpha: 0.20)
    static let amber = color(light: 0xA86200, dark: 0xF0B04A)
    static let amberSoft = color(light: 0xD68A00, dark: 0xF0B04A, lightAlpha: 0.16, darkAlpha: 0.18)
    static let red = color(light: 0xC2331F, dark: 0xFF7A63)
    static let redSoft = color(light: 0xC2331F, dark: 0xFF7A63, lightAlpha: 0.14, darkAlpha: 0.18)

    static var background: LinearGradient {
        LinearGradient(stops: [.init(color: sky, location: 0), .init(color: mid, location: 0.48), .init(color: ground, location: 1)], startPoint: .top, endPoint: .bottom)
    }

    // MARK: Type

    /// Makes the display typeface known to this process. It ships inside the app.
    static func registerFonts() {
        guard let font = Bundle.main.url(forResource: "Archivo", withExtension: "ttf") else { return }
        CTFontManagerRegisterFontsForURL(font as CFURL, .process, nil)
    }

    /// The display typeface, which stretches like the loop: wide for a few words, narrow
    /// for a long address. Falls back to the system's face if the font file is missing.
    static func display(_ size: CGFloat, width: CGFloat = 125, weight: CGFloat = 640) -> Font {
        // The two axes by their tags, 'wght' and 'wdth', as CoreText wants them.
        let axes: [NSNumber: NSNumber] = [0x7767_6874: NSNumber(value: Double(weight)), 0x7764_7468: NSNumber(value: Double(width))]
        let attributes: [CFString: Any] = [kCTFontFamilyNameAttribute: "Archivo", kCTFontVariationAttribute: axes]
        let font = CTFontCreateWithFontDescriptor(CTFontDescriptorCreateWithAttributes(attributes as CFDictionary), size, nil)
        guard (CTFontCopyFamilyName(font) as String) == "Archivo" else { return .system(size: size, weight: .bold) }
        return Font(font)
    }
}

extension View {
    /// Display type: the face, and its letters set a little closer.
    func display(_ size: CGFloat, width: CGFloat = 125, weight: CGFloat = 640) -> some View {
        font(Theme.display(size, width: width, weight: weight)).tracking(-0.02 * size).foregroundStyle(Theme.ink)
    }
}

/// How things move, as decided in DECISIONS.md, entry 037. One thing has motion of its
/// own, the loop; everything else fades and settles, quickly and without bounce.
enum Motion {
    /// A control under the pointer: quick in, a little slower out.
    static let pressIn = Animation.easeOut(duration: 0.12)
    static let pressOut = Animation.easeOut(duration: 0.22)
    /// Words, a number or a colour replaced in place.
    static let swap = Animation.easeInOut(duration: 0.2)
    /// A block that appears, leaves or changes size inside a screen. No overshoot.
    static let reveal = Animation.timingCurve(0.2, 0, 0, 1, duration: 0.32)
    /// One stage of a window replacing another: the old one leaves fast, the new one settles.
    static let enter = Animation.timingCurve(0.2, 0, 0, 1, duration: 0.28)
    static let leave = Animation.easeOut(duration: 0.12)
    /// The loop's line.
    static func draw(_ seconds: Double = 0.5) -> Animation { .easeInOut(duration: seconds) }
    /// How long the way back takes to draw when the loop closes.
    static let closing = 0.6
    /// The lit point and the check: the only things that overshoot.
    static let light = Animation.spring(response: 0.4, dampingFraction: 0.58)
    /// One breath of the halo, in seconds.
    static let breath = 2.4
    /// How far something rises as it enters.
    static let rise: CGFloat = 8

    /// `--still` on the command line: behave as with Reduce Motion, to take pictures of that.
    static let askedToKeepStill = CommandLine.arguments.contains("--still")
    /// Whether the system's Reduce Motion is on, for code that is not a view.
    static var reduced: Bool { askedToKeepStill || NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

    /// A block inside a screen: it fades in as it rises, and only fades as it leaves.
    /// With Reduce Motion nothing travels.
    static func block(still: Bool) -> AnyTransition {
        still ? .opacity : .asymmetric(insertion: .opacity.combined(with: .offset(y: rise)), removal: .opacity.animation(leave))
    }

    /// A stage of a window: as a block, but it waits for the stage before it to leave.
    static func stage(still: Bool) -> AnyTransition {
        let arrives = AnyTransition.opacity.animation(enter.delay(0.1))
        if still { return .asymmetric(insertion: arrives, removal: .opacity.animation(leave)) }
        return .asymmetric(insertion: .opacity.combined(with: .offset(y: rise)).animation(enter.delay(0.1)), removal: .opacity.animation(leave))
    }

    /// Words replaced in place: the old ones go, then the new ones come.
    static let words = AnyTransition.asymmetric(insertion: .opacity.animation(swap.delay(0.08)), removal: .opacity.animation(leave))
}

/// Whether things keep still: Reduce Motion is on. Views read this and not the system's
/// own value, so that pictures can be taken of how the app looks with it on.
private struct ReducesMotionKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var reducesMotion: Bool {
        get { self[ReducesMotionKey.self] }
        set { self[ReducesMotionKey.self] = newValue }
    }
}

/// Put on the outermost view of a window: tells everything in it whether to keep still.
struct FollowsReduceMotion: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var system

    func body(content: Content) -> some View {
        content.environment(\.reducesMotion, system || Motion.askedToKeepStill)
    }
}

extension View {
    /// Words that change in place fade through, instead of being cut or squeezed. Works
    /// inside a change that is animated.
    func swaps<Value: Hashable>(on value: Value) -> some View {
        id(value).transition(Motion.words)
    }
}

/// The mark: a loop pulled far, with a lit point at its far end. The numbers are those of
/// `docs/brand/mark.svg`, on its 32 by 32 grid, turned 30 degrees to point up and away.
struct Mark: View {
    var size: CGFloat = 24
    var ink: Color = Theme.ink
    var point: Color = Theme.go

    var body: some View {
        Canvas { context, canvas in
            let unit = canvas.width / 32
            context.translateBy(x: 16 * unit, y: 16 * unit)
            context.rotate(by: .degrees(-30))
            context.translateBy(x: -16 * unit, y: -16 * unit)
            let loop = Path(roundedRect: CGRect(x: 4 * unit, y: 9 * unit, width: 22.5 * unit, height: 14 * unit), cornerRadius: 7 * unit)
            context.stroke(loop, with: .color(ink), lineWidth: 2.8 * unit)
            // The loop stops short of the point.
            context.blendMode = .destinationOut
            context.fill(Path(ellipseIn: Mark.circle(26.5, 16, 5.6, unit)), with: .color(.black))
            context.blendMode = .normal
            context.fill(Path(ellipseIn: Mark.circle(26.5, 16, 4.1, unit)), with: .color(point))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    fileprivate static func circle(_ x: CGFloat, _ y: CGFloat, _ radius: CGFloat, _ unit: CGFloat) -> CGRect {
        CGRect(x: (x - radius) * unit, y: (y - radius) * unit, width: 2 * radius * unit, height: 2 * radius * unit)
    }

    /// The mark for the menu bar: a template image, so the system colours it.
    static func menuBarImage() -> NSImage {
        let image = NSImage(size: NSSize(width: 20, height: 20), flipped: true) { bounds in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            let unit = bounds.width / 32
            context.translateBy(x: 16 * unit, y: 16 * unit)
            context.rotate(by: -30 * .pi / 180)
            context.translateBy(x: -16 * unit, y: -16 * unit)
            context.setLineWidth(3.2 * unit)
            context.addPath(CGPath(roundedRect: CGRect(x: 4 * unit, y: 9 * unit, width: 22.5 * unit, height: 14 * unit), cornerWidth: 7 * unit, cornerHeight: 7 * unit, transform: nil))
            context.strokePath()
            context.setBlendMode(.clear)
            context.fillEllipse(in: circle(26.5, 16, 6.2, unit))
            context.setBlendMode(.normal)
            context.fillEllipse(in: circle(26.5, 16, 4.6, unit))
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = "Farloop"
        return image
    }
}

/// The mark and a name beside it, as at the top of the panel and the pairing window.
struct Brand: View {
    var name = "Farloop"
    var size: CGFloat = 18

    var body: some View {
        HStack(spacing: 7) {
            Mark(size: size * 1.35)
            Text(name).display(size, width: 112, weight: 680)
        }
    }
}

/// A card: a lighter patch of the background, rounded, with no outline.
struct Card<Content: View>: View {
    var padding: CGFloat = 16
    var radius: CGFloat = 18
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.surface)
            .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
    }
}

/// A box for something the person should act on.
struct Notice<Content: View>: View {
    var fill: Color = Theme.amberSoft
    @ViewBuilder var content: Content

    var body: some View {
        content
            .padding(.horizontal, 12)
            .padding(.vertical, 11)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(fill)
            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

/// The primary action: an ink pill. `compact` is the small one inside a notice.
struct PrimaryButtonStyle: ButtonStyle {
    var compact = false

    func makeBody(configuration: Configuration) -> some View {
        Pill(configuration: configuration, compact: compact, fill: Theme.ink, text: Theme.onInk, veil: Theme.onInk, strength: 1.6)
    }
}

/// A second action: a pill in the tonal fill.
struct TonalButtonStyle: ButtonStyle {
    var compact = false

    func makeBody(configuration: Configuration) -> some View {
        Pill(configuration: configuration, compact: compact, fill: Theme.tonal, text: Theme.ink, veil: Theme.ink, strength: 1)
    }
}

/// A pill button. It answers the pointer: a veil of the opposite colour comes over it
/// while the pointer is on it, a little more while it is pressed, and it gives by 2 %.
private struct Pill: View {
    let configuration: ButtonStyleConfiguration
    let compact: Bool
    let fill: Color
    let text: Color
    let veil: Color
    /// How strong the veil is: an ink pill needs more of it to show.
    let strength: Double

    @State private var hovering = false
    @Environment(\.isEnabled) private var enabled
    @Environment(\.reducesMotion) private var reduceMotion

    var body: some View {
        let pressed = configuration.isPressed
        configuration.label
            .font(.system(size: compact ? 12.5 : 14, weight: .semibold))
            .foregroundStyle(text)
            .padding(.horizontal, compact ? 14 : 18)
            .frame(maxWidth: compact ? nil : .infinity, minHeight: compact ? 30 : 42)
            .background(fill)
            .overlay(veil.opacity((pressed ? 0.11 : hovering && enabled ? 0.05 : 0) * strength))
            .clipShape(Capsule())
            .contentShape(Capsule())
            .scaleEffect(pressed && !reduceMotion ? 0.98 : 1)
            .opacity(enabled ? 1 : 0.4)
            .onHover { hovering = $0 }
            .animation(pressed ? Motion.pressIn : Motion.pressOut, value: pressed)
            .animation(Motion.pressOut, value: hovering)
            .animation(Motion.swap, value: enabled)
    }
}

/// A small control that is not a pill of words (the gear, a segment): the same veil
/// under the pointer, without the give.
struct QuietButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        Quiet(configuration: configuration)
    }

    private struct Quiet: View {
        let configuration: ButtonStyleConfiguration
        @State private var hovering = false

        var body: some View {
            let pressed = configuration.isPressed
            configuration.label
                .overlay(Theme.ink.opacity(pressed ? 0.11 : hovering ? 0.05 : 0).clipShape(Capsule()))
                .onHover { hovering = $0 }
                .animation(pressed ? Motion.pressIn : Motion.pressOut, value: pressed)
                .animation(Motion.pressOut, value: hovering)
        }
    }
}

/// An action set as plain words. It dims a little under the pointer and when pressed.
struct LinkButtonStyle: ButtonStyle {
    var size: CGFloat = 13
    /// Red for an action that takes something away.
    var tint: Color = Theme.ink

    func makeBody(configuration: Configuration) -> some View {
        Link(configuration: configuration, size: size, tint: tint)
    }

    private struct Link: View {
        let configuration: ButtonStyleConfiguration
        let size: CGFloat
        let tint: Color
        @State private var hovering = false
        @Environment(\.isEnabled) private var enabled

        var body: some View {
            let pressed = configuration.isPressed
            configuration.label
                .font(.system(size: size, weight: .semibold))
                .foregroundStyle(tint)
                .opacity(!enabled ? 0.4 : pressed ? 0.5 : hovering ? 0.7 : 1)
                .contentShape(Rectangle())
                .onHover { hovering = $0 }
                .animation(pressed ? Motion.pressIn : Motion.pressOut, value: pressed)
                .animation(Motion.pressOut, value: hovering)
        }
    }
}

/// A row of choices in one capsule: the setting in the panel, the tabs of the main
/// window. One ink pill sits under the chosen one, and slides when another is chosen
/// inside an animation.
struct Segments: View {
    let titles: [String]
    let chosen: Int?
    let choose: (Int) -> Void

    var body: some View {
        let between: CGFloat = 2
        HStack(spacing: between) {
            ForEach(Array(titles.enumerated()), id: \.offset) { index, title in
                Button {
                    choose(index)
                } label: {
                    Text(title)
                }
                .buttonStyle(SegmentStyle(chosen: index == chosen))
                // Said here: of the two labels drawn, the one in view when chosen is hidden from VoiceOver.
                .accessibilityLabel(title)
                .accessibilityAddTraits(index == chosen ? .isSelected : [])
            }
        }
        .background {
            GeometryReader { geometry in
                let width = (geometry.size.width - between * CGFloat(titles.count - 1)) / CGFloat(titles.count)
                Capsule()
                    .fill(Theme.ink)
                    .frame(width: width)
                    .offset(x: CGFloat(chosen ?? 0) * (width + between))
                    .opacity(chosen == nil ? 0 : 1)
            }
        }
        .padding(3)
        .background(Theme.tonal)
        .clipShape(Capsule())
    }

    /// One segment. The chosen one is set in ink's opposite and a little bolder: both
    /// weights are there, and one fades into the other.
    private struct SegmentStyle: ButtonStyle {
        let chosen: Bool

        func makeBody(configuration: Configuration) -> some View {
            Segment(configuration: configuration, chosen: chosen)
        }

        private struct Segment: View {
            let configuration: ButtonStyleConfiguration
            let chosen: Bool
            @State private var hovering = false

            var body: some View {
                ZStack {
                    configuration.label
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(hovering || configuration.isPressed ? Theme.ink : Theme.ink2)
                        .opacity(chosen ? 0 : 1)
                    configuration.label
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(Theme.onInk)
                        .opacity(chosen ? 1 : 0)
                        .accessibilityHidden(true)
                }
                .frame(maxWidth: .infinity, minHeight: 30)
                .contentShape(Capsule())
                .onHover { hovering = $0 }
                .animation(Motion.pressOut, value: hovering)
                .animation(Motion.pressOut, value: configuration.isPressed)
            }
        }
    }
}

/// The small heading over a block.
struct Caption: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        Text(text).font(.system(size: 12, weight: .semibold)).foregroundStyle(Theme.ink2).padding(.horizontal, 2).accessibilityAddTraits(.isHeader)
    }
}

/// The line between two rows of a card.
struct Hairline: View {
    var body: some View {
        Theme.hairline.frame(height: 1)
    }
}

/// A switch in the app's own look: the track turns to ink when it is on.
struct SwitchStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Switch(configuration: configuration)
    }

    private struct Switch: View {
        let configuration: ToggleStyleConfiguration
        @State private var hovering = false
        @Environment(\.reducesMotion) private var reduceMotion

        var body: some View {
            let on = configuration.isOn
            Button {
                configuration.isOn.toggle()
            } label: {
                HStack(spacing: 12) {
                    configuration.label
                    Spacer(minLength: 8)
                    Capsule()
                        .fill(on ? Theme.ink : Theme.ink3.opacity(0.5))
                        .overlay(Theme.onInk.opacity(hovering ? 0.08 : 0).clipShape(Capsule()))
                        .frame(width: 40, height: 24)
                        .overlay(alignment: on ? .trailing : .leading) {
                            Circle().fill(Theme.onInk).frame(width: 18, height: 18).padding(3)
                        }
                        // The knob slides; with Reduce Motion it is simply on the other side.
                        .animation(reduceMotion ? nil : Motion.swap, value: on)
                        .animation(Motion.pressOut, value: hovering)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(BareButtonStyle())
            .onHover { hovering = $0 }
            .accessibilityValue(on ? "On" : "Off")
        }
    }
}

/// A button that is drawn by its label alone.
struct BareButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
    }
}

/// Commands to run, in the fixed-width face, on a patch of their own.
struct CodeBlock: View {
    let lines: [String]
    /// The patch it sits on. Inside a card, the card's own fill would not show.
    var fill: Color = Theme.surface

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                Text(line).font(.system(size: 12, design: .monospaced)).foregroundStyle(Theme.ink).fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(fill)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

/// A button that copies something, and says so for a moment.
struct CopyButton<Style: ButtonStyle>: View {
    let title: String
    let style: Style
    let copy: () -> Void
    @State private var copied = false
    @State private var round = 0

    init(_ title: String = "Copy", style: Style, copy: @escaping () -> Void) {
        self.title = title
        self.style = style
        self.copy = copy
    }

    var body: some View {
        Button {
            copy()
            round += 1
            let current = round
            copied = true
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) {
                if current == round { copied = false }
            }
        } label: {
            // Both labels are there, so that the button keeps its width.
            ZStack {
                Text(title).opacity(copied ? 0 : 1)
                Text("Copied").opacity(copied ? 1 : 0).accessibilityHidden(!copied)
            }
            .animation(Motion.swap, value: copied)
        }
        .buttonStyle(style)
    }
}

/// Puts text on the clipboard.
enum Clipboard {
    /// With `--test-trace` it is a clipboard of the test's own, so that a test does not
    /// replace what the person had copied.
    private static let board = CommandLine.arguments.contains("--test-trace") ? NSPasteboard(name: NSPasteboard.Name("dev.farloop.test")) : NSPasteboard.general

    /// `secret` marks it as something clipboard managers should not keep in their history
    /// (the convention of nspasteboard.org).
    static func copy(_ text: String, secret: Bool = false) {
        let concealed = NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType")
        board.clearContents()
        board.declareTypes(secret ? [.string, concealed] : [.string], owner: nil)
        board.setString(text, forType: .string)
        if secret { board.setString("", forType: concealed) }
    }
}

/// The app's own settings: the browser ordinary links go to, whether first run is over,
/// where the window was. `--settings <name>` keeps them under another name, so that the
/// app can be tried, and pictures taken of it, without touching the real ones.
enum AppSettings {
    static let store: UserDefaults = {
        let arguments = CommandLine.arguments
        if let index = arguments.firstIndex(of: "--settings"), index + 1 < arguments.count,
           let other = UserDefaults(suiteName: "dev.farloop.mac." + arguments[index + 1]) {
            return other
        }
        return .standard
    }()
}

/// Saves a picture of a view. Used only for documentation screenshots, where the screen
/// itself cannot be captured.
enum Snapshot {
    static func save(_ view: NSView, to file: URL) {
        guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        try? bitmap.representation(using: .png, properties: [:])?.write(to: file)
    }

    /// Saves one picture of a window with its sheet over it. The two are drawn as the app
    /// draws them and set where they are on screen; the dimming of the window and the
    /// sheet's round corners, which the system adds, are drawn here to match.
    static func save(_ window: NSView, under sheet: NSView, to file: URL) {
        guard let below = window.bitmapImageRepForCachingDisplay(in: window.bounds), let above = sheet.bitmapImageRepForCachingDisplay(in: sheet.bounds),
              let frame = window.window?.frame, let over = sheet.window?.frame else { return }
        window.cacheDisplay(in: window.bounds, to: below)
        sheet.cacheDisplay(in: sheet.bounds, to: above)
        let picture = NSImage(size: frame.size, flipped: false) { bounds in
            below.draw(in: bounds)
            NSColor.black.withAlphaComponent(0.2).setFill()
            bounds.fill(using: .sourceOver)
            let place = NSRect(x: over.minX - frame.minX, y: over.minY - frame.minY, width: over.width, height: over.height)
            NSBezierPath(roundedRect: place, xRadius: 16, yRadius: 16).addClip()
            above.draw(in: place)
            return true
        }
        guard let bitmap = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: below.pixelsWide, pixelsHigh: below.pixelsHigh, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { return }
        bitmap.size = frame.size
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        picture.draw(in: NSRect(origin: .zero, size: frame.size))
        NSGraphicsContext.restoreGraphicsState()
        try? bitmap.representation(using: .png, properties: [:])?.write(to: file)
    }

    /// Saves a run of pictures of some views, thirty a second, as `<name>-<number>-<frame>.png`:
    /// motion can then be looked at frame by frame. The pictures are written once the
    /// run is over, so that writing them does not slow down what is being watched.
    static func run(of views: [(name: String, view: NSView?)], number: Int, frames: Int, in folder: URL) {
        var taken: [(name: String, frame: Int, picture: NSBitmapImageRep)] = []
        // With each picture, when it was taken and how tall the window was: a picture that
        // came late, or a window that changes size, shows here.
        var sizes: [String: [String]] = [:]
        var frame = 0
        let began = ProcessInfo.processInfo.systemUptime
        let timer = Timer(timeInterval: 1.0 / 30, repeats: true) { timer in
            frame += 1
            for case (let name, let view?) in views where view.window != nil {
                guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { continue }
                let at = Int(((ProcessInfo.processInfo.systemUptime - began) * 1000).rounded())
                view.cacheDisplay(in: view.bounds, to: bitmap)
                taken.append((name, frame, bitmap))
                sizes[name, default: []].append("\(frame) at \(at) ms window \(view.window?.frame.height ?? 0) view \(view.bounds.height)")
            }
            guard frame >= frames else { return }
            timer.invalidate()
            for (name, frame, picture) in taken {
                let file = folder.appendingPathComponent("\(name)-\(number)-\(String(format: "%03d", frame)).png")
                try? picture.representation(using: .png, properties: [:])?.write(to: file)
            }
            for (name, lines) in sizes {
                try? lines.joined(separator: "\n").write(to: folder.appendingPathComponent("\(name)-\(number).txt"), atomically: true, encoding: .utf8)
            }
        }
        RunLoop.main.add(timer, forMode: .common)
    }
}
