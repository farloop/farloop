import SwiftUI

/// The second tab: the paired phone, and the remote machines that send their sign-ins
/// to it.
struct DevicesTab: View {
    @ObservedObject var model: StatusModel
    var actions: StatusActions
    var addRemote: () -> Void
    /// The person has asked to forget the phone and has not said yes yet.
    @State private var forgetting = false
    @Environment(\.reducesMotion) private var reduceMotion

    init(model: StatusModel, actions: StatusActions = StatusActions(), addRemote: @escaping () -> Void = {}) {
        self.model = model
        self.actions = actions
        self.addRemote = addRemote
    }

    /// A block that comes or goes: see `Motion.block`.
    private var block: AnyTransition { Motion.block(still: reduceMotion) }

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            if let status = model.status {
                phone(status)
                remotes(status)
            } else if model.asked {
                down
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    // MARK: The phone

    private func phone(_ status: DaemonStatus) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Caption("Phone")
            Card {
                if let name = status.phone {
                    VStack(alignment: .leading, spacing: 14) {
                        named(name, Self.how(status))
                        if forgetting {
                            confirm(name).transition(block)
                        } else {
                            HStack(spacing: 16) {
                                Button("Pair another phone…", action: actions.pair).buttonStyle(TonalButtonStyle(compact: true))
                                Button("Forget this phone") { ask(true) }.buttonStyle(LinkButtonStyle(tint: Theme.red))
                            }
                            .transition(.opacity.animation(Motion.leave))
                        }
                    }
                    .transition(.opacity)
                } else {
                    VStack(alignment: .leading, spacing: 14) {
                        named("No phone yet", "Sign-ins stay on this Mac.")
                        Button("Pair a phone…", action: actions.pair).buttonStyle(PrimaryButtonStyle(compact: true))
                    }
                    .transition(.opacity)
                }
            }
        }
        // A phone that is gone takes the question about it with it.
        .onChange(of: status.phone) { _ in forgetting = false }
    }

    private func named(_ name: String, _ note: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(name).font(.system(size: 15, weight: .semibold)).foregroundStyle(Theme.ink).lineLimit(1)
            Text(note).font(.system(size: 12.5)).foregroundStyle(Theme.ink2).lineLimit(1).truncationMode(.middle)
        }
    }

    /// Forgetting the phone is not undone with a click, so it is asked once more.
    private func confirm(_ name: String) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Forget \(name)? Sign-ins will stay on this Mac until you pair a phone again.")
                .font(.system(size: 12.5))
                .foregroundStyle(Theme.ink)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 10) {
                Button("Forget") {
                    actions.forgetPhone()
                    ask(false)
                }
                .buttonStyle(PrimaryButtonStyle(compact: true))
                Button("Cancel") { ask(false) }.buttonStyle(TonalButtonStyle(compact: true))
            }
        }
    }

    private func ask(_ asking: Bool) {
        if reduceMotion { forgetting = asking } else { withAnimation(Motion.reveal) { forgetting = asking } }
    }

    /// How the phone reaches this Mac, as the tab says it.
    static func how(_ status: DaemonStatus) -> String {
        if status.tunnel != nil { return "Through a tunnel from this Mac" }
        return status.relay.map { "Through \(status.relayIsDefault ? "Farloop's relay" : DaemonStatus.host(of: $0))" } ?? "Paired"
    }

    // MARK: Remote machines

    private func remotes(_ status: DaemonStatus) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            VStack(alignment: .leading, spacing: 4) {
                Caption("Remote machines")
                Text("Servers, cloud machines and the boxes your agents run in. They send their sign-ins to your phone.")
                    .font(.system(size: 12.5))
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 2)
            }
            if !status.remotes.isEmpty {
                Card(padding: 0) {
                    VStack(spacing: 0) {
                        ForEach(Array(status.remotes.enumerated()), id: \.element.id) { index, machine in
                            row(machine, first: index == 0)
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 4)
                }
                .transition(block)
                Text("To stop machines for good, forget their name in the phone app.")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 2)
                    .transition(block)
            }
            Button("Add remote machines…", action: addRemote).buttonStyle(TonalButtonStyle(compact: true)).padding(.top, 2)
        }
    }

    private func row(_ machine: DaemonStatus.Remote, first: Bool) -> some View {
        VStack(spacing: 0) {
            if !first { Hairline() }
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(machine.name).font(.system(size: 13.5, weight: .semibold)).foregroundStyle(Theme.ink).lineLimit(1).truncationMode(.middle)
                    if let added = machine.added {
                        Text("Added \(Self.day.string(from: added))").font(.system(size: 12)).foregroundStyle(Theme.ink2).lineLimit(1)
                    }
                }
                Spacer(minLength: 8)
                Button("Remove from list") { actions.forgetRemote(machine.id) }
                    .buttonStyle(LinkButtonStyle(size: 12.5))
                    .accessibilityLabel("Remove \(machine.name) from list")
            }
            .padding(.vertical, 11)
        }
        // A new row fades in while the others make room; one taken off fades out.
        .transition(.asymmetric(insertion: .opacity.animation(Motion.reveal.delay(0.08)), removal: .opacity.animation(Motion.leave)))
    }

    private static let day: DateFormatter = {
        let formatter = DateFormatter()
        formatter.dateStyle = .medium
        formatter.timeStyle = .none
        return formatter
    }()

    // MARK: The daemon is not there

    private var down: some View {
        VStack(alignment: .leading, spacing: 8) {
            Caption("Phone")
            Card {
                VStack(alignment: .leading, spacing: 14) {
                    named("Farloop is not running", "Sign-ins open in the browser as usual.")
                    Button("Start it", action: actions.startDaemon).buttonStyle(PrimaryButtonStyle(compact: true))
                }
            }
        }
    }
}
