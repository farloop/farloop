import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// Everything about one login, from the question to how it ended. It covers the screen
/// until the person has seen the result: a sign-in request is not swiped away unanswered.
///
/// The track is on every one of these screens and says where the sign-in is: with this
/// phone, on its way back, or home.
///
/// The question a computer asks about a machine it wants added is shown on this same
/// cover, in the same two stages. Its screens are in `MachineView.swift`.
struct PromptView: View {
    @ObservedObject var model: AppModel
    let prompt: Prompt
    /// The stage this screen showed last. When the next request takes over while this
    /// screen is still closing, it goes on showing how its own one ended.
    @State private var held: Stage?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let stage = model.prompt?.id == prompt.id ? model.stage : held ?? model.stage
        // `move`: the question leaves, then the way back and the result settle in.
        let move = Motion.stage(still: reduceMotion)
        ZStack {
            // The ground both stages share, so that neither fades over anything else. They
            // are given a place above it, or the one that leaves would be drawn under it.
            Backdrop()
            if let machine = prompt.machine {
                // Not a login: the computer asks to add a machine (`MachineView.swift`).
                // The same two stages, the question and how it ended.
                if stage.isOutcome {
                    MachineOutcome(model: model, prompt: prompt, machine: machine, stage: stage)
                        .transition(move)
                        .zIndex(1)
                } else {
                    MachineQuestion(model: model, prompt: prompt, machine: machine)
                        .transition(move)
                        .zIndex(1)
                }
            } else if stage.isOutcome {
                // One screen for the way back and for how it ended, so that the loop
                // which was growing is the loop that closes.
                OutcomeView(model: model, prompt: prompt, stage: stage)
                    .transition(move)
                    .zIndex(1)
            } else if let code = prompt.code {
                CodeView(model: model, prompt: prompt, code: code)
                    .transition(move)
                    .zIndex(1)
            } else {
                RequestView(model: model, prompt: prompt)
                    .transition(move)
                    .zIndex(1)
            }
        }
        .moves(on: stage.isOutcome)
        .onChange(of: model.stage, initial: true) { _, stage in
            if model.prompt?.id == prompt.id { held = stage }
        }
        .interactiveDismissDisabled()
    }
}

extension Stage {
    /// The result is on its way to the computer, or the login is over.
    var isOutcome: Bool {
        switch self {
        case .asking, .opening, .signingIn: false
        case .sending, .ended: true
        }
    }
}

// MARK: Browser login

/// Where the person will sign in and who asked, with Continue to sign in and Deny. While
/// the system's sign-in browser is up, this screen stays behind it and keeps the track.
private struct RequestView: View {
    @ObservedObject var model: AppModel
    let prompt: Prompt
    /// The stage this screen showed last. It keeps it while it leaves for the result.
    @State private var held = Stage.asking
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let stage = model.stage.isOutcome || model.prompt?.id != prompt.id ? held : model.stage
        let asking = stage == .asking
        Page {
            VStack(alignment: .leading, spacing: 0) {
                ScreenLabel()
                // Both are laid out, so that the track under them stays where it is.
                // `swap`: one fades out, then the other fades in.
                ZStack(alignment: .topLeading) {
                    VStack(alignment: .leading, spacing: 0) {
                        Sentence([.chip(prompt.cli), .plain(" on "), .strong(prompt.computer), .plain(" wants you to sign in at")])
                        HostText(host: prompt.host)
                            .padding(.top, 12)
                    }
                    .opacity(asking ? 1 : 0)
                    .animation(Motion.words(shown: asking), value: asking)
                    .accessibilityHidden(!asking)
                    DisplayText(stage == .opening ? "Opening the sign-in page…" : "Finish signing in in the browser.", size: 34, width: 112)
                        .swaps(on: stage == .opening)
                        .opacity(asking ? 0 : 1)
                        .animation(Motion.words(shown: !asking), value: asking)
                        .accessibilityHidden(asking)
                }
                .padding(.top, 14)

                LoopTrack(
                    phase: .out,
                    expires: prompt.expires,
                    left: .init(name: prompt.computer, detail: "waiting for the result"),
                    right: .init(name: "This phone", detail: "it is with you"),
                    arrives: true,
                    spoken: "The sign-in is with this phone. \(prompt.computer) is waiting for the result."
                )
                .padding(.top, 30)

                Group {
                    if asking {
                        Text("Check that this is the site you expect. You sign in on its own page, in this phone's browser. Farloop only carries the result back.")
                            .transition(Motion.words)
                    } else {
                        Text("You sign in on the page of \(prompt.host) itself. Farloop only passes the result back to the command.")
                            .transition(Motion.words)
                    }
                }
                .type(.body)
                .foregroundStyle(Theme.ink2)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.top, 8)
                .moves(on: asking)

                if let note = model.note {
                    WarningBox(verbatim: note)
                        .padding(.top, 14)
                        .transition(Motion.block(still: reduceMotion))
                }
            }
            // `reveal`: the note comes and goes, and slides to its place when the words
            // above it change length.
            .animation(Motion.room(opening: model.note != nil, still: reduceMotion), value: Layout(asking: asking, note: model.note))
        } buttons: {
            // While the browser is up there is nothing to tap here. The buttons keep
            // their place, so that nothing jumps when the browser closes unfinished.
            Group {
                Button("Continue to sign in", action: model.signIn)
                    .buttonStyle(.primary)
                Button("Deny", action: model.deny)
                    .buttonStyle(.quiet)
            }
            .opacity(asking ? 1 : 0)
            .animation(Motion.words(shown: asking), value: asking)
            .disabled(!asking)
            .accessibilityHidden(!asking)
        }
        .onChange(of: model.stage, initial: true) { _, stage in
            if !stage.isOutcome, model.prompt?.id == prompt.id { held = stage }
        }
    }

    /// What the places of things on this screen depend on.
    private struct Layout: Equatable {
        var asking: Bool
        var note: String?
    }
}

// MARK: Device code

/// The code the command printed, to type on the provider's page. Nothing comes back from
/// this phone: the command finishes by itself once the code is entered.
private struct CodeView: View {
    @ObservedObject var model: AppModel
    let prompt: Prompt
    let code: Prompt.DeviceCode
    @State private var copied = false
    @Environment(\.openURL) private var openURL
    @Environment(\.dynamicTypeSize) private var dynamic

    var body: some View {
        Page {
            VStack(alignment: .leading, spacing: 0) {
                ScreenLabel()
                Sentence([.chip(prompt.cli), .plain(" on "), .strong(prompt.computer), .plain(" wants you to enter a code at")])
                    .padding(.top, 14)
                HostText(host: prompt.host)
                    .padding(.top, 12)

                HStack(alignment: .center, spacing: 12) {
                    let size = 34 * TypeScale.text(dynamic)
                    Text(code.userCode)
                        .font(.system(size: size, weight: .semibold, design: .monospaced))
                        .kerning(0.06 * size)
                        .foregroundStyle(Theme.ink)
                        .lineLimit(1)
                        .minimumScaleFactor(0.4)
                        .textSelection(.enabled)
                        .accessibilityLabel("Code \(code.userCode.map(String.init).joined(separator: " "))")
                    Spacer(minLength: 0)
                    // The pill keeps the size it has for "Copy". "Copied" is a little longer
                    // and takes some of the room beside the word, so nothing around the
                    // button moves: only the word is swapped (`swap`).
                    Button(action: copy) {
                        Text("Copy")
                            .hidden()
                            .overlay {
                                ZStack {
                                    Text(copied ? "Copied" : "Copy")
                                        .swaps(on: copied)
                                }
                                .fixedSize()
                            }
                    }
                    .buttonStyle(.smallTonal)
                    .accessibilityLabel(copied ? "Copied" : "Copy the code")
                }
                .card(padding: EdgeInsets(top: 22, leading: 20, bottom: 18, trailing: 20))
                .padding(.top, 24)

                LoopTrack(
                    phase: .out,
                    expires: prompt.expires,
                    left: .init(name: prompt.computer, detail: "waiting for you to finish"),
                    right: .init(name: "This phone", detail: "enter the code"),
                    arrives: true,
                    spoken: "The sign-in is with this phone. \(prompt.computer) is waiting for you to enter the code."
                )
                .padding(.top, 22)

                Text("Open the page, enter this code there, and approve. Check that this is the site you expect.")
                    .type(.body)
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 8)
            }
        } buttons: {
            Button("Open \(prompt.host)", action: open)
                .buttonStyle(.primary)
            Button("Deny", action: model.deny)
                .buttonStyle(.quiet)
        }
    }

    /// The one thing Farloop ever puts on the clipboard, and only on this tap. It stays
    /// on this device and goes away when the request expires.
    private func copy() {
        UIPasteboard.general.setItems([[UTType.utf8PlainText.identifier: code.userCode]], options: [.localOnly: true, .expirationDate: prompt.expires])
        copied = true
        UIAccessibility.post(notification: .announcement, argument: "Code copied")
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { copied = false }
    }

    /// Opens the page in the system browser, where the person is already signed in.
    private func open() {
        guard let url = URL(string: code.verificationUrl, encodingInvalidCharacters: false), url.scheme == "https" else { return }
        openURL(url)
    }
}

// MARK: Shared pieces

/// The small label at the top of a request.
private struct ScreenLabel: View {
    var body: some View {
        Text("Sign-in request")
            .type(.caption)
            .foregroundStyle(Theme.ink2)
            .accessibilityAddTraits(.isHeader)
    }
}

// MARK: The way back, and how it ended

/// The result on its way to the computer, then how the login ended. The track opens as
/// it was while the sign-in was with the phone: on success the way back draws from right
/// to left and a check springs in where the loop started.
private struct OutcomeView: View {
    @ObservedObject var model: AppModel
    let prompt: Prompt
    let stage: Stage

    var body: some View {
        let ending = stage.ending
        let accepted = ending?.kind == .accepted
        Page(top: 170) {
            VStack(alignment: .leading, spacing: 0) {
                LoopTrack(
                    phase: ending == nil ? .returning : accepted ? .closed : .ended,
                    from: .out,
                    waitsForStage: true,
                    spoken: ending == nil ? "The result is on its way back to \(prompt.computer)." : accepted ? "The loop is closed." : "The loop stayed open."
                )
                // `swap`: the words that waited leave, then the result comes.
                Group {
                    if let ending {
                        VStack(alignment: .leading, spacing: 0) {
                            DisplayText(ending.title, size: accepted ? 54 : 46)
                            if accepted {
                                Sentence([.plain("The loop is closed. "), .chip(prompt.command), .plain(" on \(prompt.computer) has what it needs.")], color: Theme.ink2)
                                    .padding(.top, 14)
                            } else {
                                Text(verbatim: "The loop stayed open. \(ending.sentence)")
                                    .type(.lede)
                                    .foregroundStyle(Theme.ink2)
                                    .fixedSize(horizontal: false, vertical: true)
                                    .padding(.top, 14)
                            }
                            if !ending.detail.isEmpty {
                                Text(verbatim: ending.detail)
                                    .type(.body)
                                    .foregroundStyle(Theme.ink2)
                                    .fixedSize(horizontal: false, vertical: true)
                                    .padding(.top, 12)
                            }
                        }
                        .transition(Motion.words)
                    } else {
                        DisplayText("Sending the result to \(prompt.computer)…", size: 34, width: 112)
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
                        .transition(Motion.words)
                } else {
                    Button("Done", action: model.dismiss)
                        .buttonStyle(.primary)
                        .transition(Motion.words)
                }
            }
            .moves(on: ending == nil)
        }
        .onChange(of: ending, initial: true) { _, ending in
            if let ending { UIAccessibility.post(notification: .screenChanged, argument: ending.title) }
        }
    }
}

extension Stage {
    var ending: Ending? {
        if case .ended(let ending) = self { return ending }
        return nil
    }
}

extension Prompt {
    /// The command's name: its first word. What follows it on the command line is shown
    /// while the request is open and nowhere after.
    var command: String {
        cli.split(separator: " ").first.map(String.init) ?? cli
    }
}
