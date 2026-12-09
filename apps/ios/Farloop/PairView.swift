import AVFoundation
import SwiftUI
import UIKit

/// Pairing, from the code to how it ends: scan the code the computer shows (or paste it
/// where there is no camera), wait for the computer's answer, and say how it went.
///
/// The code holds a one-time secret. It goes straight to the engine (`AppModel.scanned`)
/// and is not kept, logged or copied anywhere by the app.
struct PairView: View {
    @ObservedObject var model: AppModel
    @State private var camera: Camera
    @State private var pasting: Bool
    /// What these screens showed last. They go on showing it while they close, when the
    /// model is already back at the start: nothing changes on a screen that is leaving.
    @State private var held = PairingState.idle
    /// iOS has been asked for the camera.
    @State private var asked = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private enum Camera {
        case unknown, allowed, refused, missing
    }

    /// Which of the stages is up.
    private enum Stage {
        case progress, failed, paste, refused, scanner

        init(_ pairing: PairingState, pasting: Bool, refused: Bool) {
            switch pairing {
            case .waiting, .paired: self = .progress
            case .failed: self = .failed
            case .idle: self = pasting ? .paste : refused ? .refused : .scanner
            }
        }
    }

    /// What is known about the camera is known before the first picture: these screens
    /// open on the stage they will stay on, and no stage is seen giving way to another
    /// while they come up.
    init(model: AppModel) {
        self.model = model
        _camera = State(initialValue: Self.cameraNow())
        _pasting = State(initialValue: model.pairingByPaste)
    }

    var body: some View {
        let pairing = model.pairingShown ? model.pairing : held
        // `move`: one stage leaves, then the next one settles in. The camera fills the
        // screen, so it only fades.
        let stage = Motion.stage(still: reduceMotion)
        ZStack {
            // The ground the stages share, so that none of them fades over anything else.
            // The stages are given a place above it: a view on its way out of a stack
            // is otherwise drawn under everything, and would be gone at once.
            Backdrop()
            if let progress = pairing.progress {
                // The wait and its good end are one stage: the track stays where it is.
                PairingProgress(progress: progress, cancel: model.cancelPairing, done: model.closePairing)
                    .transition(stage)
                    .zIndex(1)
            } else if case .failed(let reason) = pairing {
                PairingFailed(reason: reason, again: model.resetPairing, close: model.closePairing)
                    .transition(stage)
                    .zIndex(1)
            } else if pasting || camera == .missing {
                PasteView(model: model, scan: camera == .missing ? nil : { pasting = false })
                    .transition(stage)
                    .zIndex(1)
            } else if camera == .refused {
                CameraRefused(paste: { pasting = true }, close: model.closePairing)
                    .transition(stage)
                    .zIndex(1)
            } else {
                ScannerView(model: model, live: camera == .allowed, paste: { pasting = true })
                    .transition(Motion.stage(still: reduceMotion, rises: false))
                    .zIndex(1)
            }
        }
        .moves(on: Stage(pairing, pasting: pasting || camera == .missing, refused: camera == .refused))
        .onChange(of: model.pairing, initial: true) { _, pairing in
            if model.pairingShown { held = pairing }
        }
        .onAppear {
            // Only where iOS has to ask the person first. Coming back from a sign-in
            // request shown over these screens is not a new start.
            guard camera == .unknown, !asked else { return }
            asked = true
            AVCaptureDevice.requestAccess(for: .video) { allowed in
                DispatchQueue.main.async { camera = allowed ? .allowed : .refused }
            }
        }
    }

    /// Whether the camera may be used, as far as that can be said without asking.
    private static func cameraNow() -> Camera {
        #if DEBUG
        // A picture stands in for the camera, or the camera is said to have been refused.
        if DebugArguments.scanImage != nil { return .allowed }
        if DebugArguments.camera == "refused" { return .refused }
        #endif
        guard AVCaptureDevice.default(for: .video) != nil else { return .missing }
        switch AVCaptureDevice.authorizationStatus(for: .video) {
        case .authorized: return .allowed
        case .notDetermined: return .unknown
        default: return .refused
        }
    }
}

// MARK: Paste

/// For a simulator, or a phone whose camera is not available: the code as text
/// (`farloop pair --text` prints it).
private struct PasteView: View {
    @ObservedObject var model: AppModel
    /// Goes back to the camera, where there is one.
    let scan: (() -> Void)?
    @State private var code = ""
    @FocusState private var focused: Bool
    @Environment(\.dynamicTypeSize) private var dynamic
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Page {
            VStack(alignment: .leading, spacing: 0) {
                RoundButton(symbol: "xmark", label: "Close", action: model.closePairing)

                DisplayText("Paste the pairing code", size: 34, width: 112)
                    .padding(.top, 26)
                Sentence([.plain("Run "), .chip("farloop pair"), .plain(", or choose Pair a phone from the menu bar icon.")], style: .bodyLarge, color: Theme.ink2, chipSize: 14)
                    .padding(.top, 14)

                VStack(alignment: .trailing, spacing: 10) {
                    TextField("farloop:pair?…", text: $code, axis: .vertical)
                        .lineLimit(3...6)
                        .font(.system(size: 14.5 * TypeScale.text(dynamic), design: .monospaced))
                        .foregroundStyle(Theme.ink)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.asciiCapable)
                        .focused($focused)
                        .accessibilityLabel("Pairing code")
                    // The system's own button: it pastes without iOS asking first.
                    PasteButton(payloadType: String.self) { strings in
                        guard let text = strings.first else { return }
                        DispatchQueue.main.async {
                            code = text.trimmingCharacters(in: .whitespacesAndNewlines)
                            clearNote()
                        }
                    }
                    .labelStyle(.titleAndIcon)
                    .buttonBorderShape(.capsule)
                    .tint(Color(light: 0x14161A, dark: 0x3A3D44))
                }
                .card(radius: 20, padding: EdgeInsets(top: 16, leading: 16, bottom: 12, trailing: 12))
                .padding(.top, 24)

                if let note = model.scanNote {
                    WarningBox(verbatim: note)
                        .padding(.top, 12)
                        .transition(Motion.block(still: reduceMotion))
                }

                Sentence([.chip("farloop pair --text"), .plain(" prints the code as text. It works once, for two minutes.")], style: .body, color: Theme.ink2, chipSize: 13.5)
                    .padding(.horizontal, 4)
                    .padding(.top, 14)
            }
            // `reveal`: the line under the note slides down to make room for it, and back.
            .animation(Motion.room(opening: model.scanNote != nil, still: reduceMotion), value: model.scanNote)
        } buttons: {
            Button("Pair") {
                let text = code
                code = ""
                focused = false
                model.scanned(text)
            }
            .buttonStyle(.primary)
            .disabled(code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            if let scan {
                Button("Scan a code instead", action: scan)
                    .buttonStyle(.quiet)
            }
        }
        .onChange(of: code) { _, text in
            if !text.isEmpty { clearNote() }
        }
    }

    /// The note goes in a change of its own, a moment after the text: a change that
    /// comes from the text field is one SwiftUI does not animate, and the note would be
    /// cut instead of fading.
    private func clearNote() {
        guard model.scanNote != nil else { return }
        DispatchQueue.main.async { model.clearScanNote() }
    }
}

// MARK: The camera was refused

private struct CameraRefused: View {
    let paste: () -> Void
    let close: () -> Void

    var body: some View {
        Page {
            VStack(alignment: .leading, spacing: 0) {
                RoundButton(symbol: "xmark", label: "Close", action: close)
                // The track sits where it does on the screens that follow a code.
                LoopTrack(
                    phase: .pairing,
                    left: .init(name: "Your computer"),
                    right: .init(name: "This phone"),
                    spoken: "No computer is being paired yet."
                )
                .padding(.top, 150 - 22 - 44)
                DisplayText("Farloop can't use the camera.", size: 34, width: 112)
                    .padding(.top, 22)
                Text("Scanning the pairing code needs the camera. Allow it for Farloop in Settings, or paste the code instead.")
                    .type(.bodyLarge)
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 14)
            }
        } buttons: {
            Button("Open Settings") {
                if let settings = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(settings) }
            }
            .buttonStyle(.primary)
            Button("Paste a code instead", action: paste)
                .buttonStyle(.quiet)
        }
    }
}

// MARK: Waiting for the computer, and how it ended

extension PairingState {
    /// A pairing the computer has been asked for: how far it is.
    struct Progress: Equatable {
        var computer: String
        /// After twenty seconds without an answer.
        var slow = false
        /// Set once the computer has answered: how it is reached ("through its tunnel",
        /// or the relay's host), and whether that is a tunnel.
        var route: String?
        var hosted = false
    }

    var progress: Progress? {
        switch self {
        case .waiting(let computer, let slow): Progress(computer: computer, slow: slow)
        case .paired(let computer, let hosted, let route): Progress(computer: computer, route: route, hosted: hosted)
        case .idle, .failed: nil
        }
    }
}

/// Waiting for the computer, and paired. One screen for both, so that the loop which was
/// waiting is the loop that closes: the track stays where it is, its dots stop travelling,
/// the line draws out and back, and the point lights. Only the words under it change.
private struct PairingProgress: View {
    let progress: PairingState.Progress
    let cancel: () -> Void
    let done: () -> Void
    /// The stage has arrived. Most computers answer before that, and then the words for
    /// waiting are never shown: they would only flash by under "Paired."
    @State private var arrived = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let computer = progress.computer
        let words = Motion.stage(still: reduceMotion)
        Page(top: 150) {
            VStack(alignment: .leading, spacing: 0) {
                LoopTrack(
                    phase: progress.route == nil ? .pairing : .idle,
                    left: .init(name: computer, detail: progress.route ?? "answering…"),
                    right: .init(name: "This phone", detail: progress.route == nil ? "" : "in reach"),
                    searching: progress.route == nil,
                    waitsForStage: true,
                    spoken: progress.route == nil ? "Waiting for \(computer) to answer." : "\(computer) is in reach, \(progress.hosted ? "through its tunnel" : "through a relay")."
                )
                if progress.route == nil {
                    VStack(alignment: .leading, spacing: 0) {
                        DisplayText("Closing the loop with \(computer)…", size: 40, width: 112)
                            .padding(.top, 22)
                        Text("Keep the code on the computer's screen until this finishes.")
                            .type(.bodyLarge)
                            .foregroundStyle(Theme.ink2)
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.top, 14)
                        if progress.slow {
                            Text("Still waiting. The code lasts two minutes. Check that the computer is online.")
                                .type(.bodyLarge)
                                .foregroundStyle(Theme.ink2)
                                .fixedSize(horizontal: false, vertical: true)
                                .padding(.top, 12)
                                .transition(Motion.block(still: reduceMotion))
                        }
                    }
                    .opacity(arrived ? 1 : 0)
                    .transition(words)
                } else {
                    VStack(alignment: .leading, spacing: 0) {
                        DisplayText("Paired.", size: 54)
                            .padding(.top, 22)
                        Sentence([.plain("Sign-in requests from "), .strong(computer), .plain(" will appear here.")], color: Theme.ink2, strong: Theme.ink)
                            .padding(.top, 14)
                        if progress.hosted {
                            Text("This computer is reached through a tunnel, so requests arrive while Farloop is open.")
                                .type(.body)
                                .foregroundStyle(Theme.ink2)
                                .fixedSize(horizontal: false, vertical: true)
                                .padding(.top, 12)
                        }
                    }
                    .transition(words)
                }
            }
            .moves(on: progress.route == nil)
        } buttons: {
            Group {
                if progress.route == nil {
                    Button("Cancel", action: cancel)
                        .buttonStyle(.quiet)
                        .opacity(arrived ? 1 : 0)
                        .transition(Motion.words)
                } else {
                    Button("Done", action: done)
                        .buttonStyle(.primary)
                        .transition(Motion.words)
                }
            }
            .moves(on: progress.route == nil)
        }
        .animation(Motion.swap, value: arrived)
        .task {
            try? await Task.sleep(for: .seconds(Motion.arrival))
            arrived = true
        }
    }
}

private struct PairingFailed: View {
    let reason: String
    let again: () -> Void
    let close: () -> Void

    var body: some View {
        Page(top: 170) {
            VStack(alignment: .leading, spacing: 0) {
                LoopTrack(phase: .ended, from: .pairing, waitsForStage: true, spoken: "The loop to the computer was not closed.")
                DisplayText("Not paired.", size: 46)
                    .padding(.top, 26)
                Text(verbatim: reason)
                    .type(.lede)
                    .foregroundStyle(Theme.ink2)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.top, 14)
            }
        } buttons: {
            Button("Scan again", action: again)
                .buttonStyle(.primary)
            Button("Close", action: close)
                .buttonStyle(.quiet)
        }
    }
}
