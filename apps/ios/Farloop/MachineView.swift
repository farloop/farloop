import SwiftUI
import UIKit

// "Add this machine?": a paired computer asks this phone to take on a machine that has no
// screen to show a pairing code on (a server, a cloud machine). The question comes inside
// that computer's sealed session and is shown like a sign-in request: on the same cover
// (`PromptView`), with the same loop and the same motion. The question is with the phone,
// and the computer waits for the answer.
//
// Every word these screens show is in this file. The Android app uses the same ones.

/// The question: which machine, who asks, and Add or Don't add. Nothing is added by being
/// asked. Only the tap on Add adds the machine (`AppModel.addMachine`).
struct MachineQuestion: View {
    @ObservedObject var model: AppModel
    let prompt: Prompt
    let machine: String

    var body: some View {
        Page {
            VStack(alignment: .leading, spacing: 0) {
                DisplayText("Add \(machine)?", size: 40, width: 112)
                Sentence([.strong(prompt.computer), .plain(" asks to add machines under this name. They will send their sign-ins to this phone, like a computer you paired.")])
                    .padding(.top, 14)

                LoopTrack(
                    phase: .out,
                    expires: prompt.expires,
                    lastMinute: "This request expires in one minute.",
                    left: .init(name: prompt.computer, detail: "waiting for your answer"),
                    right: .init(name: "This phone", detail: "it is with you"),
                    arrives: true,
                    spoken: "The question is with this phone. \(prompt.computer) is waiting for your answer."
                )
                .padding(.top, 30)

                Text("Agree only if you are setting them up yourself, right now.")
                    .type(.body)
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 8)
            }
        } buttons: {
            Button("Add", action: model.addMachine)
                .buttonStyle(.primary)
            Button("Don't add", action: model.declineMachine)
                .buttonStyle(.quiet)
        }
    }
}

/// After Add: the computer is making the machine's setup key, then how it ended. Also how
/// a question ended that nobody answered: it ran out, or was taken back on the computer.
///
/// One screen for the wait and the result, as for a sign-in, so that the loop which was
/// out is the loop that closes: on "Added." the way back draws and the check springs in.
struct MachineOutcome: View {
    @ObservedObject var model: AppModel
    let prompt: Prompt
    let machine: String
    let stage: Stage
    /// The stage has arrived. The computer mostly answers before that, and then
    /// "Adding…" is never shown: it would only flash by under the result.
    @State private var arrived = false

    var body: some View {
        let ending = stage.ending
        let added = ending?.kind == .accepted
        Page(top: 170) {
            VStack(alignment: .leading, spacing: 0) {
                LoopTrack(
                    phase: ending == nil ? .returning : added ? .closed : .ended,
                    from: .out,
                    waitsForStage: true,
                    spoken: ending == nil ? "Adding \(machine)." : added ? "\(machine) was added." : "\(machine) was not added."
                )
                // `swap`: the words that waited leave, then the result comes.
                Group {
                    if let ending {
                        VStack(alignment: .leading, spacing: 0) {
                            DisplayText(ending.machineTitle, size: added ? 54 : 46)
                            if added {
                                Sentence([.strong(machine), .plain(" can now ask this phone to sign in.")], color: Theme.ink2, strong: Theme.ink)
                                    .padding(.top, 14)
                            } else if let words = ending.machineWords(computer: prompt.computer) {
                                Text(verbatim: words)
                                    .type(.lede)
                                    .foregroundStyle(Theme.ink2)
                                    .fixedSize(horizontal: false, vertical: true)
                                    .padding(.top, 14)
                            }
                        }
                        .transition(Motion.words)
                    } else {
                        DisplayText("Adding…", size: 34, width: 112)
                            .opacity(arrived ? 1 : 0)
                            .transition(Motion.words)
                    }
                }
                .padding(.top, 26)
                .moves(on: ending == nil)
            }
        } buttons: {
            Group {
                if ending == nil {
                    Button("Close", action: model.dismiss)
                        .buttonStyle(.quiet)
                        .opacity(arrived ? 1 : 0)
                        .transition(Motion.words)
                } else {
                    Button("Done", action: model.dismiss)
                        .buttonStyle(.primary)
                        .transition(Motion.words)
                }
            }
            .moves(on: ending == nil)
        }
        .animation(Motion.swap, value: arrived)
        .task {
            try? await Task.sleep(for: .seconds(Motion.arrival))
            arrived = true
        }
        .onChange(of: ending, initial: true) { _, ending in
            if let ending { UIAccessibility.post(notification: .screenChanged, argument: ending.machineTitle) }
        }
    }
}

extension Ending {
    /// How a question about a machine ended, in a word or two.
    fileprivate var machineTitle: String {
        switch kind {
        case .accepted: "Added."
        case .expired: "Too late."
        case .listenerGone: "Cancelled."
        case .denied, .rejected, .failed: "Not added."
        }
    }

    /// What is said under it when the machine was not added. For a failure this is what
    /// the computer (or the engine on this phone) said about it, or nothing.
    fileprivate func machineWords(computer: String) -> String? {
        switch kind {
        case .accepted: nil
        case .expired: "The request ran out. Start again on \(computer)."
        case .listenerGone: "It was cancelled on \(computer)."
        case .denied, .rejected, .failed: detail.isEmpty ? nil : detail
        }
    }
}
