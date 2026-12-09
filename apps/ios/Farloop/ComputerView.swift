import SwiftUI
import UIKit

/// One paired computer: the loop to it, how this phone reaches it, and the way to forget it.
struct ComputerView: View {
    @ObservedObject var model: AppModel
    /// The computer's identifier. Pairing again with the same computer keeps it, so this
    /// screen stays on the computer while its address changes under it.
    let id: String
    @State private var confirming = false
    /// The computer and its reach as this screen showed them last. Once it is forgotten
    /// the screen goes on showing them while the home screen takes over, instead of
    /// going blank on the way out.
    @State private var last: Computer?
    @State private var lastReach = Reach.connecting
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var dynamic

    var body: some View {
        let current = model.computers.first(where: { $0.id == id })
        Group {
            if let computer = current ?? last {
                detail(computer, reach: current.map(model.reach(of:)) ?? lastReach)
                    // What is shown of a computer that is gone is only a picture of it.
                    .allowsHitTesting(current != nil)
            } else {
                Color.clear.screen()
            }
        }
        .onChange(of: current, initial: true) { _, computer in
            if let computer { last = computer }
        }
        .onChange(of: current.map(model.reach(of:)), initial: true) { _, reach in
            if let reach { lastReach = reach }
        }
        // The screen draws its own round back button. The swipe from the left edge
        // still goes back (see `UINavigationController` below).
        .toolbar(.hidden, for: .navigationBar)
    }

    private func detail(_ computer: Computer, reach: Reach) -> some View {
        Page {
            VStack(alignment: .leading, spacing: 0) {
                RoundButton(symbol: "chevron.left", label: "Back") { dismiss() }

                DisplayLine(computer.name, size: 40, width: 100)
                    .padding(.top, 26)

                LoopTrack(
                    phase: reach.phase,
                    left: .init(name: computer.name, detail: computer.route),
                    right: .init(name: "This phone", detail: reach.short, warns: reach.isLasting),
                    spoken: "\(computer.name) is \(reach.short), \(computer.hosted ? "through its tunnel" : "through a relay")."
                )
                .padding(.top, 26)

                VStack(spacing: 0) {
                    Row(label: "Connection") {
                        Text(computer.hosted ? "Through a tunnel to this computer" : "Through a relay")
                            .type(.rowValue)
                            .padding(.top, 3)
                    }
                    Hairline()
                    Row(label: "Address") {
                        Text(computer.relayHost)
                            .font(.system(size: 15 * TypeScale.text(dynamic), weight: .medium, design: .monospaced))
                            .textSelection(.enabled)
                            .padding(.top, 4)
                    }
                    // A machine that showed no code of its own: the computer that asked for it.
                    if let addedBy = computer.addedBy {
                        Hairline()
                        Row(label: "Added by") {
                            Text(addedBy)
                                .type(.rowValue)
                                .padding(.top, 3)
                        }
                    }
                }
                .card()
                .padding(.top, 14)

                if computer.hosted {
                    Text("Requests from this computer arrive while Farloop is open. If the computer restarts, its tunnel gets a new address. Scan a new code from it to reconnect.")
                        .type(.body)
                        .foregroundStyle(Theme.ink2)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, 4)
                        .padding(.top, 16)
                        .padding(.bottom, 14)
                    Button("Scan a new code") { model.openPairing() }
                        .buttonStyle(.tonal)
                }

                Button("Forget this computer") { confirming = true }
                    .buttonStyle(.destructive)
                    .padding(.top, computer.hosted ? 6 : 16)
                    .alert("Forget \(computer.name)?", isPresented: $confirming) {
                        Button("Forget", role: .destructive) { model.forget(computer) }
                        Button("Cancel", role: .cancel) {}
                    } message: {
                        Text("Its sign-in requests will stop arriving here. Also run farloop unpair on the computer.")
                    }
            }
        }
        .onChange(of: model.prompt?.id) { _, _ in
            // A sign-in request is about to cover the screen, and it cannot while an alert is up.
            confirming = false
        }
    }
}

extension Reach {
    /// Under "This phone", at the far end of a computer's track.
    var short: String {
        switch self {
        case .connected: "in reach"
        case .unreachable(lasting: true): "out of reach"
        case .connecting, .unreachable: "connecting…"
        }
    }
}

/// A caption and, under it, what it names. Stacked, so that neither is cut at large text sizes.
private struct Row<Value: View>: View {
    let label: String
    @ViewBuilder var value: Value

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(label)
                .type(.rowDetail)
                .foregroundStyle(Theme.ink2)
            value
                .foregroundStyle(Theme.ink)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.vertical, 15)
        .frame(maxWidth: .infinity, alignment: .leading)
        .accessibilityElement(children: .combine)
    }
}

/// With the navigation bar hidden, UIKit also turns off the swipe from the left edge that
/// goes back (tried on iOS 26: without this, the swipe does nothing). This hands the
/// decision to the navigation controller itself: swipe back whenever there is a screen to
/// go back to.
extension UINavigationController: @retroactive UIGestureRecognizerDelegate {
    override open func viewDidLoad() {
        super.viewDidLoad()
        interactivePopGestureRecognizer?.delegate = self
    }

    public func gestureRecognizerShouldBegin(_ gestureRecognizer: UIGestureRecognizer) -> Bool {
        viewControllers.count > 1
    }
}
