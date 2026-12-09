import CoreText
import SwiftUI
import UIKit

/// The "far loop" design language, defined once: the colour tokens (each follows light and
/// dark), the two kinds of type, and the few parts every screen is built from. The loop
/// track, the one part that is new, is in `LoopTrack.swift`.
///
/// The numbers are those of `docs/brand/concept/board.html`, one point for one CSS pixel.
/// The Android and Mac apps use the same tokens, shapes and words.
enum Theme {
    // MARK: Colour tokens

    /// The background: one vertical gradient, sky at the top, ground at the bottom.
    static let sky = Color(light: 0xE3EAF1, dark: 0x0B1220)
    static let mid = Color(light: 0xEEEDE8, dark: 0x111318)
    static let ground = Color(light: 0xF6F1E7, dark: 0x17130E)
    /// Text, the loop's line, primary buttons.
    static let ink = Color(light: 0x14161A, dark: 0xF2EFE8)
    /// Secondary text.
    static let ink2 = Color(light: 0x575C64, dark: 0xA7A9AD)
    /// The dotted line, chevrons, what is disabled.
    static let ink3 = Color(light: 0x9AA0A8, dark: 0x62666C)
    /// The label on a primary button.
    static let onInk = Color(light: 0xF6F1E7, dark: 0x14161A)
    /// Cards.
    static let surface = Color(light: 0xFFFFFF, 0.62, dark: 0xFFFFFF, 0.065)
    /// Chips, secondary pills.
    static let tonal = Color(light: 0x14161A, 0.07, dark: 0xFFFFFF, 0.10)
    /// Dividers inside a card.
    static let hairline = Color(light: 0x14161A, 0.09, dark: 0xFFFFFF, 0.09)
    /// The one colour, for what is live: the lit point, success.
    static let go = Color(light: 0x00A865, dark: 0x2FD08A)
    static let goSoft = Color(light: 0x00A865, 0.16, dark: 0x2FD08A, 0.20)
    /// Out of reach, under one minute.
    static let amber = Color(light: 0xA86200, dark: 0xF0B04A)
    static let amberSoft = Color(light: 0xD68A00, 0.16, dark: 0xF0B04A, 0.18)
    /// Destructive text, failed.
    static let red = Color(light: 0xC2331F, dark: 0xFF7A63)
    static let redSoft = Color(light: 0xC2331F, 0.14, dark: 0xFF7A63, 0.14)
    /// A command chip inside a warning box.
    static let tonalOnAmber = Color(light: 0x000000, 0.07, dark: 0xFFFFFF, 0.10)

    // MARK: Spacing and shape

    static let margin: CGFloat = 24
    static let cardRadius: CGFloat = 28
    /// How far above the bottom of the screen the buttons end.
    static let bottom: CGFloat = 30
}

extension Color {
    /// A colour with a light and a dark value, each as `0xRRGGBB` and an opacity.
    init(light: UInt32, _ lightAlpha: CGFloat = 1, dark: UInt32, _ darkAlpha: CGFloat = 1) {
        self.init(uiColor: UIColor { traits in
            let night = traits.userInterfaceStyle == .dark
            let hex = night ? dark : light
            return UIColor(
                red: CGFloat((hex >> 16) & 0xFF) / 255,
                green: CGFloat((hex >> 8) & 0xFF) / 255,
                blue: CGFloat(hex & 0xFF) / 255,
                alpha: night ? darkAlpha : lightAlpha
            )
        })
    }
}

// MARK: Motion

/// How things move, as decided in DECISIONS.md, entry 037. One thing has motion of its
/// own, the loop: its line draws, its point lights, it closes. Everything else only makes
/// room: it fades and settles, quickly and without bounce. The Android and Mac apps use
/// the same names and numbers.
///
/// Every animation in the app is one of these. With Reduce Motion nothing travels,
/// springs, breathes or rolls: what is passed `still` then only cross-fades, or changes
/// at once.
enum Motion {
    /// `press`: a control under the finger. Quick in, a little slower out.
    static let pressIn = Animation.easeOut(duration: 0.12)
    static let pressOut = Animation.easeOut(duration: 0.22)
    /// `swap`: words, a number or a colour replaced in place. `swapSeconds` is the same
    /// time for the one view that UIKit animates (the camera's picture).
    static let swapSeconds = 0.2
    static let swap = Animation.easeInOut(duration: swapSeconds)
    /// `reveal`: a block that appears, leaves or changes size inside a screen. No overshoot.
    static let reveal = Animation.timingCurve(0.2, 0, 0, 1, duration: 0.32)
    /// `move`: one stage of a screen replacing another. The old one leaves fast, the new
    /// one settles.
    static let leaveSeconds = 0.12
    static let leave = Animation.easeOut(duration: leaveSeconds)
    static let enter = Animation.easeOut(duration: 0.28)
    /// `draw`: the loop's line. `out` is how long the way out takes, `closing` the way back
    /// when the loop closes.
    static let out = 0.5
    static let closing = 0.6
    static func draw(_ seconds: Double = out) -> Animation { .easeInOut(duration: seconds) }
    /// `light`: the lit point and the check. The only things that overshoot.
    static let light = Animation.spring(response: 0.4, dampingFraction: 0.6)
    /// `breathe`: the halo while a sign-in is with the phone. One breath, in and out,
    /// takes `breath` seconds, on a sine.
    static let breath = 2.4
    static let breathe = Animation.timingCurve(0.37, 0, 0.63, 1, duration: breath / 2).repeatForever(autoreverses: true)

    /// How far something rises as it enters.
    static let rise: CGFloat = 8
    /// What enters waits this long for what leaves, so that the two are not read together.
    static let gap = 0.1
    /// How long a stage takes to arrive, near enough. The loop on it keeps still until then.
    static let arrival = 0.3

    /// A block inside a screen. Room is made for it, then it fades in as it rises. When
    /// it leaves it only fades, and the room closes after it (`room`).
    static func block(still: Bool) -> AnyTransition {
        if still { return .asymmetric(insertion: .opacity.animation(swap), removal: .opacity.animation(leave)) }
        return .asymmetric(insertion: .opacity.combined(with: .offset(y: rise)).animation(enter.delay(gap)), removal: .opacity.animation(leave))
    }

    /// For what is around a block that appears (`opening`) or leaves: it slides to its
    /// new place. With Reduce Motion nothing slides: it is in its new place at once when
    /// the block comes, and in one step, once the block has faded, when it goes. That
    /// way nothing is ever drawn over what is still fading.
    static func room(opening: Bool, still: Bool) -> Animation? {
        if still { return opening ? nil : .linear(duration: 0.01).delay(leaveSeconds) }
        return opening ? reveal : reveal.delay(gap)
    }

    /// A stage of a screen: as a block, but it waits for the stage before it to leave.
    /// `rises` is false for a stage that fills the screen with a picture (the camera).
    static func stage(still: Bool, rises: Bool = true) -> AnyTransition {
        let arrives = still || !rises
            ? AnyTransition.opacity.animation((still ? swap : enter).delay(gap))
            : AnyTransition.opacity.combined(with: .offset(y: rise)).animation(enter.delay(gap))
        return .asymmetric(insertion: arrives, removal: .opacity.animation(leave))
    }

    /// Words replaced in place: the old ones go, then the new ones come.
    static let words = AnyTransition.asymmetric(insertion: .opacity.animation(swap.delay(gap)), removal: .opacity.animation(leave))

    /// The same for words that are both laid out and shown one at a time.
    static func words(shown: Bool) -> Animation {
        shown ? swap.delay(gap) : leave
    }
}

extension View {
    /// Words that change in place fade through, instead of being cut.
    func swaps<Value: Hashable>(on value: Value) -> some View {
        id(value).transition(Motion.words).moves(on: value)
    }

    /// For what holds stages, or words that replace each other: a change of `value` is
    /// one that moves. What leaves can only fade out inside such a change; without it
    /// SwiftUI takes it away at once. The times are those of the transitions themselves.
    func moves<Value: Equatable>(on value: Value) -> some View {
        animation(Motion.swap, value: value)
    }

    /// `press`: dims under the finger, quickly, and comes back a little slower. Nothing
    /// bounces, and nothing changes size: a scale, even of exactly one while the button
    /// is at rest, moves what is inside it off the pixel grid.
    func press(_ pressed: Bool, dim: Double) -> some View {
        opacity(pressed ? dim : 1)
            .animation(pressed ? Motion.pressIn : Motion.pressOut, value: pressed)
    }
}

/// The background of every screen: far is pale and cool, near is warm. It runs under the
/// system bars.
struct Backdrop: View {
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        LinearGradient(
            stops: [
                .init(color: Theme.sky, location: 0),
                .init(color: Theme.mid, location: scheme == .dark ? 0.5 : 0.46),
                .init(color: Theme.ground, location: 1),
            ],
            startPoint: .top,
            endPoint: .bottom
        )
        .ignoresSafeArea()
    }
}

// MARK: Type

/// How much the person's text size setting enlarges type. Running text follows the body
/// curve (about 135 % at the largest ordinary size), display type the gentler one of
/// large titles.
enum TypeScale {
    static func text(_ size: DynamicTypeSize) -> CGFloat {
        factor(.body, size)
    }

    static func display(_ size: DynamicTypeSize) -> CGFloat {
        factor(.largeTitle, size)
    }

    private static func factor(_ style: UIFont.TextStyle, _ size: DynamicTypeSize) -> CGFloat {
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
        return UIFontMetrics(forTextStyle: style).scaledValue(for: 100, compatibleWith: traits) / 100
    }
}

/// One of the system-font styles. Everything that is not display type is set in these.
struct TypeStyle {
    var size: CGFloat
    var weight = Font.Weight.regular
    /// The line height as a multiple of the size. Nil is the font's own.
    var leading: CGFloat?
    /// Tracking, in ems.
    var tracking: CGFloat = 0

    /// The sentence that says who asks and where: names in it are semibold.
    static let lede = TypeStyle(size: 20, leading: 1.32, tracking: -0.005)
    /// The line under a statement on the home screen.
    static let ledeSmall = TypeStyle(size: 18, leading: 1.32, tracking: -0.005)
    static let body = TypeStyle(size: 15.5, leading: 1.42)
    static let bodyLarge = TypeStyle(size: 16.5, leading: 1.42)
    static let caption = TypeStyle(size: 13, weight: .medium)
    static let section = TypeStyle(size: 13, weight: .semibold)
    static let footer = TypeStyle(size: 13, leading: 1.4)
    static let rowTitle = TypeStyle(size: 16.5, weight: .semibold)
    static let rowValue = TypeStyle(size: 16.5, weight: .medium)
    static let rowDetail = TypeStyle(size: 13.5)
    static let button = TypeStyle(size: 17, weight: .semibold)
    static let smallButton = TypeStyle(size: 15, weight: .semibold)
    static let note = TypeStyle(size: 14.5, leading: 1.4)
    static let step = TypeStyle(size: 16, leading: 1.35)
    static let trackName = TypeStyle(size: 13, weight: .semibold)
    static let trackDetail = TypeStyle(size: 12.5, weight: .medium)

    func font(_ scale: CGFloat) -> Font {
        .system(size: size * scale, weight: weight)
    }

    /// The same font for measuring.
    func measure(_ scale: CGFloat) -> UIFont {
        let weights: [Font.Weight: UIFont.Weight] = [.regular: .regular, .medium: .medium, .semibold: .semibold, .bold: .bold]
        return .systemFont(ofSize: size * scale, weight: weights[weight] ?? .regular)
    }

    /// The height of one line.
    func pitch(_ scale: CGFloat) -> CGFloat {
        leading.map { $0 * size * scale } ?? measure(scale).lineHeight
    }
}

private struct Typed: ViewModifier {
    let style: TypeStyle
    @Environment(\.dynamicTypeSize) private var dynamic

    func body(content: Content) -> some View {
        let scale = TypeScale.text(dynamic)
        // What the line height adds to the font's own goes between the lines, and half of
        // it above the first and below the last, as on a web page: distances between
        // blocks then mean the same thing here as on the board.
        let extra = max(0, style.pitch(scale) - style.measure(scale).lineHeight)
        content
            .font(style.font(scale))
            .tracking(style.tracking * style.size * scale)
            .lineSpacing(extra)
            .padding(.vertical, extra / 2)
    }
}

extension View {
    /// Sets text in one of the system-font styles, at the person's text size.
    func type(_ style: TypeStyle) -> some View {
        modifier(Typed(style: style))
    }
}

/// The display typeface: Archivo, with its width axis. It goes wide for short text and
/// narrow for long addresses. Used for the sign-in host, the one-line statements and the
/// brand name, and for nothing else.
enum Display {
    /// The file is `Archivo.ttf` in the bundle (`UIAppFonts`), family name "Archivo".
    /// Its two axes are set through the descriptor's variation attribute, by tag.
    static func font(_ size: CGFloat, width: CGFloat = 125, weight: CGFloat = 640) -> UIFont {
        let weightAxis = 0x7767_6874 // "wght"
        let widthAxis = 0x7764_7468 // "wdth"
        let descriptor = UIFontDescriptor(fontAttributes: [
            .family: "Archivo",
            UIFontDescriptor.AttributeName(rawValue: kCTFontVariationAttribute as String): [weightAxis: weight, widthAxis: width],
        ])
        return UIFont(descriptor: descriptor, size: size)
    }

    /// Tracking in ems: -2 % when wide, -1 % when narrow.
    static func tracking(width: CGFloat) -> CGFloat {
        width >= 100 ? -0.02 : -0.01
    }

    /// The line height as a multiple of the size.
    static func leading(width: CGFloat) -> CGFloat {
        width > 75 ? 1.04 : 1.06
    }
}

/// A statement or a headline in display type. It wraps between words. A word too long
/// for a line breaks after a hyphen, and past that it gets smaller: nothing is ever cut.
struct DisplayText: View {
    let text: String
    var size: CGFloat
    var width: CGFloat = 125
    var weight: CGFloat = 640
    var color = Theme.ink
    var centred = false
    @Environment(\.dynamicTypeSize) private var dynamic

    init(_ text: String, size: CGFloat, width: CGFloat = 125, weight: CGFloat = 640, color: Color = Theme.ink, centred: Bool = false) {
        self.text = text
        self.size = size
        self.width = width
        self.weight = weight
        self.color = color
        self.centred = centred
    }

    var body: some View {
        let points = size * TypeScale.display(dynamic)
        let font = Display.font(points, width: width, weight: weight)
        let tracking = Display.tracking(width: width) * points
        let space = (" " as NSString).size(withAttributes: [.font: font]).width + tracking
        let pieces = Self.pieces(of: text)
        Flow(pitch: points * Display.leading(width: width), ascent: font.ascender, descent: -font.descender, space: space, centred: centred) {
            ForEach(pieces.indices, id: \.self) { index in
                Text(pieces[index].text)
                    .font(Font(font))
                    .tracking(tracking)
                    .lineLimit(1)
                    .minimumScaleFactor(0.3)
                    .layoutValue(key: Flow.JoinKey.self, value: pieces[index].join)
            }
        }
        .foregroundStyle(color)
        .frame(maxWidth: .infinity, alignment: centred ? .center : .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(text)
        .accessibilityAddTraits(.isHeader)
    }

    /// The words, and inside a word what follows each hyphen. A word stays whole when it
    /// fits on a line of its own.
    private static func pieces(of text: String) -> [(text: String, join: Flow.Join)] {
        var pieces: [(text: String, join: Flow.Join)] = []
        for word in text.split(separator: " ") {
            for (index, part) in word.afterEach("-").enumerated() {
                pieces.append((part, index == 0 ? .space : .soft))
            }
        }
        return pieces
    }
}

/// One line of display type that gets smaller rather than wrap: a computer's name.
struct DisplayLine: View {
    let text: String
    var size: CGFloat
    var width: CGFloat = 125
    @Environment(\.dynamicTypeSize) private var dynamic

    init(_ text: String, size: CGFloat, width: CGFloat = 125) {
        self.text = text
        self.size = size
        self.width = width
    }

    var body: some View {
        let points = size * TypeScale.display(dynamic)
        Text(text)
            .font(Font(Display.font(points, width: width)))
            .tracking(Display.tracking(width: width) * points)
            .foregroundStyle(Theme.ink)
            .lineLimit(1)
            .minimumScaleFactor(0.4)
            // Its own height first: a frame lower than the font's line would shrink it.
            .fixedSize(horizontal: false, vertical: true)
            .frame(height: points * Display.leading(width: width))
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityAddTraits(.isHeader)
    }
}

/// Where the person will sign in. It is what they check, so it stays on one line and is
/// never cut: the type goes from wide to narrow, then smaller. A host too long even for
/// the last step wraps after its dots.
struct HostText: View {
    let host: String
    @Environment(\.dynamicTypeSize) private var dynamic

    var body: some View {
        let scale = TypeScale.display(dynamic)
        ViewThatFits(in: .horizontal) {
            line(50 * scale, 125)
            line(48 * scale, 112)
            line(46 * scale, 100)
            line(42 * scale, 87)
            line(38 * scale, 75)
            line(34 * scale, 75)
            line(30 * scale, 75)
            // With enlarged text, one line at the ordinary size still beats two lines.
            if scale > 1 { line(30, 75) }
            wrapped(30 * scale)
        }
        .foregroundStyle(Theme.ink)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(host)
    }

    private func line(_ size: CGFloat, _ width: CGFloat) -> some View {
        Text(host)
            .font(Font(Display.font(size, width: width)))
            .tracking(Display.tracking(width: width) * size)
            .lineLimit(1)
            .frame(height: size * Display.leading(width: width))
    }

    private func wrapped(_ size: CGFloat) -> some View {
        let font = Display.font(size, width: 75)
        let labels = Substring(host).afterEach(".")
        return Flow(pitch: size * Display.leading(width: 75), ascent: font.ascender, descent: -font.descender, space: 0) {
            ForEach(labels.indices, id: \.self) { index in
                Text(labels[index])
                    .font(Font(font))
                    .tracking(Display.tracking(width: 75) * size)
                    .lineLimit(1)
                    .minimumScaleFactor(0.4)
                    .layoutValue(key: Flow.JoinKey.self, value: .open)
            }
        }
    }
}

extension Substring {
    /// This text cut after each `mark` that stands between two letters or digits.
    func afterEach(_ mark: Character) -> [String] {
        var parts: [String] = []
        var current = ""
        let characters = Array(self)
        for (index, character) in characters.enumerated() {
            current.append(character)
            let inside = index > 0 && index + 1 < characters.count
            if character == mark, inside, characters[index - 1].isLetterOrDigit, characters[index + 1].isLetterOrDigit {
                parts.append(current)
                current = ""
            }
        }
        if !current.isEmpty { parts.append(current) }
        return parts
    }
}

extension Character {
    fileprivate var isLetterOrDigit: Bool { isLetter || isNumber }
}

// MARK: Text that flows

/// Words and chips set one after another on lines of a fixed height, the way inline text
/// is set on a web page. SwiftUI's own text can do neither a chip inside a sentence nor a
/// line height below the font's own, and the design needs both.
struct Flow: Layout {
    /// What stands between a piece and the one before it.
    enum Join {
        /// A space. The line may break here.
        case space
        /// Nothing, and the line may break here: after a hyphen or a dot.
        case open
        /// Nothing. The line breaks here only when the pieces together are too long for a line.
        case soft
        /// Nothing, and no break: punctuation after a chip.
        case glued
    }

    struct JoinKey: LayoutValueKey {
        static let defaultValue = Join.space
    }

    /// A chip: a box that sits on the baseline, lifted by this much.
    struct BoxKey: LayoutValueKey {
        static let defaultValue: CGFloat? = nil
    }

    /// The height of a line.
    var pitch: CGFloat
    /// The text's own ascent and descent: where the baseline sits in a line.
    var ascent: CGFloat
    var descent: CGFloat
    /// The width of a space.
    var space: CGFloat
    var centred = false

    private struct Item {
        var index: Int
        var x: CGFloat
        var y: CGFloat = 0
        var size: CGSize
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        arrange(subviews, width: proposal.width ?? .infinity).size
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for item in arrange(subviews, width: bounds.width).items {
            subviews[item.index].place(at: CGPoint(x: bounds.minX + item.x, y: bounds.minY + item.y), proposal: ProposedViewSize(item.size))
        }
    }

    /// The first line's baseline, so that a number set beside a paragraph lines up with it.
    func explicitAlignment(of guide: VerticalAlignment, in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGFloat? {
        guard guide == .firstTextBaseline else { return nil }
        return bounds.minY + arrange(subviews, width: bounds.width).baseline
    }

    private func arrange(_ subviews: Subviews, width: CGFloat) -> (items: [Item], size: CGSize, baseline: CGFloat) {
        // Lines of pieces, left to right.
        var lines: [[Item]] = [[]]
        var x: CGFloat = 0
        func fitted(_ index: Int, _ size: CGSize) -> CGSize {
            size.width > width ? subviews[index].sizeThatFits(ProposedViewSize(width: width, height: nil)) : size
        }
        var first = 0
        while first < subviews.count {
            // Pieces with no break between them move together.
            var end = first + 1
            while end < subviews.count, subviews[end][JoinKey.self] == .soft || subviews[end][JoinKey.self] == .glued { end += 1 }
            let sizes = (first..<end).map { subviews[$0].sizeThatFits(.unspecified) }
            let together = sizes.reduce(0) { $0 + $1.width }
            var lead = x > 0 && subviews[first][JoinKey.self] == .space ? space : 0
            // To the next line when they do not fit here. Pieces too long for any line
            // start here if their first one fits, and break at their soft joins.
            let whole = together <= width + 0.5
            if x > 0, x + lead + (whole ? together : sizes[0].width) > width + 0.5 {
                lines.append([])
                x = 0
                lead = 0
            }
            x += lead
            for (offset, index) in (first..<end).enumerated() {
                if !whole, offset > 0, x > 0, x + sizes[offset].width > width + 0.5, subviews[index][JoinKey.self] == .soft {
                    lines.append([])
                    x = 0
                }
                let size = fitted(index, sizes[offset])
                lines[lines.count - 1].append(Item(index: index, x: x, size: size))
                x += size.width
            }
            first = end
        }

        // Each line is `pitch` high with the text centred in it. A box taller than that
        // makes its line taller.
        let half = (pitch - ascent - descent) / 2
        var items: [Item] = []
        var y: CGFloat = 0
        var widest: CGFloat = 0
        var firstBaseline: CGFloat?
        for line in lines {
            var above = ascent + half
            var below = descent + half
            var baselines: [CGFloat] = []
            for item in line {
                let baseline = subviews[item.index].dimensions(in: ProposedViewSize(item.size))[.firstTextBaseline]
                let lift = subviews[item.index][BoxKey.self]
                baselines.append(baseline + (lift ?? 0))
                if lift != nil {
                    above = max(above, baseline + (lift ?? 0))
                    below = max(below, item.size.height - baseline - (lift ?? 0))
                }
            }
            let length = line.last.map { $0.x + $0.size.width } ?? 0
            let shift = centred && width.isFinite ? max(0, (width - length) / 2) : 0
            for (offset, item) in line.enumerated() {
                items.append(Item(index: item.index, x: item.x + shift, y: y + above - baselines[offset], size: item.size))
            }
            if firstBaseline == nil { firstBaseline = y + above }
            y += above + below
            widest = max(widest, length)
        }
        return (items, CGSize(width: centred && width.isFinite ? width : widest, height: y), firstBaseline ?? 0)
    }
}

/// A sentence in which a command stands as a chip and a name stands out, set as one
/// paragraph: "`claude auth login` on **studio-mac** wants you to sign in at".
struct Sentence: View {
    enum Part {
        case plain(String)
        /// A name: semibold.
        case strong(String)
        /// A command, in a chip.
        case chip(String)
    }

    let parts: [Part]
    var style = TypeStyle.lede
    var color = Theme.ink
    /// The colour of names, where it differs from the rest.
    var strong: Color?
    var chipSize: CGFloat = 14.5
    var chipFill = Theme.tonal
    var centred = false
    @Environment(\.dynamicTypeSize) private var dynamic

    init(_ parts: [Part], style: TypeStyle = .lede, color: Color = Theme.ink, strong: Color? = nil, chipSize: CGFloat = 14.5, chipFill: Color = Theme.tonal, centred: Bool = false) {
        self.parts = parts
        self.style = style
        self.color = color
        self.strong = strong
        self.chipSize = chipSize
        self.chipFill = chipFill
        self.centred = centred
    }

    private struct Piece {
        var part: Part
        var join: Flow.Join
    }

    var body: some View {
        let scale = TypeScale.text(dynamic)
        let font = style.measure(scale)
        let tracking = style.tracking * style.size * scale
        let space = (" " as NSString).size(withAttributes: [.font: font]).width + tracking
        let pieces = self.pieces
        Flow(pitch: style.pitch(scale), ascent: font.ascender, descent: -font.descender, space: space, centred: centred) {
            ForEach(pieces.indices, id: \.self) { index in
                Group {
                    switch pieces[index].part {
                    case .plain(let word):
                        Text(word).font(style.font(scale)).tracking(tracking).foregroundStyle(color)
                    case .strong(let word):
                        Text(word).font(style.font(scale).weight(.semibold)).tracking(tracking).foregroundStyle(strong ?? color)
                    case .chip(let command):
                        // A chip sits one point above the baseline of the words around it.
                        CommandChip(command: command, size: chipSize, fill: chipFill)
                            .layoutValue(key: Flow.BoxKey.self, value: 1)
                    }
                }
                .layoutValue(key: Flow.JoinKey.self, value: pieces[index].join)
            }
        }
        .frame(maxWidth: .infinity, alignment: centred ? .center : .leading)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken)
    }

    /// One piece for each word and each chip. Words may also break after a hyphen, as
    /// they do on a web page.
    private var pieces: [Piece] {
        var pieces: [Piece] = []
        var spaced = true
        for part in parts {
            switch part {
            case .chip:
                pieces.append(Piece(part: part, join: spaced ? .space : .glued))
                spaced = false
            case .plain(let text), .strong(let text):
                if text.first?.isWhitespace == true { spaced = true }
                for word in text.split(whereSeparator: \.isWhitespace) {
                    for (index, fragment) in word.afterEach("-").enumerated() {
                        let join: Flow.Join = index > 0 ? .open : spaced ? .space : .glued
                        if case .strong = part {
                            pieces.append(Piece(part: .strong(fragment), join: join))
                        } else {
                            pieces.append(Piece(part: .plain(fragment), join: join))
                        }
                    }
                    spaced = true
                }
                spaced = text.last?.isWhitespace == true
            }
        }
        return pieces
    }

    private var spoken: String {
        parts.map { part in
            switch part {
            case .plain(let text), .strong(let text), .chip(let text): text
            }
        }.joined()
    }
}

/// A command, monospaced, in a chip: at most two lines, then cut in the middle.
struct CommandChip: View {
    let command: String
    var size: CGFloat = 14.5
    var fill = Theme.tonal
    @Environment(\.dynamicTypeSize) private var dynamic

    var body: some View {
        Text(command)
            .font(.system(size: size * TypeScale.text(dynamic), weight: .medium, design: .monospaced))
            .foregroundStyle(Theme.ink)
            .lineLimit(2)
            .truncationMode(.middle)
            .multilineTextAlignment(.leading)
            .padding(.horizontal, 9)
            .padding(.vertical, 4)
            .background(fill, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
            .accessibilityLabel("Command \(command)")
    }
}

// MARK: The mark

/// The Farloop mark: a loop pulled far, with a lit point at its far end. The numbers are
/// those of `docs/brand/mark.svg`: drawn level on a 32 by 32 grid, then turned 30 degrees
/// so that it points up and away.
struct Mark: View {
    var size: CGFloat = 30
    var ink = Theme.ink
    var point = Theme.go

    var body: some View {
        ZStack {
            MarkPart(point: false).fill(ink)
            MarkPart(point: true).fill(point)
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}

private struct MarkPart: Shape {
    /// The lit point, or the loop that stops short of it.
    let point: Bool

    func path(in rect: CGRect) -> Path {
        let unit = min(rect.width, rect.height) / 32
        let place = CGAffineTransform(translationX: -16, y: -16)
            .concatenating(CGAffineTransform(rotationAngle: -.pi / 6))
            .concatenating(CGAffineTransform(scaleX: unit, y: unit))
            .concatenating(CGAffineTransform(translationX: rect.midX, y: rect.midY))
        func circle(_ radius: CGFloat) -> Path {
            Path(ellipseIn: CGRect(x: 26.5 - radius, y: 16 - radius, width: 2 * radius, height: 2 * radius))
        }
        if point { return circle(4.1).applying(place) }
        return Path(roundedRect: CGRect(x: 4, y: 9, width: 22.5, height: 14), cornerRadius: 7, style: .circular)
            .strokedPath(StrokeStyle(lineWidth: 2.8))
            .subtracting(circle(5.6))
            .applying(place)
    }
}

/// The mark and the name, top left on the home screen.
struct Brand: View {
    @Environment(\.dynamicTypeSize) private var dynamic

    var body: some View {
        let size = 22 * TypeScale.display(dynamic)
        HStack(spacing: 8) {
            Mark(size: 30)
            Text("Farloop")
                .font(Font(Display.font(size, width: 112, weight: 680)))
                .tracking(-0.02 * size)
                .foregroundStyle(Theme.ink)
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
        }
    }
}

// MARK: Buttons

/// An ink pill, full width: the one thing to do on a screen. `small` is the one action
/// inside a warning box.
struct PrimaryButtonStyle: ButtonStyle {
    var small = false
    @Environment(\.isEnabled) private var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .type(small ? .smallButton : .button)
            .foregroundStyle(enabled ? Theme.onInk : Theme.ink3)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 20)
            .padding(.vertical, 8)
            .frame(maxWidth: small ? nil : .infinity, minHeight: small ? 44 : 58)
            .background(enabled ? Theme.ink : Theme.tonal, in: RoundedRectangle(cornerRadius: small ? 22 : 29))
            .animation(Motion.swap, value: enabled)
            .press(configuration.isPressed, dim: 0.8)
            .contentShape(Rectangle())
    }
}

/// A tonal pill: the second thing to do, full width, or `small` inside a card.
struct TonalButtonStyle: ButtonStyle {
    var small = false

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .type(small ? .smallButton : .button)
            .foregroundStyle(Theme.ink)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 20)
            .padding(.vertical, 8)
            .frame(maxWidth: small ? nil : .infinity, minHeight: small ? 44 : 58)
            .background(Theme.tonal, in: RoundedRectangle(cornerRadius: small ? 22 : 29))
            .press(configuration.isPressed, dim: 0.6)
            .contentShape(Rectangle())
    }
}

/// Text only, under the primary button. Destructive actions are this in red, never a
/// filled red button.
struct QuietButtonStyle: ButtonStyle {
    var color = Theme.ink

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .type(.button)
            .foregroundStyle(color)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 12)
            .frame(maxWidth: .infinity, minHeight: 50)
            .press(configuration.isPressed, dim: 0.5)
            .contentShape(Rectangle())
    }
}

extension ButtonStyle where Self == PrimaryButtonStyle {
    static var primary: PrimaryButtonStyle { PrimaryButtonStyle() }
    static var smallPrimary: PrimaryButtonStyle { PrimaryButtonStyle(small: true) }
}

extension ButtonStyle where Self == TonalButtonStyle {
    static var tonal: TonalButtonStyle { TonalButtonStyle() }
    static var smallTonal: TonalButtonStyle { TonalButtonStyle(small: true) }
}

extension ButtonStyle where Self == QuietButtonStyle {
    static var quiet: QuietButtonStyle { QuietButtonStyle() }
    static var destructive: QuietButtonStyle { QuietButtonStyle(color: Theme.red) }
}

/// A round button that is only an icon, 44 across. `label` is what VoiceOver says.
///
/// On iOS 26 it is the system's glass, and before that the card's fill. Glass goes on
/// these and on nothing else: not on the primary button, the cards or the track.
struct RoundButton: View {
    let symbol: String
    let label: String
    /// Over the camera: white on a dark veil, or the other way round when `lit`.
    var overCamera = false
    var lit = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: 17, weight: .medium))
                .contentTransition(.opacity)
                .foregroundStyle(overCamera ? (lit ? Color.black : Color.white) : Theme.ink)
                .frame(width: 44, height: 44)
                .modifier(RoundSurface(overCamera: overCamera, lit: lit))
                .contentShape(Circle())
                // On or off: the symbol and its ground are swapped, not cut.
                .animation(Motion.swap, value: lit)
                .animation(Motion.swap, value: symbol)
        }
        .buttonStyle(RoundButtonStyle())
        .accessibilityLabel(label)
    }
}

/// `press`, as for every other button: it dims under the finger and comes back.
private struct RoundButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .press(configuration.isPressed, dim: 0.6)
    }
}

private struct RoundSurface: ViewModifier {
    let overCamera: Bool
    let lit: Bool

    func body(content: Content) -> some View {
        if overCamera {
            // Both grounds are there, so that one can fade into the other.
            content.background {
                ZStack {
                    Circle().fill(.ultraThinMaterial)
                    Circle().fill(Color.white).opacity(lit ? 1 : 0)
                }
            }
        } else if #available(iOS 26.0, *) {
            // The glass, without the system's interactive answer to the finger: that one
            // swells the button by a third and springs back, and only the loop may
            // overshoot (decision 037). `RoundButtonStyle` gives it the same press as
            // every other control.
            content.glassEffect(.regular, in: Circle())
        } else {
            content.background(Theme.surface, in: Circle())
        }
    }
}

// MARK: Cards and small parts

extension View {
    /// The surface fill, radius 28, no outline, no shadow. Rows inside are separated by a `Hairline`.
    func card(radius: CGFloat = Theme.cardRadius, padding: EdgeInsets = EdgeInsets(top: 6, leading: 20, bottom: 6, trailing: 20)) -> some View {
        self
            .padding(padding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.surface, in: RoundedRectangle(cornerRadius: radius, style: .continuous))
    }

    /// The screen's background, under the safe areas too.
    func screen() -> some View {
        self
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background { Backdrop() }
    }
}

/// The line between two rows of a card.
struct Hairline: View {
    var body: some View {
        Rectangle()
            .fill(Theme.hairline)
            .frame(height: 1)
    }
}

/// The small drawings in a result circle and on the check disc, on the board's 24 grid.
struct Glyph: Shape {
    enum Kind {
        case check, cross, dash
    }

    let kind: Kind

    func path(in rect: CGRect) -> Path {
        let unit = min(rect.width, rect.height) / 24
        func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: rect.midX + (x - 12) * unit, y: rect.midY + (y - 12) * unit)
        }
        var path = Path()
        switch kind {
        case .check:
            path.move(to: point(5, 12.5))
            path.addLine(to: point(9.5, 17))
            path.addLine(to: point(19, 7.5))
        case .cross:
            path.move(to: point(7, 7))
            path.addLine(to: point(17, 17))
            path.move(to: point(17, 7))
            path.addLine(to: point(7, 17))
        case .dash:
            path.move(to: point(6.5, 12))
            path.addLine(to: point(17.5, 12))
        }
        return path
    }

    /// Drawn with the board's line, 2.8 on the 24 grid, at this size.
    func drawn(_ color: Color, size: CGFloat) -> some View {
        stroke(color, style: StrokeStyle(lineWidth: 2.8 * size / 24, lineCap: .round, lineJoin: .round))
            .frame(width: size, height: size)
    }
}

/// A warning in a soft amber box: words, and under them at most one small button.
struct WarningBox<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) { content }
            .padding(.horizontal, 16)
            .padding(.vertical, 14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.amberSoft, in: RoundedRectangle(cornerRadius: 20, style: .continuous))
    }
}

extension WarningBox where Content == WarningWords {
    /// For words that come from the engine or the system, shown as they are.
    init(verbatim text: String) {
        self.init { WarningWords(text: text) }
    }
}

struct WarningWords: View {
    let text: String

    var body: some View {
        Text(verbatim: text)
            .type(.note)
            .foregroundStyle(Theme.ink)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A scrolling screen with its buttons held at the bottom, 30 above the screen's edge.
/// `top` is how far under the status bar the content starts: 22, or further down for the
/// screens that open on the track.
struct Page<Content: View, Buttons: View>: View {
    var top: CGFloat = 22
    @ViewBuilder var content: Content
    @ViewBuilder var buttons: Buttons

    var body: some View {
        Group {
            if Buttons.self == EmptyView.self {
                scroller
            } else {
                VStack(spacing: 0) {
                    scroller
                        // What scrolls under the buttons fades out before it gets there.
                        .mask {
                            VStack(spacing: 0) {
                                Color.black
                                LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom)
                                    .frame(height: 20)
                            }
                            .ignoresSafeArea(edges: .top)
                        }
                    VStack(spacing: 6) { buttons }
                        .padding(.horizontal, Theme.margin)
                        .padding(.bottom, Theme.bottom)
                }
                .ignoresSafeArea(.container, edges: .bottom)
            }
        }
        .statusVeil()
        .screen()
    }

    private var scroller: some View {
        ScrollView {
            content
                .padding(.horizontal, Theme.margin)
                .padding(.top, top)
                .padding(.bottom, 24)
                .frame(maxWidth: .infinity, alignment: .topLeading)
        }
        .scrollBounceBehavior(.basedOnSize)
    }
}

extension Page where Buttons == EmptyView {
    /// A screen with nothing held at the bottom: it scrolls to the edge.
    init(top: CGFloat = 22, @ViewBuilder content: () -> Content) {
        self.init(top: top, content: content) { EmptyView() }
    }
}

extension View {
    /// What scrolls up under the status bar fades into the background there, so that it
    /// never runs through the clock.
    func statusVeil() -> some View {
        overlay(alignment: .top) {
            GeometryReader { geometry in
                let inset = geometry.safeAreaInsets.top
                // The same gradient as behind the screen, shown only over the status bar.
                Backdrop()
                    .mask(alignment: .top) {
                        LinearGradient(
                            stops: [.init(color: .black, location: 0), .init(color: .black, location: max(0, inset - 6) / (inset + 10)), .init(color: .clear, location: 1)],
                            startPoint: .top,
                            endPoint: .bottom
                        )
                        .frame(height: inset + 10)
                        .offset(y: -inset)
                    }
                    .allowsHitTesting(false)
            }
        }
    }
}
