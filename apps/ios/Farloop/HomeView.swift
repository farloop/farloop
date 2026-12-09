import SwiftUI

/// The home screen: what Farloop is and how to pair when nothing is paired, then whether
/// anything needs the person, the paired computers and the last sign-ins.
///
/// The pairing screens and a sign-in request are shown over it. A request comes up over
/// whatever is on screen, the pairing screens included.
struct HomeView: View {
    @ObservedObject var model: AppModel
    @State private var path: [String] = []
    /// The saved pairings could not be read a moment ago. Only then is the home screen
    /// something that arrives while it is watched: every other time it changes under a
    /// screen that covers it, and is simply there when that screen goes.
    @State private var hadProblem = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let arrives = hadProblem ? Motion.stage(still: reduceMotion) : AnyTransition.identity
        NavigationStack(path: $path) {
            ZStack {
                Backdrop()
                if let problem = model.storageProblem {
                    StorageProblem(problem: problem, retry: model.load)
                        .transition(.asymmetric(insertion: .identity, removal: .opacity.animation(Motion.leave)))
                        .zIndex(1)
                } else if model.computers.isEmpty {
                    EmptyHome(model: model)
                        .transition(arrives)
                        .zIndex(1)
                } else {
                    PairedHome(model: model)
                        .transition(arrives)
                        .zIndex(1)
                }
            }
            .moves(on: model.storageProblem != nil)
            .onChange(of: model.storageProblem != nil, initial: true) { _, problem in hadProblem = problem }
            .toolbar(.hidden, for: .navigationBar)
            .navigationDestination(for: String.self) { id in
                ComputerView(model: model, id: id)
            }
        }
        .tint(Theme.ink)
        .onChange(of: model.computers.map(\.id)) { _, ids in
            // A computer that was forgotten has no detail screen to stay on.
            path.removeAll { !ids.contains($0) }
        }
        .signInRequests(model, active: !model.pairingShown)
        .fullScreenCover(isPresented: Binding(get: { model.pairingShown }, set: { if !$0 { model.closePairing() } })) {
            PairView(model: model)
                .tint(Theme.ink)
                .signInRequests(model, active: true)
        }
    }
}

extension View {
    /// Shows a sign-in request over this view as soon as one arrives, and in the same
    /// way the question about a machine a computer wants added. Only the topmost screen
    /// may be `active`: iOS presents from the top.
    func signInRequests(_ model: AppModel, active: Bool) -> some View {
        fullScreenCover(item: Binding(get: { active ? model.prompt : nil }, set: { _ in })) { prompt in
            PromptView(model: model, prompt: prompt)
                .tint(Theme.ink)
        }
    }
}

// MARK: Nothing paired yet

private struct EmptyHome: View {
    @ObservedObject var model: AppModel

    var body: some View {
        Page {
            VStack(alignment: .leading, spacing: 0) {
                Brand()
                // The hyphen in "sign‑ins" does not break.
                DisplayText("Finish CLI sign\u{2011}ins from your phone.", size: 38, width: 112)
                    .padding(.top, 38)
                Text("When a command-line tool on your computer needs a browser sign-in, Farloop brings it here. You sign in with this phone's browser and passkeys, and the tool carries on.")
                    .type(.bodyLarge)
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 14)
                LoopTrack(
                    phase: .pairing,
                    left: .init(name: "Your computer"),
                    right: .init(name: "This phone"),
                    spoken: "No computer is paired with this phone yet."
                )
                .padding(.top, 30)
                VStack(alignment: .leading, spacing: 0) {
                    Step(number: 1, parts: [.plain("Install Farloop on your computer.")])
                    Step(number: 2, parts: [.plain("Run "), .chip("farloop pair"), .plain(" there, or choose Pair a phone from its menu bar icon.")])
                    Step(number: 3, parts: [.plain("Scan the code it shows.")])
                }
                .padding(.top, -6)
            }
        } buttons: {
            Button("Scan pairing code") { model.openPairing() }
                .buttonStyle(.primary)
            Button("Paste a code instead") { model.openPairing(paste: true) }
                .buttonStyle(.quiet)
        }
    }
}

private struct Step: View {
    let number: Int
    let parts: [Sentence.Part]
    @Environment(\.dynamicTypeSize) private var dynamic

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text("\(number)")
                .font(Font(Display.font(13 * TypeScale.text(dynamic), width: 125, weight: 700)))
                .foregroundStyle(Theme.ink2)
                .frame(minWidth: 18, alignment: .leading)
                .accessibilityHidden(true)
            Sentence(parts, style: .step, chipSize: 14)
        }
        .padding(.vertical, 9)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Step \(number). " + parts.map(\.text).joined())
    }
}

extension Sentence.Part {
    var text: String {
        switch self {
        case .plain(let text), .strong(let text), .chip(let text): text
        }
    }
}

// MARK: With computers

private struct PairedHome: View {
    @ObservedObject var model: AppModel
    /// How much the page held before its last change: when it holds less now, what is
    /// under a block that left waits for it to fade before sliding up.
    @State private var weight = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let status = self.status
        // What the places of things on this page depend on, while it is watched.
        let lost = model.computers.filter { model.reach(of: $0).isLasting }.map(\.id)
        let layout = Layout(statement: status.statement, lost: lost, recent: model.recent.isEmpty)
        Page {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 12) {
                    Brand()
                    Spacer(minLength: 0)
                    RoundButton(symbol: "plus", label: "Pair a computer") { model.openPairing() }
                }
                .frame(minHeight: 44)

                VStack(alignment: .leading, spacing: 0) {
                    if status.oneLine {
                        DisplayLine(status.statement, size: 44)
                    } else {
                        DisplayText(status.statement, size: 44)
                    }
                    Text(status.line)
                        .type(.ledeSmall)
                        .foregroundStyle(Theme.ink2)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.top, 10)
                }
                .padding(.top, 36)
                // `swap`: one statement fades out, then the next fades in.
                .swaps(on: status.statement + status.line)

                SectionHead(title: "Computers") {}
                VStack(spacing: 0) {
                    ForEach(model.computers, id: \.id) { computer in
                        if computer.id != model.computers.first?.id { Hairline() }
                        ComputerRow(model: model, computer: computer)
                    }
                }
                .card()

                SectionHead(title: "Recent") {
                    if !model.recent.isEmpty {
                        // 44 high to the finger.
                        Button("Clear", action: model.clearRecent)
                            .buttonStyle(ClearButtonStyle())
                            .accessibilityLabel("Clear recent sign-ins")
                            .transition(.opacity.animation(Motion.leave))
                    }
                }
                RecentCard(recent: Array(model.recent.prefix(History.shown)))

                Text("Farloop carries the sign-in page here and the result back. It never sees your password or the tokens the tool receives.")
                    .type(.footer)
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 4)
                    .padding(.top, 20)
            }
            // `reveal`: when a statement takes another line, a warning comes or goes, or
            // the list is cleared, what is under it slides to its new place.
            .animation(Motion.room(opening: layout.weight >= weight, still: reduceMotion), value: layout)
            .onChange(of: layout, initial: true) { _, layout in weight = layout.weight }
        }
    }

    private struct Layout: Equatable {
        var statement: String
        /// The computers that show a warning.
        var lost: [String]
        /// The Recent list is empty.
        var recent: Bool

        /// More when the page holds more.
        var weight: Int { 2 * lost.count + (recent ? 0 : 1) }
    }

    /// The one statement at the top: whether anything needs the person.
    ///
    /// Every start goes from "Reaching out…" to "All quiet." within a moment. Both are
    /// kept to one line (the longer one gets a little smaller on a narrow phone), so that
    /// the lists under them do not jump each time the app is opened.
    private var status: (statement: String, line: String, oneLine: Bool) {
        let lost = model.computers.filter { model.reach(of: $0).isLasting }
        if lost.count == 1 { return ("One loop is open.", "\(lost[0].name) cannot be reached.", false) }
        if lost.count > 1 { return ("\(lost.count) loops are open.", "\(lost.count) computers cannot be reached.", false) }
        if model.computers.contains(where: { model.reach(of: $0) != .connected }) {
            return ("Reaching out…", "Connecting to your computers.", true)
        }
        return ("All quiet.", "Nothing needs you right now.", true)
    }
}

private struct SectionHead<Trailing: View>: View {
    let title: String
    @ViewBuilder var trailing: Trailing

    var body: some View {
        Text(title)
            .type(.section)
            .foregroundStyle(Theme.ink2)
            .accessibilityAddTraits(.isHeader)
            .frame(maxWidth: .infinity, alignment: .leading)
            // Beside the title, and no part of its height.
            .overlay(alignment: .trailing) { trailing }
            .padding(.horizontal, 4)
            .padding(.top, 26)
            .padding(.bottom, 10)
    }
}

private struct ClearButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .type(.section)
            .foregroundStyle(Theme.ink)
            .frame(minWidth: 44, minHeight: 44, alignment: .trailing)
            .press(configuration.isPressed, dim: 0.5)
            .contentShape(Rectangle())
    }
}

/// A whole row that leads somewhere: it dims under the finger like any other control.
private struct RowButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .press(configuration.isPressed, dim: 0.5)
    }
}

/// One computer in the list: the small track, its name, whether it is in reach and how,
/// and what to do when it has been out of reach for a while.
private struct ComputerRow: View {
    @ObservedObject var model: AppModel
    let computer: Computer
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let reach = model.reach(of: computer)
        VStack(alignment: .leading, spacing: 14) {
            NavigationLink(value: computer.id) {
                HStack(alignment: .center, spacing: 14) {
                    // The row says it in words: the drawing is not read out twice.
                    LoopTrack(phase: reach.phase, small: true, spoken: "")
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(computer.name)
                            .type(.rowTitle)
                            .foregroundStyle(Theme.ink)
                        // "Connecting…" becomes "In reach": swapped, not cut.
                        Text("\(reach.words) · \(computer.route)")
                            .type(.rowDetail)
                            .foregroundStyle(reach.isLasting ? Theme.amber : Theme.ink2)
                            .swaps(on: "\(reach.words) · \(computer.route)")
                        // A machine that showed no code of its own: the computer that
                        // asked for it.
                        if let addedBy = computer.addedBy {
                            Text("Added by \(addedBy)")
                                .type(.rowDetail)
                                .foregroundStyle(Theme.ink2)
                        }
                    }
                    .multilineTextAlignment(.leading)
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(Theme.ink3)
                        .accessibilityHidden(true)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(RowButtonStyle())
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(computer.name). \(reach.words), \(computer.route)." + (computer.addedBy.map { " Added by \($0)." } ?? ""))
            .accessibilityAddTraits(.isButton)
            .accessibilityHint("Shows this computer")

            if reach.isLasting {
                // The warning fades in once the card has made room for it (see `PairedHome`).
                Group {
                    if computer.hosted {
                        WarningBox {
                            Sentence(
                                [.plain("Its tunnel's address may have changed. On the computer, run "), .chip("farloop pair"), .plain(" and scan the new code.")],
                                style: .note,
                                chipSize: 13.5,
                                chipFill: Theme.tonalOnAmber
                            )
                            Button("Scan new code") { model.openPairing() }
                                .buttonStyle(.smallPrimary)
                        }
                        .padding(.bottom, 6)
                    } else {
                        WarningBox(verbatim: "The relay isn't answering. Farloop keeps trying.")
                            .padding(.bottom, 6)
                    }
                }
                .transition(Motion.block(still: reduceMotion))
            }
        }
        .padding(.vertical, 15)
    }
}

extension Computer {
    /// The relay's host name, without the scheme, port and path.
    var relayHost: String {
        URLComponents(string: relay)?.host ?? relay
    }

    /// How this phone reaches it, in a few words.
    var route: String {
        hosted ? "through its tunnel" : relayHost
    }
}

extension Reach {
    /// What the loop looks like for a computer in this state. A link that has only just
    /// dropped is still being tried: it counts as connecting until that has lasted.
    var phase: LoopTrack.Phase {
        switch self {
        case .connected: .idle
        case .unreachable(lasting: true): .broken
        case .connecting, .unreachable: .pairing
        }
    }

    /// For a row in a list.
    var words: String {
        switch self {
        case .connected: "In reach"
        case .unreachable(lasting: true): "Out of reach"
        case .connecting, .unreachable: "Connecting…"
        }
    }
}

// MARK: Recent

private struct RecentCard: View {
    let recent: [PastSignIn]

    var body: some View {
        // One card for both, so that it gets smaller when the list is cleared instead of
        // being replaced: the rows fade out, then the line that stands for none comes in.
        VStack(spacing: 0) {
            if recent.isEmpty {
                Text("Sign-ins you finish here are listed here.")
                    .type(.body)
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 12)
                    .transition(Motion.words)
            } else {
                // The times are relative, so they are read again every half minute.
                TimelineView(.periodic(from: .now, by: 30)) { context in
                    VStack(spacing: 0) {
                        ForEach(recent) { item in
                            if item.id != recent.first?.id { Hairline() }
                            // The tick only says "look again": a schedule that was not on
                            // screen for a while hands out an old date.
                            RecentRow(item: item, now: max(context.date, Date()))
                        }
                    }
                }
                .transition(Motion.words)
            }
        }
        .card()
    }
}

private struct RecentRow: View {
    let item: PastSignIn
    let now: Date

    var body: some View {
        HStack(alignment: .center, spacing: 14) {
            mark
                .frame(width: 30, height: 30)
                .accessibilityLabel(outcome)
            VStack(alignment: .leading, spacing: 2) {
                Text(item.host)
                    .type(.rowTitle)
                    .foregroundStyle(Theme.ink)
                    .lineLimit(2)
                    .truncationMode(.middle)
                // "just now" becomes "1 min ago": `swap`, a cross-fade in place.
                (Text(item.command).monospaced() + Text(" on \(item.computer) · \(when)"))
                    .type(.rowDetail)
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .contentTransition(.opacity)
                    .animation(Motion.swap, value: when)
            }
            .multilineTextAlignment(.leading)
            Spacer(minLength: 0)
        }
        .padding(.vertical, 15)
        .accessibilityElement(children: .combine)
    }

    /// A 30 circle: a green check for signed in, a red cross for failed, a grey dash for
    /// what was denied, ran out or was no longer wanted.
    @ViewBuilder private var mark: some View {
        switch item.result {
        case .signedIn:
            Glyph(kind: .check).drawn(Theme.go, size: 16)
                .frame(width: 30, height: 30)
                .background(Theme.goSoft, in: Circle())
        case .failed, .rejected:
            Glyph(kind: .cross).drawn(Theme.red, size: 16)
                .frame(width: 30, height: 30)
                .background(Theme.redSoft, in: Circle())
        case .denied, .expired, .stopped:
            Glyph(kind: .dash).drawn(Theme.ink2, size: 16)
                .frame(width: 30, height: 30)
                .background(Theme.tonal, in: Circle())
        }
    }

    private var outcome: String {
        switch item.result {
        case .signedIn: "Signed in"
        case .failed, .rejected, .stopped: "Not signed in"
        case .denied: "Denied"
        case .expired: "Expired"
        }
    }

    /// A short relative time: "just now", "2 min ago", "3 hr ago", "yesterday".
    private var when: String {
        let seconds = now.timeIntervalSince(item.time)
        if seconds < 60 { return "just now" }
        if seconds < 3600 { return "\(Int(seconds / 60)) min ago" }
        if seconds < 86400 { return "\(Int(seconds / 3600)) hr ago" }
        let calendar = Calendar.current
        let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: item.time), to: calendar.startOfDay(for: now)).day ?? 0
        if days <= 1 { return "yesterday" }
        if days < 7 { return "\(days) days ago" }
        return item.time.formatted(.dateTime.day().month(.abbreviated))
    }
}

// MARK: The saved pairings could not be read

private struct StorageProblem: View {
    let problem: String
    let retry: () -> Void

    var body: some View {
        Page(top: 170) {
            VStack(alignment: .leading, spacing: 0) {
                LoopTrack(phase: .broken, spoken: "Farloop cannot read its saved pairings.")
                DisplayText("Pairings not readable.", size: 34, width: 112)
                    .padding(.top, 26)
                Text(verbatim: problem)
                    .type(.body)
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 14)
            }
        } buttons: {
            Button("Try again", action: retry)
                .buttonStyle(.primary)
        }
    }
}
