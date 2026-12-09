import SwiftUI

/// Where adding a remote machine stands, for its sheet to show.
///
/// The daemon is asked for a setup key. It passes the question on to the phone, and the
/// key comes back once the person has said yes there. The key is a secret: it is held
/// here only while the sheet shows it, and is never logged, stored or kept after that.
final class RemoteModel: ObservableObject {
    enum Stage: Equatable {
        case name
        /// The phone has been asked. `expires` is when it stops waiting for an answer.
        case approve(phone: String, expires: Date)
        case key(name: String, key: String)
        /// `asked` says the phone had been asked when it failed.
        case failed(String, asked: Bool)
    }

    @Published private(set) var stage = Stage.name
    @Published var name = ""
    /// The daemon has been asked and has not answered yet.
    @Published private(set) var sending = false

    /// The longest name the daemon takes.
    static let longest = 40

    /// Changes with each question, so that a late answer to an old one is ignored.
    private var round = 0
    private var link: DaemonLink.Cancel?

    /// Which step is on screen, whatever it says: the sheet moves from one to the next
    /// when this changes.
    var stageName: String {
        switch stage {
        case .name: return "name"
        case .approve: return "approve"
        case .key: return "key"
        case .failed: return "failed"
        }
    }

    private var trimmed: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var canSend: Bool { !trimmed.isEmpty && !sending }

    /// Opens on the first step, with nothing left from the last time.
    func begin() {
        cancel()
        name = ""
    }

    /// Asks the daemon to add a machine under the name typed in.
    func send() {
        guard canSend else { return }
        round += 1
        let current = round
        let asked = trimmed
        let link = DaemonLink.Cancel()
        self.link = link
        sending = true
        DispatchQueue.global(qos: .userInitiated).async {
            var ended = false
            // The daemon answers twice: that the phone has been asked, and, within the
            // time the phone has, the key or the reason there is none.
            DaemonLink.stream(["op": "remote", "name": asked], timeout: 330, cancel: link) { event in
                let kind = event["event"] as? String
                DispatchQueue.main.async {
                    guard current == self.round else { return }
                    self.sending = false
                    switch kind {
                    case "asking":
                        let left = (event["expires_in_seconds"] as? NSNumber)?.doubleValue ?? 300
                        self.stage = .approve(phone: event["phone"] as? String ?? "your phone", expires: Date().addingTimeInterval(left))
                    case "setup_key":
                        guard let key = event["key"] as? String, !key.isEmpty else { return self.fail("Farloop did not send a key.") }
                        self.stage = .key(name: event["name"] as? String ?? asked, key: key)
                    default:
                        self.fail(event["message"] as? String ?? "It did not work.")
                    }
                }
                ended = kind != "asking"
                return !ended
            }
            DispatchQueue.main.async {
                guard current == self.round, !ended else { return }
                self.sending = false
                self.fail("Farloop did not answer.")
            }
        }
    }

    /// Takes back a question that is still with the phone. What is on screen stays.
    func withdraw() {
        round += 1
        // Closing the connection is what tells the daemon, and through it the phone.
        link?.cancel()
        link = nil
        sending = false
    }

    /// Takes the question back, forgets a key on screen, and goes back to the first step.
    func cancel() {
        withdraw()
        stage = .name
    }

    private func fail(_ message: String) {
        var asked = false
        if case .approve = stage { asked = true }
        // The daemon says "this computer". Here it is a Mac.
        let said = message.replacingOccurrences(of: "this computer", with: "this Mac").replacingOccurrences(of: "This computer", with: "This Mac")
        stage = .failed(said.prefix(1).uppercased() + said.dropFirst() + (said.hasSuffix(".") ? "" : "."), asked: asked)
    }
}

/// The sheet that adds a remote machine: its name, the phone's yes, then the key to run
/// on the machine. One step leaves, then the next settles in its place.
struct RemoteSheet: View {
    @ObservedObject var model: RemoteModel
    /// The paired phone's name, as far as the app knows it.
    let phone: String?
    var close: () -> Void
    @FocusState private var typing: Bool
    @Environment(\.reducesMotion) private var reduceMotion

    init(model: RemoteModel, phone: String?, close: @escaping () -> Void = {}) {
        self.model = model
        self.phone = phone
        self.close = close
    }

    var body: some View {
        ZStack {
            content
                .id(model.stageName)
                .transition(Motion.stage(still: reduceMotion))
        }
        .animation(Motion.enter, value: model.stageName)
        .padding(.horizontal, 36)
        .frame(width: 460, height: 420)
        .background(Theme.background)
        // Escape is left to each step's own Cancel or Close. The step with the key has
        // neither: a key that is shown once must not be lost to a stray key press.
        .interactiveDismissDisabled()
    }

    @ViewBuilder private var content: some View {
        switch model.stage {
        case .name: naming
        case .approve(let phone, let expires): approve(phone, expires: expires)
        case .key(let name, let key): commands(key, for: name)
        case .failed(let message, let asked): failed(message, asked: asked)
        }
    }

    private func headline(_ text: String) -> some View {
        Text(text).display(26, width: 112).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
    }

    private func note(_ text: String) -> some View {
        Text(text).font(.system(size: 13)).foregroundStyle(Theme.ink2).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
    }

    // MARK: 1. Its name

    private var naming: some View {
        VStack(spacing: 16) {
            headline("Add remote machines.")
            note("Give them a name you will recognise on your phone. One key sets up as many machines as you like.")
            TextField("agent-boxes", text: $model.name)
                .textFieldStyle(.roundedBorder)
                .font(.system(size: 14))
                .focused($typing)
                .disabled(model.sending)
                .onSubmit { model.send() }
                .onChange(of: model.name) { name in
                    if name.count > RemoteModel.longest { model.name = String(name.prefix(RemoteModel.longest)) }
                }
                .accessibilityLabel("Name")
                .padding(.vertical, 4)
            Button("Continue") { model.send() }
                .buttonStyle(PrimaryButtonStyle())
                .keyboardShortcut(.defaultAction)
                .disabled(!model.canSend)
            Button("Cancel", action: close)
                .buttonStyle(LinkButtonStyle())
                .keyboardShortcut(.cancelAction)
        }
        .onAppear { typing = true }
    }

    // MARK: 2. The phone's yes

    private func approve(_ phone: String, expires: Date) -> some View {
        VStack(spacing: 18) {
            headline("Approve on \(phone).")
            note("Open Farloop on your phone and tap Add.")
            // The question sets out to the phone, and the time it has runs on the way back.
            LoopTrack(stage: .out, from: .idle, expires: expires, left: ("This Mac", ""), right: (phone, ""))
                .accessibilityLabel("Waiting for \(phone) to answer.")
                .padding(.vertical, 6)
            Button("Cancel") {
                // At once, not when the sheet has gone: the phone stops asking now.
                model.withdraw()
                close()
            }
            .buttonStyle(TonalButtonStyle())
            .keyboardShortcut(.cancelAction)
        }
    }

    // MARK: 3. The key

    private func commands(_ key: String, for name: String) -> some View {
        VStack(spacing: 14) {
            headline("Run this on each machine.")
            // The key is some 280 characters long. Its ends are shown; Copy takes all of it.
            CodeBlock(lines: [Self.install, "farloop join \(Self.shortened(key))"])
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("Two commands: one installs Farloop, one joins it with the key. Copy takes both.")
            CopyButton(style: PrimaryButtonStyle()) { Clipboard.copy("\(Self.install)\nfarloop join \(key)\n", secret: true) }
                .keyboardShortcut(.defaultAction)
            note("This key is shown once, and it sets up every machine you add as \(name). Treat it like a password: whoever has it can ask your phone to sign in as \(name).")
            Button("Done", action: close).buttonStyle(TonalButtonStyle())
        }
    }

    private static let install = "curl -fsSL https://farloop.dev/install.sh | sh"

    private static func shortened(_ key: String) -> String {
        key.count > 30 ? "\(key.prefix(16))…\(key.suffix(8))" : key
    }

    // MARK: If it fails

    private func failed(_ message: String, asked: Bool) -> some View {
        VStack(spacing: 18) {
            LoopTrack(stage: .ended, from: asked ? .out : nil, left: ("This Mac", ""), right: (phone ?? "Your phone", ""))
            Text(message)
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(Theme.ink)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            Button("Try again") { model.send() }
                .buttonStyle(PrimaryButtonStyle())
                .keyboardShortcut(.defaultAction)
                .padding(.top, 2)
            Button("Close", action: close)
                .buttonStyle(LinkButtonStyle())
                .keyboardShortcut(.cancelAction)
        }
    }
}
