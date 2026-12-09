import AppKit
import SwiftUI

/// What the daemon says about itself, read from its `status` answer.
struct DaemonStatus {
    struct Tunnel: Equatable {
        var state: String
        var address: String?
        var detail: String?
    }

    /// A row keeps its `id` from one answer to the next, so that the panel can tell a
    /// row that is new from one that was there already.
    struct Waiting: Identifiable, Equatable {
        var id: String
        var host: String
        var cli: String
        /// When it stops waiting for the phone.
        var expires: Date
    }

    struct Recent: Identifiable, Equatable {
        var id: String
        var at: Date?
        var host: String
        var cli: String
        var result: String
    }

    /// A server or cloud machine that sends its sign-ins to the same phone.
    struct Remote: Identifiable, Equatable {
        var id: String
        var name: String
        var added: Date?
    }

    /// How long a sign-in waits for the phone, in seconds.
    static let patience = 600

    var version: String
    var policy: String
    var relay: String?
    /// That relay is Farloop's own, the one used when nothing else was chosen.
    var relayIsDefault: Bool
    var tunnel: Tunnel?
    var phone: String?
    var phoneProblem: String?
    var waiting: [Waiting]
    var recent: [Recent]
    var remotes: [Remote]

    init?(_ json: [String: Any]?) {
        guard let json, json["event"] as? String == "status" else { return nil }
        version = json["version"] as? String ?? ""
        policy = json["policy"] as? String ?? "auto"
        relay = json["relay"] as? String
        relayIsDefault = json["relay_is_default"] as? Bool ?? false
        if let tunnel = json["tunnel"] as? [String: Any] {
            self.tunnel = Tunnel(state: tunnel["state"] as? String ?? "", address: tunnel["address"] as? String, detail: tunnel["detail"] as? String)
        }
        phone = json["phone"] as? String
        phoneProblem = json["phone_problem"] as? String
        // Two rows that read the same are told apart by a number.
        var seen: [String: Int] = [:]
        func identity(_ parts: String...) -> String {
            let key = parts.joined(separator: " ")
            seen[key, default: 0] += 1
            return seen[key] == 1 ? key : "\(key) #\(seen[key] ?? 0)"
        }
        let now = Date()
        waiting = (json["waiting"] as? [[String: Any]] ?? []).map {
            let (host, cli) = ($0["sign_in_host"] as? String ?? "?", $0["cli"] as? String ?? "?")
            let left = max(0, Self.patience - ($0["seconds"] as? Int ?? 0))
            return Waiting(id: identity("waiting", host, cli), host: host, cli: cli, expires: now.addingTimeInterval(TimeInterval(left)))
        }
        let clock = ISO8601DateFormatter()
        recent = (json["recent"] as? [[String: Any]] ?? []).map {
            let (stamp, host, cli, result) = ($0["at"] as? String ?? "", $0["sign_in_host"] as? String ?? "?", $0["cli"] as? String ?? "?", $0["result"] as? String ?? "")
            return Recent(id: identity(stamp, host, cli, result), at: clock.date(from: stamp), host: host, cli: cli, result: result)
        }
        // A daemon from before remote machines says nothing about them.
        remotes = (json["remotes"] as? [[String: Any]] ?? []).compactMap {
            guard let id = $0["id"] as? String else { return nil }
            return Remote(id: id, name: $0["name"] as? String ?? "?", added: clock.date(from: $0["added"] as? String ?? ""))
        }
    }

    /// What the layout of the panel and of the main window depends on. While this stays
    /// the same from one answer to the next, nothing has to move.
    var shape: [String] {
        [policy, relay ?? "", relayIsDefault ? "default" : "", tunnel?.state ?? "", phone ?? "", phoneProblem ?? ""] + waiting.map(\.id) + ["|"] + recent.prefix(HomeTab.recentShown).map(\.id) + ["|"] + remotes.map(\.id)
    }

    /// How the phone reaches this Mac, in a few words.
    var route: String {
        if let tunnel {
            switch tunnel.state {
            case "up": return "in reach, through a tunnel"
            case "failed": return "tunnel is down"
            default: return "tunnel is starting"
            }
        }
        return relay.map { "in reach, through \(relayIsDefault ? "Farloop's relay" : DaemonStatus.host(of: $0))" } ?? "in reach"
    }

    /// The daemon's reason why the phone is out of reach, as a sentence.
    static func explain(_ problem: String) -> String {
        if problem.contains("new address") {
            return "The tunnel got a new address when this Mac restarted. The phone finds it again once it scans a new code."
        }
        if problem.contains("still starting") { return "The tunnel is starting. The phone can reach this Mac in a few seconds." }
        return problem.prefix(1).uppercased() + problem.dropFirst() + "."
    }

    /// The host a phone connects to, without the rest of the address.
    static func host(of address: String) -> String {
        let rest = address.components(separatedBy: "://").last ?? address
        return rest.components(separatedBy: "/").first ?? rest
    }
}

/// What the status panel shows. Filled in by the app each time the panel opens, and
/// every two seconds while it stays open.
///
/// It also decides what moves. The panel opens on things as they stand; a change that
/// arrives while the panel is being watched is animated, and a sign-in that ends then is
/// shown on the loop for a moment before the loop goes back to rest.
final class StatusModel: ObservableObject {
    @Published private(set) var status: DaemonStatus?
    /// False until the daemon has been asked once, so the panel does not flash "not running".
    @Published private(set) var asked = false
    @Published private(set) var isDefaultBrowser = false
    @Published private(set) var browserName: String?
    /// The sign-in that was out a moment ago, while the loop shows how it ended.
    @Published private(set) var ended: DaemonStatus.Recent?

    /// Whether the change made last was one to animate. The panel's height follows it.
    private(set) var moves = false
    /// When the last answer came. An older one is not something the person was watching.
    private var taken = Date.distantPast
    /// The setting the person has just chosen, until the daemon's answers show it.
    private var chosen: (policy: String, at: Date)?
    private var rest: DispatchWorkItem?
    /// How long the loop shows how a sign-in ended.
    private static let showsTheEnd = 2.2

    private var still: Bool { Motion.reduced }

    /// Takes in the daemon's answer. `watched` is false when nobody can be looking, as
    /// when the panel is about to open.
    func take(_ answer: DaemonStatus?, isDefaultBrowser: Bool, browserName: String?, watched: Bool = true) {
        var new = answer
        let old = status
        let watched = watched && asked && Date().timeIntervalSince(taken) < 5
        taken = Date()

        if let choice = chosen, Date().timeIntervalSince(choice.at) < 1.5 {
            new?.policy = choice.policy
        } else {
            chosen = nil
        }
        // The time left is counted in the panel, second by second, to a moment worked out
        // from the daemon's whole seconds. That moment is kept, or the count would stutter.
        for index in new?.waiting.indices ?? 0..<0 {
            guard let now = new?.waiting[index], let before = old?.waiting.first(where: { $0.id == now.id }) else { continue }
            if abs(before.expires.timeIntervalSince(now.expires)) < 3 { new?.waiting[index].expires = before.expires }
        }
        // A sign-in that was out and is now the latest of the finished ones.
        var outcome: DaemonStatus.Recent?
        if watched, let was = old?.waiting.first, let new, new.waiting.isEmpty, let latest = new.recent.first, latest.id != old?.recent.first?.id, latest.host == was.host {
            outcome = latest
        }

        let changed = old?.shape != new?.shape || self.isDefaultBrowser != isDefaultBrowser || outcome != nil || (old == nil) != (new == nil)
        let apply = {
            self.status = new
            self.asked = true
            self.isDefaultBrowser = isDefaultBrowser
            self.browserName = browserName
            if let outcome {
                self.ended = outcome
            } else if new?.waiting.isEmpty == false || new?.phone == nil {
                // Another sign-in has set out, or there is no loop to show it on.
                self.ended = nil
            }
        }
        moves = watched && changed && !still
        if moves { withAnimation(Motion.reveal, apply) } else { apply() }

        if outcome != nil {
            rest?.cancel()
            let rest = DispatchWorkItem { [weak self] in
                guard let self else { return }
                self.moves = !self.still
                if self.still { self.ended = nil } else { withAnimation(Motion.reveal) { self.ended = nil } }
            }
            self.rest = rest
            DispatchQueue.main.asyncAfter(deadline: .now() + Self.showsTheEnd, execute: rest)
        }
    }

    /// Shows the setting the person chose at once. The daemon is told by the caller.
    func choose(policy: String) {
        chosen = (policy, Date())
        moves = !still
        if still { status?.policy = policy } else { withAnimation(Motion.reveal) { status?.policy = policy } }
    }

    // MARK: How things stand, in words and as a loop

    /// A few words for how things stand. The panel and the main window both say them.
    var headline: String {
        guard let status else { return asked ? "Not running" : "Starting" }
        if let ended, status.phone != nil { return Outcome.look(of: ended.result).word }
        if !status.waiting.isEmpty { return "Waiting for your phone" }
        if status.phone == nil { return "No phone paired" }
        if status.phoneProblem != nil { return "Phone out of reach" }
        return "Watching for sign-ins"
    }

    /// The loop between this Mac and the phone, in the state the daemon reports. It is
    /// one view through every state, so that it can move from each to the next.
    /// `mac` is what this Mac is called at its station. With `quiet`, nothing is written
    /// under the names while the loop is at rest: the main window says it in a sentence.
    func loop(_ status: DaemonStatus, mac name: String = "This Mac", quiet: Bool = false) -> LoopTrack {
        let mac = (name: name, note: "")
        guard let phone = status.phone else {
            return LoopTrack(stage: .pairing, left: mac, right: ("No phone yet", quiet ? "" : "sign-ins stay on this Mac"))
        }
        if let ended {
            // A sign-in has just come back, or will not: the loop shows which, for a moment.
            return LoopTrack(stage: ended.result == "accepted" ? .closed : .ended, left: (mac.name, ended.cli), right: (phone, ended.host))
        }
        if let problem = status.phoneProblem {
            let why = problem.contains("new address") ? "tunnel address changed" : problem.contains("starting") ? "tunnel is starting" : "tunnel is down"
            return LoopTrack(stage: .broken, left: mac, right: (phone, why), rightTint: Theme.amber)
        }
        if let login = status.waiting.first {
            return LoopTrack(stage: .out, expires: login.expires, left: (mac.name, login.cli), right: (phone, "\(login.host) is with it"))
        }
        return LoopTrack(stage: .idle, left: mac, right: (phone, quiet ? "" : status.route))
    }
}

/// How a finished sign-in is shown: its sign, its colours and its word.
enum Outcome {
    static func look(of result: String) -> (symbol: String, tint: Color, fill: Color, word: String) {
        switch result {
        case "accepted": return ("checkmark", Theme.go, Theme.goSoft, "Signed in")
        case "denied": return ("minus", Theme.ink2, Theme.tonal, "Denied on the phone")
        case "expired": return ("minus", Theme.ink2, Theme.tonal, "Nobody answered")
        case "listener_gone": return ("minus", Theme.ink2, Theme.tonal, "Finished another way")
        default: return ("xmark", Theme.red, Theme.redSoft, "Did not go through")
        }
    }
}

/// What the buttons of the panel and of the main window do. The app delegate fills these in.
struct StatusActions {
    var pair: () -> Void = {}
    var becomeDefault: () -> Void = {}
    var setPolicy: (String) -> Void = { _ in }
    var startDaemon: () -> Void = {}
    var more: () -> Void = {}
    /// Shows the main window.
    var open: () -> Void = {}

    // The main window's.
    var restoreDefault: () -> Void = {}
    /// The browser ordinary links go to, by its bundle identifier.
    var chooseBrowser: (String) -> Void = { _ in }
    var forgetPhone: () -> Void = {}
    var chooseConnection: () -> Void = {}
    var setOpensAtLogin: (Bool) -> Void = { _ in }
    var copyInstallCommand: () -> Void = {}
    var showLog: () -> Void = {}
    /// Takes a remote machine off the list, by its id.
    var forgetRemote: (String) -> Void = { _ in }
    /// Asks the daemon how things stand now.
    var refresh: () -> Void = {}
}

/// The panel under the menu bar icon. At its top is the loop between this Mac and the
/// phone, which says how things stand; under it, the one setting changed often and what
/// happened lately. Everything else is in the menu behind the gear.
struct StatusPanel: View {
    @ObservedObject var model: StatusModel
    var actions = StatusActions()
    @Environment(\.reducesMotion) private var reduceMotion

    /// How many finished sign-ins are listed.
    static let recentShown = 4

    /// A block of the panel that comes or goes: see `Motion.block`.
    private var block: AnyTransition { Motion.block(still: reduceMotion) }

    /// The height the panel is shown at. When what is in it gets taller or shorter while
    /// it is watched, this follows over a moment, and the popover with it: the popover
    /// would otherwise change size in one step, with the panel's blocks still on their way.
    @State private var height: CGFloat?

    var body: some View {
        blocks
            .fixedSize(horizontal: false, vertical: true)
            .background(GeometryReader { geometry in Color.clear.preference(key: Tall.self, value: geometry.size.height) })
            .modifier(Shown(height: height))
            .background(Theme.background)
            .onPreferenceChange(Tall.self) { tall in
                guard tall > 0, tall != height else { return }
                if height != nil, model.moves { withAnimation(Motion.reveal) { height = tall } } else { height = tall }
            }
    }

    /// How tall the panel's blocks are together.
    private struct Tall: PreferenceKey {
        static var defaultValue: CGFloat = 0
        static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
    }

    /// Shows the panel at a height that can be animated: every frame on the way is laid
    /// out, so the popover gets each height in turn.
    private struct Shown: ViewModifier, Animatable {
        var height: CGFloat?

        var animatableData: CGFloat {
            get { height ?? 0 }
            set { if height != nil { height = newValue } }
        }

        func body(content: Content) -> some View {
            // The height is what the panel asks for, not what it insists on: while the
            // popover is a frame behind, the blocks stay at its top edge and do not shift.
            content.frame(minHeight: 0, idealHeight: height, maxHeight: .infinity, alignment: .top).clipped()
        }
    }

    private var blocks: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Brand()
                Spacer()
                Text(model.headline).font(.system(size: 12, weight: .medium)).foregroundStyle(Theme.ink2).swaps(on: model.headline)
            }
            if let status = model.status {
                loopCard(status)
                if !model.isDefaultBrowser { DefaultBrowserNotice(action: actions.becomeDefault).transition(block) }
                PolicyControl(model: model, status: status, setPolicy: actions.setPolicy)
                if !status.recent.isEmpty { recent(status).transition(block) }
            } else if model.asked {
                daemonDown.transition(block)
            }
            footer
        }
        .padding(18)
        .frame(width: 348)
    }

    // MARK: The loop

    private func loopCard(_ status: DaemonStatus) -> some View {
        Card {
            VStack(alignment: .leading, spacing: 12) {
                model.loop(status)
                if let problem = status.phoneProblem, status.phone != nil {
                    Notice {
                        VStack(alignment: .leading, spacing: 9) {
                            Text(DaemonStatus.explain(problem)).font(.system(size: 12)).foregroundStyle(Theme.ink).fixedSize(horizontal: false, vertical: true)
                            if problem.contains("new address") {
                                Button("Show a new code…", action: actions.pair).buttonStyle(PrimaryButtonStyle(compact: true))
                            }
                        }
                    }
                    .transition(block)
                }
                if status.phone == nil {
                    Button("Pair a phone…", action: actions.pair).buttonStyle(PrimaryButtonStyle()).transition(block)
                }
            }
        }
    }

    // MARK: Recent

    private func recent(_ status: DaemonStatus) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Caption("Recent")
            RecentRows(logins: Array(status.recent.prefix(Self.recentShown)))
        }
    }

    // MARK: Small parts

    private var footer: some View {
        HStack(spacing: 12) {
            Text(model.status.map { "Farloop \($0.version)" } ?? "Farloop").font(.system(size: 11.5)).foregroundStyle(Theme.ink2)
            Spacer()
            // The main window: everything that is not in this panel.
            Button("Open Farloop", action: actions.open).buttonStyle(LinkButtonStyle(size: 12))
            Button(action: actions.more) {
                Image(systemName: "gearshape.fill")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.ink2)
                    .frame(width: 30, height: 24)
                    .background(Theme.tonal)
                    .clipShape(Capsule())
            }
            .buttonStyle(QuietButtonStyle())
            .accessibilityLabel("More")
        }
        .padding(.horizontal, 2)
    }

    private var daemonDown: some View {
        Card {
            VStack(alignment: .leading, spacing: 12) {
                LoopTrack(stage: .ended, left: ("This Mac", "Farloop is not running"), right: ("", ""))
                Text("Sign-ins open in the browser as usual.").font(.system(size: 12)).foregroundStyle(Theme.ink2)
                Button("Start it", action: actions.startDaemon).buttonStyle(PrimaryButtonStyle())
            }
        }
    }
}

/// Says that Farloop is not the default browser, with the button that makes it so.
struct DefaultBrowserNotice: View {
    var action: () -> Void = {}

    var body: some View {
        Notice {
            VStack(alignment: .leading, spacing: 9) {
                Text("Farloop is not the default browser, so it only sees sign-ins sent with `farloop open` or `farloop run`.")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.ink)
                    .fixedSize(horizontal: false, vertical: true)
                Button("Make Farloop the default browser…", action: action).buttonStyle(PrimaryButtonStyle(compact: true))
            }
        }
    }
}

/// The one setting changed often: when a sign-in goes to the phone.
struct PolicyControl: View {
    @ObservedObject var model: StatusModel
    let status: DaemonStatus
    var caption = "Send sign-ins to the phone"
    var setPolicy: (String) -> Void = { _ in }

    private static let policies: [(value: String, title: String, detail: String)] = [
        ("auto", "When I'm away", "Sign-ins go to the phone when the screen is locked or this Mac has been idle for a minute."),
        ("phone", "Always", "Every sign-in goes to the phone."),
        ("local", "Never", "Every sign-in opens in the browser on this Mac."),
    ]

    var body: some View {
        let chosen = Self.policies.firstIndex { $0.value == status.policy }
        VStack(alignment: .leading, spacing: 8) {
            Caption(caption)
            // One ink pill under the chosen segment. It slides when another is chosen.
            Segments(titles: Self.policies.map(\.title), chosen: chosen) { index in
                // Shown at once, then the daemon is told.
                model.choose(policy: Self.policies[index].value)
                setPolicy(Self.policies[index].value)
            }
            Text(Self.policies.first { $0.value == status.policy }?.detail ?? "")
                .font(.system(size: 11.5))
                .foregroundStyle(Theme.ink2)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 2)
                .swaps(on: status.policy)
        }
    }
}

/// Finished sign-ins, one row each: the site, how it ended, the tool that asked, and when.
struct RecentRows: View {
    let logins: [DaemonStatus.Recent]

    var body: some View {
        ForEach(logins) { login in
            let look = Outcome.look(of: login.result)
            HStack(spacing: 10) {
                Image(systemName: look.symbol)
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(look.tint)
                    .frame(width: 24, height: 24)
                    .background(look.fill)
                    .clipShape(Circle())
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 1) {
                    Text(login.host).font(.system(size: 13.5, weight: .semibold)).foregroundStyle(Theme.ink).lineLimit(1)
                    Text("\(look.word) · \(login.cli)").font(.system(size: 12)).foregroundStyle(Theme.ink2).lineLimit(1).truncationMode(.middle)
                }
                Spacer(minLength: 4)
                if let at = login.at {
                    Text(Self.ago.localizedString(for: at, relativeTo: Date())).font(.system(size: 12)).foregroundStyle(Theme.ink2)
                }
            }
            .padding(.horizontal, 2)
            // A new row fades in at the top while the others make room; the oldest fades out.
            .transition(.asymmetric(insertion: .opacity.animation(Motion.reveal.delay(0.08)), removal: .opacity.animation(Motion.leave)))
        }
    }

    private static let ago: RelativeDateTimeFormatter = {
        let formatter = RelativeDateTimeFormatter()
        formatter.unitsStyle = .abbreviated
        return formatter
    }()
}
