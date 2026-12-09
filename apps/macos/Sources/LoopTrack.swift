import SwiftUI

/// The loop between two stations: this Mac on the left, the phone on the right. The upper
/// edge is the way out, the lower edge is the way back, and the drawing says where a
/// sign-in is. It is the one picture every Farloop screen shares, and the one thing that
/// has motion of its own: each edge is a path that can be drawn by itself, and the dots
/// are set one by one. The phone apps draw and move it the same way.
struct LoopTrack: View {
    enum Stage: Hashable {
        /// In reach, nothing under way.
        case idle
        /// A sign-in is with the phone.
        case out
        /// The loop was closed: signed in.
        case closed
        /// It went out and did not come back.
        case ended
        /// The far end cannot be reached.
        case broken
        /// Not joined yet.
        case pairing
    }

    var stage: Stage
    /// What it shows first when it appears, before it moves on to `stage`: a screen that
    /// says how something ended opens on the loop as it was a moment before.
    var from: Stage?
    /// The loop's height. The stations and the line follow from it.
    var height: CGFloat = 40
    /// With `out`: when the sign-in stops waiting. The time left sits on the way back.
    var expires: Date?
    /// Waiting for the other side to answer: the dots travel round the loop.
    var searching = false
    var left: (name: String, note: String) = ("", "")
    var right: (name: String, note: String) = ("", "")
    /// The colour of the right-hand note, when it is not the usual one.
    var rightTint: Color?

    @Environment(\.reducesMotion) private var reduceMotion

    var body: some View {
        let metrics = Metrics(height: height)
        VStack(spacing: 8) {
            GeometryReader { geometry in
                if reduceMotion {
                    // No drawing, no springs: one state fades into the next.
                    TrackDrawing(metrics: metrics, width: geometry.size.width, stage: stage, from: nil, searching: false, still: true, expires: expires)
                        .id(stage)
                        .transition(.opacity)
                } else {
                    TrackDrawing(metrics: metrics, width: geometry.size.width, stage: stage, from: from, searching: searching, still: false, expires: expires)
                }
            }
            .frame(height: metrics.frame)
            // Otherwise the drawing animates itself, and this must not get in its way.
            .animation(Motion.swap, value: reduceMotion ? stage : nil)
            if !left.name.isEmpty || !right.name.isEmpty {
                HStack(alignment: .top) {
                    label(left, .leading, nil)
                    Spacer(minLength: 8)
                    label(right, .trailing, rightTint)
                }
                .animation(reduceMotion ? nil : Motion.swap, value: [left.name, left.note, right.name, right.note])
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(spoken)
    }

    private func label(_ text: (name: String, note: String), _ side: HorizontalAlignment, _ tint: Color?) -> some View {
        VStack(alignment: side, spacing: 1) {
            Text(text.name).font(.system(size: 12.5, weight: .semibold)).foregroundStyle(Theme.ink).lineLimit(1).swaps(on: text.name)
            if !text.note.isEmpty {
                Text(text.note).font(.system(size: 11.5)).foregroundStyle(tint ?? Theme.ink2).lineLimit(1).truncationMode(.middle).swaps(on: text.note)
            }
        }
    }

    private var spoken: String {
        let far = right.name.isEmpty ? "the phone" : right.name
        switch stage {
        case .idle: return "\(far) is in reach."
        case .out: return "A sign-in is with \(far)." + (expires.map { " \(Self.spoken(max(0, $0.timeIntervalSinceNow)))." } ?? "")
        case .closed: return "The loop is closed. Signed in."
        case .ended: return "The sign-in did not come back."
        case .broken: return "\(far) is out of reach."
        case .pairing: return "Not joined with a phone yet."
        }
    }

    /// The time left in words: whole minutes, so that it does not change every second.
    private static func spoken(_ left: TimeInterval) -> String {
        let minutes = Int(left) / 60
        return minutes >= 2 ? "\(minutes) minutes left" : minutes == 1 ? "1 minute left" : "Less than a minute left"
    }

    /// A stadium whose ends are half circles, with a station on the line at each end.
    struct Metrics {
        /// The stadium's height.
        let height: CGFloat

        var radius: CGFloat { height / 2 }
        var line: CGFloat { max(2, height * 0.065) }
        /// The radius of a station's ring.
        var station: CGFloat { height * 0.175 }
        /// From the side of the drawing to the middle of a station: room for the halo and the check.
        var inset: CGFloat { station * 1.9 + 1 }
        /// The height of the whole drawing.
        var frame: CGFloat { height + 2 * line + 4 }
        /// The width kept free on the way back for the time left.
        var pill: CGFloat { height * 1.9 }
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
        let middle = rect.midY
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
    /// How far from the middle of each station the dots stay away.
    let clearLeft: CGFloat
    let clearRight: CGFloat
    /// Only past the place where a broken loop gives way to dots.
    let broken: Bool
    /// The width left free in the middle of the edge, for the time left.
    let gap: CGFloat
    /// The dots travel along the edge: this is how far, as a share of one step.
    let travel: CGFloat
    let travelling: Bool

    func path(in rect: CGRect) -> Path {
        let radius = metrics.radius
        let left = rect.minX + metrics.inset
        let right = rect.maxX - metrics.inset
        let middle = rect.midY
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

/// The check on a closed loop, on a grid of 24 around its middle.
private struct Check: Shape {
    func path(in rect: CGRect) -> Path {
        let unit = rect.width / 24
        var path = Path()
        path.move(to: CGPoint(x: rect.midX - 5 * unit, y: rect.midY + 0.5 * unit))
        path.addLine(to: CGPoint(x: rect.midX - 1.5 * unit, y: rect.midY + 4 * unit))
        path.addLine(to: CGPoint(x: rect.midX + 5.5 * unit, y: rect.midY - 4 * unit))
        return path
    }
}

/// What is drawn in one state, as numbers that can each be animated.
private struct Drawing {
    /// How much of the upper edge is a solid line, from the left.
    var top: CGFloat = 1
    var topDots: CGFloat = 0
    /// How much of the lower edge is a solid line, from the right.
    var bottom: CGFloat = 1
    var bottomDots: CGFloat = 0
    /// 1 when the line gives way to dots past the middle.
    var broken: CGFloat = 0
    var leftRing: CGFloat = 1
    /// The far station as a ring: in ink, in amber, or dashed in the faint ink.
    var rightInk: CGFloat = 0
    var rightAmber: CGFloat = 0
    var rightDashed: CGFloat = 0
    /// The lit point at the far end, and its halo.
    var lit: CGFloat = 0
    var halo: CGFloat = 0
    /// The check disc where the loop started.
    var check: CGFloat = 0
    /// The time left, on the way back.
    var pill: CGFloat = 0

    init(_ stage: LoopTrack.Stage) {
        switch stage {
        case .idle:
            lit = 1
        case .out:
            bottom = 0
            bottomDots = 1
            lit = 1
            halo = 1
            pill = 1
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
    let stage: LoopTrack.Stage
    let from: LoopTrack.Stage?
    let searching: Bool
    /// Reduce Motion is on: nothing draws itself, nothing breathes.
    let still: Bool
    let expires: Date?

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
    /// The state the dots are laid out for: what they keep clear of differs.
    @State private var dots: LoopTrack.Stage

    init(metrics: LoopTrack.Metrics, width: CGFloat, stage: LoopTrack.Stage, from: LoopTrack.Stage?, searching: Bool, still: Bool, expires: Date?) {
        self.metrics = metrics
        self.width = width
        self.stage = stage
        self.from = from
        self.searching = searching
        self.still = still
        self.expires = expires
        var first = Drawing(from ?? stage)
        if from != nil { first.pill = 0 }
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
        _dots = State(initialValue: from ?? stage)
    }

    var body: some View {
        let radius = metrics.radius
        let station = metrics.station
        let left = metrics.inset
        let right = width - metrics.inset
        let middle = metrics.frame / 2
        // Along an edge, as a share of its length: where the line gives way to dots when
        // the loop is broken (55 % of the way across).
        let span = max(right - left, 2 * radius)
        let length = .pi * radius + span - 2 * radius
        let cut = self.cut
        let solid = StrokeStyle(lineWidth: metrics.line, lineCap: .round)
        // The dots keep clear of a ring.
        let ringClear = station + metrics.line / 2
        // An edge leaves its station along a curve: this far along it, as a share of the
        // edge, it crosses the station's ring.
        let reach = 2 * radius * asin(min(1, station / (2 * radius))) / length

        ZStack {
            // The dots travel only while one side waits for the other.
            TimelineView(.animation(minimumInterval: 1.0 / 30, paused: !searching || still)) { moment in
                let travel = searching && !still ? CGFloat(moment.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 0.9) / 0.9) : 0
                ZStack {
                    ZStack {
                        dotted(upper: true, ringClear: ringClear, travel: travel).opacity(topDots)
                        dotted(upper: false, ringClear: ringClear, travel: travel).opacity(bottomDots)
                    }
                    // A new layout of the dots fades in over the old one.
                    .id(dots)
                    .transition(.opacity)
                }
            }
            // The line. Where a station is a ring, the line stops at the ring and does not
            // show through it: `reach` is how far along an edge the ring's own line is.
            let nearRing = reach * leftRing
            let farRing = reach * max(rightInk, rightAmber, rightDashed)
            let lowerStart = max(broken * (1 - cut), farRing)
            LoopEdge(upper: true, metrics: metrics)
                .trim(from: nearRing, to: max(nearRing, min(top * (1 - broken * (1 - cut)), 1 - farRing)))
                .stroke(Theme.ink, style: solid)
            LoopEdge(upper: false, metrics: metrics)
                .trim(from: lowerStart, to: max(lowerStart, min(max(bottom, broken * (1 - cut)), 1 - nearRing)))
                .stroke(Theme.ink, style: solid)

            ring(Theme.ink).position(x: left, y: middle).opacity(leftRing)
            ring(Theme.ink).position(x: right, y: middle).opacity(rightInk)
            ring(Theme.amber).position(x: right, y: middle).opacity(rightAmber)
            ring(Theme.ink3, dashed: true).position(x: right, y: middle).opacity(rightDashed)

            // The lit point: the one thing in colour, and only while something is live.
            // While a sign-in is with the phone its halo breathes slowly.
            TimelineView(.animation(minimumInterval: 1.0 / 30, paused: stage != .out || still)) { moment in
                let breath = stage == .out && !still ? (1 - cos(moment.date.timeIntervalSinceReferenceDate * 2 * .pi / Motion.breath)) / 2 : 0.5
                Circle()
                    .fill(Theme.goSoft)
                    .frame(width: 2 * station * (1.6 + 0.4 * breath), height: 2 * station * (1.6 + 0.4 * breath))
                    .opacity(1 - 0.35 * breath)
            }
            .frame(width: 4 * station, height: 4 * station)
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
                Check().stroke(.white, style: StrokeStyle(lineWidth: 2.4 * station * 1.9 / 12, lineCap: .round, lineJoin: .round))
            }
            .frame(width: 3.8 * station, height: 3.8 * station)
            .scaleEffect(max(check, 0.01))
            .opacity(min(1, check * 4))
            .position(x: left, y: middle)

            if let expires {
                timeLeft(until: expires)
                    .position(x: width / 2, y: middle + radius)
                    .opacity(pill)
            }
        }
        .frame(width: width, height: metrics.frame)
        .onAppear(perform: begin)
        .onChange(of: stage) { move(to: $0) }
    }

    private func dotted(upper: Bool, ringClear: CGFloat, travel: CGFloat) -> some View {
        // The lit point hides the dots out to where its halo ends.
        let rightClear = dots == .out ? 2 * metrics.station : ringClear
        let gap = !upper && dots == .out && expires != nil ? metrics.pill : 0
        return LoopDots(upper: upper, metrics: metrics, clearLeft: ringClear, clearRight: rightClear, broken: dots == .broken, gap: gap, travel: travel, travelling: searching && !still)
            .fill(Theme.ink3)
    }

    private func ring(_ color: Color, dashed: Bool = false) -> some View {
        Circle()
            .stroke(color, style: StrokeStyle(lineWidth: metrics.line, lineCap: .round, dash: dashed ? [2.5, 4] : []))
            .frame(width: 2 * metrics.station, height: 2 * metrics.station)
    }

    /// "9:12 left", counted here second by second. Its digits roll in figures of one
    /// width, so the words beside them do not shift.
    private func timeLeft(until expires: Date) -> some View {
        TimelineView(.periodic(from: expires.addingTimeInterval(-3600), by: 1)) { moment in
            let seconds = max(0, Int(expires.timeIntervalSince(moment.date).rounded()))
            Text("\(seconds / 60):\(String(format: "%02d", seconds % 60)) left")
                .font(.system(size: max(10.5, metrics.height * 0.29), weight: .semibold).monospacedDigit())
                .foregroundStyle(seconds < 60 ? Theme.amber : Theme.ink)
                .lineLimit(1)
                .fixedSize()
                .contentTransition(still ? .identity : .numericText(countsDown: true))
                .animation(still ? nil : Motion.swap, value: seconds)
        }
    }

    // MARK: Motion

    private func begin() {
        guard !still, from != nil else { return }
        // The stage this track is on is still fading in: wait for it, then move.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { move(to: stage) }
    }

    /// Along an edge, as a share of its length: where the line gives way to dots when the
    /// loop is broken (55 % of the way across).
    private var cut: CGFloat {
        let span = max(width - 2 * metrics.inset, 2 * metrics.radius)
        let length = .pi * metrics.radius + span - 2 * metrics.radius
        return (.pi * metrics.radius / 2 + 0.55 * span - metrics.radius) / length
    }

    private func move(to stage: LoopTrack.Stage) {
        let target = Drawing(stage)
        // A loop that was all dots and is now broken: the half that holds is about to
        // grow over its dots, so they keep their places until it has.
        let grows = stage == .broken && top < 0.5 && bottom < 0.5 && !still
        // Where no dots are left at the end, those on their way out stay where they are.
        if stage != .idle, stage != .closed, !grows {
            if still { dots = stage } else { withAnimation(Motion.swap) { dots = stage } }
        }
        guard !still else { return set(target) }
        // `broken` also says how far the line that holds reaches from this Mac's
        // station: at 1 to the place where it gives way, at this value not at all.
        let withdrawn = 1 / (1 - cut)
        switch stage {
        case .broken where grows:
            // The half that holds grows out of this Mac's station, on both edges at once.
            // First, with nothing to see yet: both edges count as whole, and withdrawn.
            top = 1
            bottom = 1
            broken = withdrawn
            DispatchQueue.main.async {
                guard broken > 1 else { return }
                withAnimation(Motion.draw(0.35)) { set(target) }
                withAnimation(Motion.swap.delay(0.3)) { dots = stage }
            }
        case .pairing where broken > 0.5:
            // The other way round: the half that held withdraws into this Mac's station.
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
            // The way back draws from the phone to this Mac, then the check springs in
            // where the loop started.
            let wait = Motion.closing
            withAnimation(Motion.draw(wait)) {
                top = 1
                bottom = 1
                broken = 0
            }
            withAnimation(.easeOut(duration: 0.25)) {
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
        case .out:
            // A sign-in has set out: the way back draws in to the phone, where the
            // answer will come from, and the point there starts to breathe.
            withAnimation(Motion.draw(0.45)) {
                top = 1
                bottom = 0
                broken = 0
            }
            withAnimation(Motion.swap) {
                topDots = 0
                bottomDots = 1
                leftRing = 1
                rightInk = 0
                rightAmber = 0
                rightDashed = 0
                check = 0
            }
            withAnimation(lit < 0.5 ? Motion.light : Motion.swap) { lit = 1 }
            withAnimation(.easeOut(duration: 0.4).delay(0.25)) {
                halo = 1
                pill = 1
            }
        case .idle where top < 0.5:
            // Joined: the loop closes for the first time, out and back.
            withAnimation(Motion.draw()) {
                top = 1
                broken = 0
                leftRing = 1
                check = 0
                halo = 0
                pill = 0
            }
            withAnimation(Motion.swap.delay(0.45)) {
                topDots = 0
                rightInk = 0
                rightAmber = 0
                rightDashed = 0
            }
            withAnimation(Motion.light.delay(0.5)) { lit = 1 }
            withAnimation(Motion.draw().delay(0.45)) { bottom = 1 }
            withAnimation(Motion.swap.delay(0.95)) { bottomDots = 0 }
        case .idle:
            // In reach again, or back to rest after a sign-in: the line is made whole,
            // then the point lights.
            let dark = lit < 0.5
            // The point waits for the line, when there is line to draw.
            let wait = top < 0.99 || bottom < 0.99 || broken > 0.01 ? 0.35 : 0.08
            withAnimation(Motion.draw()) {
                top = 1
                bottom = 1
                broken = 0
            }
            withAnimation(Motion.swap) {
                halo = 0
                pill = 0
                leftRing = 1
                check = 0
            }
            // The dots go once the line has covered them.
            withAnimation(Motion.swap.delay(0.3)) {
                topDots = 0
                bottomDots = 0
            }
            withAnimation(Motion.swap.delay(dark ? wait : 0)) {
                rightInk = 0
                rightAmber = 0
                rightDashed = 0
            }
            withAnimation(dark ? Motion.light.delay(wait + 0.05) : Motion.swap) { lit = 1 }
        default:
            withAnimation(.easeInOut(duration: 0.35)) { set(target) }
        }
    }

    private func set(_ drawing: Drawing) {
        top = drawing.top
        topDots = drawing.topDots
        bottom = drawing.bottom
        bottomDots = drawing.bottomDots
        broken = drawing.broken
        leftRing = drawing.leftRing
        rightInk = drawing.rightInk
        rightAmber = drawing.rightAmber
        rightDashed = drawing.rightDashed
        lit = drawing.lit
        halo = drawing.halo
        check = drawing.check
        pill = drawing.pill
    }
}
