import SwiftUI
import UIKit

/// The loop between two stations: the computer on the left, this phone on the right. It
/// is on every screen and shows where the sign-in is. The upper edge is the way out, the
/// lower edge is the way back.
///
/// It is drawn here from scratch: each edge is a path of its own that can be drawn and
/// animated by itself, and the dots are set one by one. The geometry is that of `track()`
/// in `docs/brand/concept/board.html`.
struct LoopTrack: View {
    enum Phase: Hashable {
        /// In reach, nothing under way: the whole loop, the lit point at the far end.
        case idle
        /// A sign-in is with the phone: the way back is still dotted, the point has a halo.
        case out
        /// The result was sent and the computer has not answered: the way back grows from the right.
        case returning
        /// Signed in: the loop is closed, with a check where it started.
        case closed
        /// Denied, expired, not signed in: the way back stays dotted, nothing is lit.
        case ended
        /// Out of reach: the line gives way to dots past the middle, the far station is amber.
        case broken
        /// Not joined yet, or connecting: all dots.
        case pairing
    }

    /// The two lines under one end of the track.
    struct End: Hashable {
        var name: String
        var detail = ""
        /// The second line in amber: "out of reach".
        var warns = false
    }

    var phase: Phase
    /// What it shows first when it appears, before it moves on to `phase`: the screen
    /// that says how a sign-in ended opens on the loop as it was a moment before.
    var from: Phase?
    /// The small track for rows in lists: 58 wide, no labels.
    var small = false
    /// With `out`: when the request runs out. The time left sits on the lower edge.
    var expires: Date?
    /// What VoiceOver says, once, a minute before that.
    var lastMinute = "This sign-in request expires in one minute."
    var left: End?
    var right: End?
    /// A request has just come in: the upper edge draws itself, then the point springs in.
    var arrives = false
    /// Waiting for the other side to answer: the dots travel round the loop.
    var searching = false
    /// The track is on a stage that fades in: it keeps still until the stage has arrived
    /// (`Motion.arrival`), and only then moves on.
    var waitsForStage = false
    /// What the track says in words, for VoiceOver. The track is one element.
    var spoken: String

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var dynamic

    var body: some View {
        if let expires, phase == .out {
            TimelineView(.periodic(from: expires.addingTimeInterval(-3600), by: 1)) { context in
                let seconds = max(0, expires.timeIntervalSince(context.date))
                track(timeLeft: seconds)
                    .accessibilityValue(Self.spoken(seconds))
                    .accessibilityAddTraits(.updatesFrequently)
                    .onChange(of: seconds < 60) { _, low in
                        // Said once, when it starts to matter.
                        if low, seconds > 0 { UIAccessibility.post(notification: .announcement, argument: lastMinute) }
                    }
            }
        } else {
            track(timeLeft: nil)
        }
    }

    private func track(timeLeft: TimeInterval?) -> some View {
        let metrics = small ? Metrics.small : Metrics.full
        return VStack(spacing: 0) {
            Group {
                if small {
                    // A fixed width: nothing to measure, and it moves with its row.
                    drawing(metrics, width: Metrics.smallWidth, timeLeft: timeLeft)
                } else {
                    GeometryReader { geometry in
                        drawing(metrics, width: geometry.size.width, timeLeft: timeLeft)
                    }
                }
            }
            .frame(height: metrics.height)
            // With reduce motion on, a change of state is a cross-fade. Otherwise the
            // drawing animates itself, and this must not get in its way.
            .animation(Motion.swap, value: reduceMotion ? phase : nil)
            if left != nil || right != nil {
                labels
            }
        }
        .frame(width: small ? Metrics.smallWidth : nil)
        // On the board the full-size track stands on a line of text, which leaves this
        // much under it before whatever comes next.
        .padding(.bottom, small ? 0 : 3.5)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken)
    }

    @ViewBuilder private func drawing(_ metrics: Metrics, width: CGFloat, timeLeft: TimeInterval?) -> some View {
        if reduceMotion {
            // No drawing, no springs: one state fades into the next.
            TrackDrawing(metrics: metrics, width: width, phase: phase, from: nil, arrives: false, searching: false, waits: false, still: true, timeLeft: timeLeft)
                .id(phase)
                .transition(.opacity)
        } else {
            TrackDrawing(metrics: metrics, width: width, phase: phase, from: from, arrives: arrives, searching: searching, waits: waitsForStage, still: false, timeLeft: timeLeft)
        }
    }

    /// Under each end: a name, and under it one line. Left-aligned under the left
    /// station, right-aligned under the right.
    private var labels: some View {
        HStack(alignment: .top, spacing: 12) {
            label(left, .leading)
            Spacer(minLength: 0)
            label(right, .trailing)
        }
        .padding(.horizontal, 2)
        .padding(.top, 3.5)
        .padding(.bottom, 4)
        // Room for both lines, whether or not there is a second one.
        .frame(minHeight: 40 * TypeScale.text(dynamic), alignment: .top)
    }

    @ViewBuilder private func label(_ end: End?, _ side: HorizontalAlignment) -> some View {
        if let end {
            VStack(alignment: side, spacing: 2) {
                Text(end.name)
                    .type(.trackName)
                    .foregroundStyle(Theme.ink)
                    .swaps(on: end.name)
                if !end.detail.isEmpty {
                    // "connecting…" becomes "in reach": the words are swapped, not cut.
                    Text(end.detail)
                        .type(.trackDetail)
                        .foregroundStyle(end.warns ? Theme.amber : Theme.ink2)
                        .swaps(on: end)
                }
            }
            .lineLimit(2)
            .multilineTextAlignment(side == .leading ? .leading : .trailing)
        }
    }

    /// Whole minutes while there are several, then ten-second steps: VoiceOver should not
    /// find a new value every second.
    private static func spoken(_ left: TimeInterval) -> String {
        let seconds = Int(left)
        if seconds >= 120 { return "\(seconds / 60) minutes left" }
        if seconds >= 60 { return "1 minute left" }
        return "\(max(10, (seconds + 9) / 10 * 10)) seconds left"
    }

    /// How long the way back takes to draw before the check springs in. The success
    /// haptic waits as long.
    static let closing: TimeInterval = Motion.closing
    /// How long the way out takes to draw, when a computer is joined, before the point
    /// lights. The haptic for a pairing waits as long.
    static let joining: TimeInterval = Motion.out

    /// How much longer a track that `waitsForStage` keeps still, when its stage came up
    /// at `since`. What goes with the track's motion (a haptic) waits as long.
    static func hold(since: Date) -> TimeInterval {
        max(0, Motion.arrival - Date().timeIntervalSince(since))
    }

    // MARK: Geometry

    /// A stadium whose ends are half circles, a station on the line at each end.
    struct Metrics {
        /// Half the stadium's height.
        let radius: CGFloat
        let line: CGFloat
        /// The radius of a station's ring.
        let station: CGFloat

        /// As wide as the content, 60 high.
        static let full = Metrics(radius: 30, line: 3, station: 9)
        /// 58 wide, 20 high.
        static let small = Metrics(radius: 10, line: 2.3, station: 4)
        static let smallWidth: CGFloat = 58

        /// From the side of the drawing to the middle of a station.
        var inset: CGFloat { station + 3 }
        /// From the top of the drawing to the upper edge.
        var top: CGFloat { 12 }
        var height: CGFloat { top + 2 * radius + 14 }
    }
}

/// One edge of the stadium, from station to station: the upper one runs left to right
/// (the way out), the lower one right to left (the way back).
private struct LoopEdge: Shape {
    let upper: Bool
    let metrics: LoopTrack.Metrics

    func path(in rect: CGRect) -> Path {
        let radius = metrics.radius
        let left = rect.minX + metrics.inset
        let right = rect.maxX - metrics.inset
        let middle = rect.minY + metrics.top + radius
        var path = Path()
        if upper {
            path.move(to: CGPoint(x: left, y: middle))
            path.addArc(center: CGPoint(x: left + radius, y: middle), radius: radius, startAngle: .degrees(180), endAngle: .degrees(270), clockwise: false)
            path.addLine(to: CGPoint(x: right - radius, y: middle - radius))
            path.addArc(center: CGPoint(x: right - radius, y: middle), radius: radius, startAngle: .degrees(270), endAngle: .degrees(360), clockwise: false)
        } else {
            path.move(to: CGPoint(x: right, y: middle))
            path.addArc(center: CGPoint(x: right - radius, y: middle), radius: radius, startAngle: .degrees(0), endAngle: .degrees(90), clockwise: false)
            path.addLine(to: CGPoint(x: left + radius, y: middle + radius))
            path.addArc(center: CGPoint(x: left + radius, y: middle), radius: radius, startAngle: .degrees(90), endAngle: .degrees(180), clockwise: false)
        }
        return path
    }
}

/// The dots of one edge: round, three line widths apart. They are set one by one, evenly
/// between whatever they have to keep clear of (a station, the lit point's halo, the time
/// left), so that none is ever cut in half.
private struct LoopDots: Shape {
    let upper: Bool
    let metrics: LoopTrack.Metrics
    /// How far from the middle of each station the line stays hidden.
    let clearLeft: CGFloat
    let clearRight: CGFloat
    /// Only past the place where a broken loop gives way to dots.
    let broken: Bool
    /// The width left free in the middle of the edge, for the time left.
    let gap: CGFloat
    /// The dots travel along the edge: this is how far, as a share of one step.
    var travel: CGFloat
    let travelling: Bool

    var animatableData: CGFloat {
        get { travel }
        set { travel = newValue }
    }

    func path(in rect: CGRect) -> Path {
        let radius = metrics.radius
        let left = rect.minX + metrics.inset
        let right = rect.maxX - metrics.inset
        let middle = rect.minY + metrics.top + radius
        let span = max(right - left, 2 * radius)
        let flat = span - 2 * radius
        let quarter = .pi * radius / 2
        let length = 2 * quarter + flat

        /// The point at a distance along the edge, from where the edge starts.
        func point(_ distance: CGFloat) -> CGPoint {
            let onFlat = distance - quarter
            if upper {
                if distance <= quarter {
                    let angle = .pi + distance / radius
                    return CGPoint(x: left + radius + radius * cos(angle), y: middle + radius * sin(angle))
                }
                if onFlat <= flat { return CGPoint(x: left + radius + onFlat, y: middle - radius) }
                let angle = 1.5 * .pi + (onFlat - flat) / radius
                return CGPoint(x: right - radius + radius * cos(angle), y: middle + radius * sin(angle))
            }
            if distance <= quarter {
                let angle = distance / radius
                return CGPoint(x: right - radius + radius * cos(angle), y: middle + radius * sin(angle))
            }
            if onFlat <= flat { return CGPoint(x: right - radius - onFlat, y: middle + radius) }
            let angle = 0.5 * .pi + (onFlat - flat) / radius
            return CGPoint(x: left + radius + radius * cos(angle), y: middle + radius * sin(angle))
        }

        let dot = metrics.line / 2
        let period = 0.1 + 3 * metrics.line
        // Half the space between two dots is kept to anything a dot must not touch.
        let margin = dot + (period - 2 * dot) / 2
        /// How far along the curved end a dot is this far from the station it starts at.
        func along(_ away: CGFloat) -> CGFloat {
            2 * radius * asin(min(1, away / (2 * radius)))
        }
        var first = along((upper ? clearLeft : clearRight) + margin)
        var last = length - along((upper ? clearRight : clearLeft) + margin)
        if broken {
            let cut = quarter + 0.55 * span - radius
            if upper { first = cut + 3 * metrics.line } else { last = length - cut - 3 * metrics.line }
        }
        var stretches = [(first, last)]
        if gap > 0 {
            stretches = [(first, length / 2 - gap / 2 - margin), (length / 2 + gap / 2 + margin, last)]
        }

        var path = Path()
        func add(_ distance: CGFloat, _ size: CGFloat) {
            guard size > 0.01 else { return }
            let centre = point(distance)
            path.addEllipse(in: CGRect(x: centre.x - size, y: centre.y - size, width: 2 * size, height: 2 * size))
        }
        for (from, to) in stretches where to > from {
            let steps = max(1, Int(((to - from) / period).rounded()))
            let step = (to - from) / CGFloat(steps)
            if travelling {
                // A dot grows as it sets out and shrinks as it arrives.
                for index in -1...steps {
                    let distance = from + (CGFloat(index) + travel) * step
                    guard distance >= from, distance <= to else { continue }
                    add(distance, dot * min(1, min(distance - from, to - distance) / (0.45 * step)))
                }
            } else {
                for index in 0...steps { add(from + CGFloat(index) * step, dot) }
            }
        }
        return path
    }
}

/// The hole the far station makes in the line. It is there for a ring, and for a lit
/// point that is not yet (or no longer) large enough to cover the end of the line: the
/// line is never seen running through a ring that fades, or past a point that grows.
private struct StationHole: View, Animatable {
    var ring: CGFloat
    var lit: CGFloat

    var animatableData: AnimatablePair<CGFloat, CGFloat> {
        get { AnimatablePair(ring, lit) }
        set {
            ring = newValue.first
            lit = newValue.second
        }
    }

    var body: some View {
        // The point covers the end of the line from about four fifths of its size.
        let covered: CGFloat = min(1, max(0, (lit - 0.8) / 0.2))
        return Circle().opacity(Double(max(ring, 1 - covered)))
    }
}

/// What is drawn in one state, as numbers that can each be animated.
private struct Drawing: Equatable {
    /// How much of the upper edge is a solid line, from the left.
    var top: CGFloat = 1
    var topDots: CGFloat = 0
    /// How much of the lower edge is a solid line, from the right.
    var bottom: CGFloat = 1
    var bottomDots: CGFloat = 0
    /// 1 when the line gives way to dots past the middle.
    var broken: CGFloat = 0
    var leftRing: CGFloat = 1
    /// The far station as a ring: in ink, in amber, or dashed in ink3.
    var rightInk: CGFloat = 0
    var rightAmber: CGFloat = 0
    var rightDashed: CGFloat = 0
    /// The lit point at the far end, and its halo.
    var lit: CGFloat = 0
    var halo: CGFloat = 0
    /// The check disc where the loop started.
    var check: CGFloat = 0
    var pill: CGFloat = 0

    init(_ phase: LoopTrack.Phase) {
        switch phase {
        case .idle:
            lit = 1
        case .out:
            bottom = 0
            bottomDots = 1
            lit = 1
            halo = 1
            pill = 1
        case .returning:
            bottom = 0
            bottomDots = 1
            lit = 1
        case .closed:
            leftRing = 0
            rightInk = 1
            check = 1
        case .ended:
            bottom = 0
            bottomDots = 1
            rightInk = 1
        case .broken:
            topDots = 1
            bottomDots = 1
            broken = 1
            rightAmber = 1
        case .pairing:
            top = 0
            topDots = 1
            bottom = 0
            bottomDots = 1
            rightDashed = 1
        }
    }
}

private struct TrackDrawing: View {
    let metrics: LoopTrack.Metrics
    let width: CGFloat
    let phase: LoopTrack.Phase
    let from: LoopTrack.Phase?
    let arrives: Bool
    let searching: Bool
    /// The stage this track is on fades in: the track keeps still until it has arrived.
    let waits: Bool
    /// Reduce motion is on: nothing draws itself, nothing breathes.
    let still: Bool
    let timeLeft: TimeInterval?

    @State private var top: CGFloat
    @State private var topDots: CGFloat
    @State private var bottom: CGFloat
    @State private var bottomDots: CGFloat
    @State private var broken: CGFloat
    @State private var leftRing: CGFloat
    @State private var rightInk: CGFloat
    @State private var rightAmber: CGFloat
    @State private var rightDashed: CGFloat
    @State private var lit: CGFloat
    @State private var halo: CGFloat
    @State private var check: CGFloat
    @State private var pill: CGFloat
    @State private var breathing = false
    @State private var travel: CGFloat = 0
    /// The dots are travelling. They go on a little after `searching` ends: see `rest`.
    @State private var travels: Bool
    /// The state the dots are laid out for: what they keep clear of differs.
    @State private var dots: LoopTrack.Phase
    /// When this track came on screen, and the last move it was asked for.
    @State private var appeared = Date()
    @State private var asked = 0
    /// How often the dots have set out, so that an old `rest` does not stop a new search.
    @State private var searches = 0
    @Environment(\.dynamicTypeSize) private var dynamic

    /// One step of a travelling dot, in seconds. Not one of the tokens: it only says how
    /// fast "waiting for the other side" looks.
    private static let step = 0.9

    init(metrics: LoopTrack.Metrics, width: CGFloat, phase: LoopTrack.Phase, from: LoopTrack.Phase?, arrives: Bool, searching: Bool, waits: Bool, still: Bool, timeLeft: TimeInterval?) {
        self.metrics = metrics
        self.width = width
        self.phase = phase
        self.from = from
        self.arrives = arrives
        self.searching = searching
        self.waits = waits
        self.still = still
        self.timeLeft = timeLeft
        _travels = State(initialValue: searching && !still)
        var first = Drawing(from ?? phase)
        if from != nil { first.pill = 0 }
        if arrives, phase == .out, from == nil {
            first.top = 0
            first.lit = 0
            first.halo = 0
        }
        _top = State(initialValue: first.top)
        _topDots = State(initialValue: first.topDots)
        _bottom = State(initialValue: first.bottom)
        _bottomDots = State(initialValue: first.bottomDots)
        _broken = State(initialValue: first.broken)
        _leftRing = State(initialValue: first.leftRing)
        _rightInk = State(initialValue: first.rightInk)
        _rightAmber = State(initialValue: first.rightAmber)
        _rightDashed = State(initialValue: first.rightDashed)
        _lit = State(initialValue: first.lit)
        _halo = State(initialValue: first.halo)
        _check = State(initialValue: first.check)
        _pill = State(initialValue: first.pill)
        _dots = State(initialValue: from ?? phase)
    }

    var body: some View {
        let radius = metrics.radius
        let station = metrics.station
        let left = metrics.inset
        let right = width - metrics.inset
        let middle = metrics.top + radius
        // Along an edge, as a share of its length: where the line gives way to dots when
        // the loop is broken (55 % of the way across).
        let cut = self.cut
        let solid = StrokeStyle(lineWidth: metrics.line, lineCap: .round)
        let scale = TypeScale.text(dynamic)
        let pillWidth = 88 * scale
        // A ring hides the line under it. So does the lit point, out to where its halo ends.
        let ringClear = station + metrics.line / 2
        let rightClear = dots == .out || dots == .returning ? 1.9 * station : ringClear

        ZStack {
            ZStack {
                LoopDots(upper: true, metrics: metrics, clearLeft: ringClear, clearRight: rightClear, broken: dots == .broken, gap: 0, travel: travel, travelling: travels)
                    .fill(Theme.ink3)
                    .opacity(topDots)
                LoopDots(upper: false, metrics: metrics, clearLeft: ringClear, clearRight: rightClear, broken: dots == .broken, gap: dots == .out && timeLeft != nil ? pillWidth : 0, travel: travel, travelling: travels)
                    .fill(Theme.ink3)
                    .opacity(bottomDots)
            }
            // Where the dots are laid out anew inside an animation, the new ones fade in
            // over the old.
            .id(dots)
            .transition(.opacity)
            // The line, with a hole where a station's ring is: it does not show through.
            ZStack {
                LoopEdge(upper: true, metrics: metrics)
                    .trim(from: 0, to: top * (1 - broken * (1 - cut)))
                    .stroke(Theme.ink, style: solid)
                LoopEdge(upper: false, metrics: metrics)
                    .trim(from: broken * (1 - cut), to: max(bottom, broken * (1 - cut)))
                    .stroke(Theme.ink, style: solid)
                Circle()
                    .frame(width: 2 * ringClear, height: 2 * ringClear)
                    .position(x: left, y: middle)
                    .blendMode(.destinationOut)
                    .opacity(leftRing)
                // At the far end the hole also stays until the lit point has grown to
                // cover the line's end, and is back as soon as the point starts to go.
                StationHole(ring: max(rightInk, rightAmber, rightDashed), lit: lit)
                    .frame(width: 2 * ringClear, height: 2 * ringClear)
                    .position(x: right, y: middle)
                    .blendMode(.destinationOut)
            }
            .compositingGroup()

            ring(Theme.ink).position(x: left, y: middle).opacity(leftRing)
            ring(Theme.ink).position(x: right, y: middle).opacity(rightInk)
            ring(Theme.amber).position(x: right, y: middle).opacity(rightAmber)
            ring(Theme.ink3, dashed: true).position(x: right, y: middle).opacity(rightDashed)

            // The lit point: the one thing in colour, and only while something is live.
            Circle()
                .fill(Theme.goSoft)
                .frame(width: 3.8 * station, height: 3.8 * station)
                .scaleEffect(breathing ? 1.2 : 1)
                .opacity(breathing ? 0.5 : 1)
                .scaleEffect(max(halo, 0.01))
                .opacity(halo)
                .position(x: right, y: middle)
            Circle()
                .fill(Theme.go)
                .frame(width: 2 * station + 1, height: 2 * station + 1)
                .scaleEffect(max(lit, 0.01))
                .opacity(min(1, lit * 4))
                .position(x: right, y: middle)

            // Signed in: a disc with a check where the loop started.
            ZStack {
                Circle().fill(Theme.go)
                Glyph(kind: .check).drawn(.white, size: 22 * station / 9)
            }
            .frame(width: 3.8 * station, height: 3.8 * station)
            .scaleEffect(max(check, 0.01))
            .opacity(min(1, check * 4))
            .position(x: left + 4 * station / 9, y: middle)

            if let timeLeft {
                // The time left, counted second by second. Its digits roll in figures of
                // one width, so the word beside them does not shift; under a minute the
                // colour is swapped, not cut. With Reduce Motion nothing rolls.
                let seconds = Int(timeLeft)
                Text("\(seconds / 60):\(String(format: "%02d", seconds % 60)) left")
                    .font(.system(size: 12.5 * scale, weight: .semibold).monospacedDigit())
                    .foregroundStyle(timeLeft < 60 ? Theme.amber : Theme.ink)
                    .lineLimit(1)
                    .fixedSize()
                    .contentTransition(still ? .identity : .numericText(countsDown: true))
                    .animation(still ? nil : Motion.swap, value: seconds)
                    .animation(Motion.swap, value: timeLeft < 60)
                    .position(x: width / 2, y: middle + radius)
                    .opacity(pill)
            }
        }
        .frame(width: width, height: metrics.height)
        .onAppear(perform: begin)
        .onChange(of: phase) { _, phase in go(to: phase) }
        .onChange(of: searching) { _, searching in
            if searching { setOut() } else { rest() }
        }
    }

    private func ring(_ color: Color, dashed: Bool = false) -> some View {
        Circle()
            .stroke(color, style: StrokeStyle(lineWidth: metrics.line, dash: dashed ? [2.5, 4] : []))
            .frame(width: 2 * metrics.station, height: 2 * metrics.station)
    }

    // MARK: Motion

    private func begin() {
        guard !still else { return }
        if arrives, phase == .out, from == nil {
            // A request has come in: the way out draws from the computer to this phone,
            // then the point lights up, and its halo opens after it.
            withAnimation(Motion.draw()) { top = 1 }
            withAnimation(Motion.light.delay(Motion.out)) { lit = 1 }
            withAnimation(.easeOut(duration: Motion.out).delay(Motion.out + 0.15)) { halo = 1 }
        } else if from != nil {
            go(to: phase)
        }
        // While a sign-in is with the phone, the halo breathes.
        if phase == .out {
            withAnimation(Motion.breathe) { breathing = true }
        }
        if searching { setOut() }
    }

    /// Moves to a state: at once, or as soon as the stage this track is on has arrived.
    /// Of several moves asked for while it waits, only the last is made.
    private func go(to phase: LoopTrack.Phase) {
        asked += 1
        let mine = asked
        let wait = waits && !still ? Motion.arrival - Date().timeIntervalSince(appeared) : 0
        guard wait > 0.01 else { return move(to: phase) }
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) {
            if asked == mine { move(to: phase) }
        }
    }

    /// The dots set out round the loop, for as long as one side waits for the other.
    private func setOut() {
        guard !still else { return }
        searches += 1
        travels = true
        withAnimation(.linear(duration: Self.step).repeatForever(autoreverses: false)) { travel = 1 }
    }

    /// The other side has answered. Dots that are about to go under the line keep
    /// travelling until they are gone, so that none jumps back to its place; then
    /// nothing runs any more.
    private func rest() {
        let stop = {
            travels = false
            // An animation that ends takes the place of the one that never does. Set
            // without one, the value would go on running unseen.
            withAnimation(.linear(duration: 0.01)) { travel = 0 }
        }
        // Only where the dots are on their way out. Anywhere else they stop at once.
        guard phase == .idle || phase == .closed, !still else { return stop() }
        let mine = searches
        DispatchQueue.main.asyncAfter(deadline: .now() + Motion.arrival + Motion.out + Motion.closing + 0.4) {
            if searches == mine { stop() }
        }
    }

    /// Along an edge, as a share of its length: where the line gives way to dots when the
    /// loop is broken (55 % of the way across).
    private var cut: CGFloat {
        let span = max(width - 2 * metrics.inset, 2 * metrics.radius)
        let length = .pi * metrics.radius + span - 2 * metrics.radius
        return (.pi * metrics.radius / 2 + 0.55 * span - metrics.radius) / length
    }

    private func move(to phase: LoopTrack.Phase) {
        let target = Drawing(phase)
        // A loop that was all dots and is now broken: the half that holds is about to
        // grow over its dots, so they keep their places until it has.
        let grows = phase == .broken && top < 0.5 && bottom < 0.5 && !still
        // Where no dots are left at the end, those on their way out stay where they are.
        if phase != .idle, phase != .closed, !grows { dots = phase }
        guard !still else { return set(target) }
        // `broken` also says how far the line that holds reaches from the computer's
        // station: at 1 to the place where it gives way, at this value not at all.
        let withdrawn = 1 / (1 - cut)
        switch phase {
        case .broken where grows:
            // The half that holds grows out of the computer's station, on both edges at
            // once. (Moved as any other change, a loose piece of line would travel along
            // the lower edge from the phone's end.) First, with nothing to see yet: both
            // edges count as whole, and withdrawn.
            top = 1
            bottom = 1
            broken = withdrawn
            DispatchQueue.main.async {
                guard broken > 1 else { return }
                withAnimation(Motion.draw(0.35)) { set(target) }
                withAnimation(Motion.swap.delay(0.3)) { dots = phase }
            }
        case .pairing where broken > 0.5:
            // The other way round: the half that held withdraws into the computer's station.
            withAnimation(Motion.draw(0.35)) {
                var drawing = target
                drawing.top = 1
                drawing.bottom = 1
                drawing.broken = withdrawn
                set(drawing)
            }
            // Then, with nothing to see: the edges count as dots again.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
                guard abs(broken - withdrawn) < 0.001 else { return }
                set(target)
            }
        case .closed:
            // The way back draws from the phone to the computer, then the check springs
            // in where the loop started.
            let wait = LoopTrack.closing
            withAnimation(Motion.draw(wait)) {
                top = 1
                bottom = 1
                broken = 0
            }
            withAnimation(Motion.swap) {
                halo = 0
                pill = 0
                topDots = 0
                rightAmber = 0
                rightDashed = 0
            }
            withAnimation(Motion.light.delay(wait)) { check = 1 }
            withAnimation(Motion.swap.delay(wait)) {
                leftRing = 0
                lit = 0
                rightInk = 1
                bottomDots = 0
            }
        case .returning:
            withAnimation(Motion.swap) {
                top = 1
                topDots = 0
                bottomDots = 1
                broken = 0
                leftRing = 1
                rightInk = 0
                rightAmber = 0
                rightDashed = 0
                lit = 1
                halo = 0
                check = 0
                pill = 0
            }
            // Nobody knows how long the computer takes: the line sets out fast and slows.
            // This is the one line that may take longer than the tokens say.
            withAnimation(.timingCurve(0.1, 0.7, 0.2, 1, duration: 6)) { bottom = 0.9 }
        case .idle where top < 0.5:
            // Joined: the loop closes for the first time, out and back.
            let out = LoopTrack.joining
            withAnimation(Motion.draw(out)) {
                top = 1
                broken = 0
                leftRing = 1
                check = 0
                halo = 0
                pill = 0
            }
            withAnimation(Motion.swap.delay(out - 0.05)) {
                topDots = 0
                rightInk = 0
                rightAmber = 0
                rightDashed = 0
            }
            withAnimation(Motion.light.delay(out)) { lit = 1 }
            withAnimation(Motion.draw(out).delay(out - 0.05)) { bottom = 1 }
            withAnimation(Motion.swap.delay(2 * out - 0.05)) { bottomDots = 0 }
        default:
            // Any other change: the line and the dots settle into the new state. A point
            // that was dark lights the way it always does, once the line is whole.
            let lights = target.lit > 0.5 && lit < 0.5
            withAnimation(Motion.draw(0.35)) { set(target, lit: !lights) }
            if lights { withAnimation(Motion.light.delay(0.2)) { lit = 1 } }
        }
    }

    private func set(_ drawing: Drawing, lit lights: Bool = true) {
        top = drawing.top
        topDots = drawing.topDots
        bottom = drawing.bottom
        bottomDots = drawing.bottomDots
        broken = drawing.broken
        leftRing = drawing.leftRing
        rightInk = drawing.rightInk
        rightAmber = drawing.rightAmber
        rightDashed = drawing.rightDashed
        if lights { lit = drawing.lit }
        halo = drawing.halo
        check = drawing.check
        pill = drawing.pill
    }
}
