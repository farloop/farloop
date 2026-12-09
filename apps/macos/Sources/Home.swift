import SwiftUI

/// The first tab: the loop and how things stand, the one setting changed often, and what
/// happened lately. It says what the panel says, with more room.
struct HomeTab: View {
    @ObservedObject var model: StatusModel
    @ObservedObject var app: AppModel
    var actions = StatusActions()
    @Environment(\.reducesMotion) private var reduceMotion

    /// How many finished sign-ins are listed.
    static let recentShown = 6

    /// A block that comes or goes: see `Motion.block`.
    private var block: AnyTransition { Motion.block(still: reduceMotion) }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            if let status = model.status {
                standing(status)
                if !model.isDefaultBrowser { DefaultBrowserNotice(action: actions.becomeDefault).transition(block) }
                PolicyControl(model: model, status: status, caption: "Sign in on the phone", setPolicy: actions.setPolicy)
                recent(status)
            } else if model.asked {
                down.transition(block)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: How things stand

    /// The loop, large, with this Mac's own name at its station, and under it a headline
    /// and one line.
    private func standing(_ status: DaemonStatus) -> some View {
        let words = self.words(status)
        var loop = model.loop(status, mac: app.computer, quiet: true)
        loop.height = 56
        return VStack(alignment: .leading, spacing: 20) {
            loop
            said(words.headline, words.line)
            if status.phone == nil {
                Button("Pair a phone…", action: actions.pair).buttonStyle(PrimaryButtonStyle()).frame(width: 220).transition(block)
            } else if status.phoneProblem?.contains("new address") == true, model.ended == nil {
                Button("Show a new code…", action: actions.pair).buttonStyle(PrimaryButtonStyle(compact: true)).transition(block)
            }
        }
    }

    private func said(_ headline: String, _ line: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(headline).display(30, width: 112).fixedSize(horizontal: false, vertical: true).swaps(on: headline)
            Text(line).font(.system(size: 13.5)).foregroundStyle(Theme.ink2).fixedSize(horizontal: false, vertical: true).swaps(on: line)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The panel's words for how things stand, and one sentence that says what the
    /// panel writes under the loop.
    private func words(_ status: DaemonStatus) -> (headline: String, line: String) {
        guard let phone = status.phone else { return ("Pair your phone.", "Until then, sign-ins stay on this Mac.") }
        if let ended = model.ended { return (model.headline, "\(ended.host) · \(ended.cli)") }
        if let login = status.waiting.first { return (model.headline, "\(login.host) is with \(phone).") }
        if let problem = status.phoneProblem { return (model.headline, DaemonStatus.explain(problem)) }
        let route = status.route
        return (model.headline, route.hasPrefix("in reach") ? "\(phone) is \(route)." : "The \(route).")
    }

    // MARK: Recent

    private func recent(_ status: DaemonStatus) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Caption("Recent")
            Card(padding: 14) {
                if status.recent.isEmpty {
                    Text("Nothing yet.").font(.system(size: 12.5)).foregroundStyle(Theme.ink2).padding(.horizontal, 2).transition(.opacity)
                } else {
                    VStack(alignment: .leading, spacing: 10) {
                        RecentRows(logins: Array(status.recent.prefix(Self.recentShown)))
                    }
                }
            }
        }
    }

    // MARK: The daemon is not there

    private var down: some View {
        VStack(alignment: .leading, spacing: 20) {
            LoopTrack(stage: .ended, height: 56, left: (app.computer, "Farloop is not running"), right: ("", ""))
            said("Not running", "Sign-ins open in the browser as usual.")
            Button("Start it", action: actions.startDaemon).buttonStyle(PrimaryButtonStyle()).frame(width: 220)
        }
    }
}
