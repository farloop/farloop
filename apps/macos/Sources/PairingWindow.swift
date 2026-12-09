import AppKit
import CoreImage
import SwiftUI

/// Where pairing stands, for the pairing window to show.
final class PairingModel: ObservableObject {
    enum Stage {
        /// Nothing says yet how the phone should reach this Mac.
        case choosing
        case preparing(String)
        case code(picture: NSImage, host: String, hosted: Bool, shown: Date, lifetime: TimeInterval)
        case paired(phone: String, hosted: Bool)
        case failed(String)
    }

    @Published var stage: Stage = .preparing("Asking for a pairing code…")

    /// Which stage is on screen, whatever it says: the window moves from one to the next
    /// when this changes.
    var stageName: String {
        switch stage {
        case .choosing: return "choosing"
        case .preparing: return "preparing"
        case .code: return "code"
        case .paired: return "paired"
        case .failed: return "failed"
        }
    }
    /// Changes each time a code is asked for, so a late answer for an old one is ignored.
    private var round = 0
    private var hosted = false

    /// Opens the window's first stage: the choice of a way to connect when none is set,
    /// a pairing code otherwise.
    func begin() {
        round += 1
        let current = round
        stage = .preparing("Asking for a pairing code…")
        DispatchQueue.global(qos: .userInitiated).async {
            let status = DaemonStatus(DaemonLink.ask(["op": "status"], timeout: 1))
            DispatchQueue.main.async {
                guard current == self.round else { return }
                guard let status else { return self.stage = .failed("Farloop is not running. Start it from the menu bar icon and try again.") }
                if status.relay == nil && status.tunnel == nil {
                    self.stage = .choosing
                } else {
                    self.ask(tunnel: false)
                }
            }
        }
    }

    /// Asks the daemon for a pairing code. With `tunnel`, pairing is first switched to a
    /// tunnel from this Mac.
    func ask(tunnel: Bool) {
        round += 1
        let current = round
        stage = .preparing(tunnel ? "Opening a tunnel to this Mac…" : "Asking for a pairing code…")
        DispatchQueue.global(qos: .userInitiated).async {
            var ended = false
            // The daemon answers several times: that it is getting ready, the code, and
            // within two minutes how pairing ended.
            DaemonLink.stream(["op": "pair", "tunnel": tunnel], timeout: 130) { event in
                let name = event["event"] as? String
                DispatchQueue.main.async {
                    guard current == self.round else { return }
                    switch name {
                    case "preparing":
                        // The daemon says "this computer". Here it is a Mac.
                        self.stage = .preparing((event["message"] as? String ?? "Getting ready…").replacingOccurrences(of: "this computer", with: "this Mac"))
                    case "pairing_code":
                        guard let picture = (event["code"] as? String).flatMap(Self.qrCode) else { return self.stage = .failed("The pairing code could not be drawn.") }
                        self.hosted = event["hosted"] as? Bool ?? false
                        self.stage = .code(
                            picture: picture, host: DaemonStatus.host(of: event["relay"] as? String ?? ""), hosted: self.hosted, shown: Date(),
                            lifetime: TimeInterval(event["expires_in_seconds"] as? Int ?? 120))
                    case "paired":
                        self.stage = .paired(phone: event["phone"] as? String ?? "the phone", hosted: self.hosted)
                    default:
                        self.stage = .failed(event["message"] as? String ?? "Pairing did not work.")
                    }
                }
                ended = name != "pairing_code" && name != "preparing"
                return !ended
            }
            DispatchQueue.main.async {
                guard current == self.round, !ended else { return }
                self.stage = .failed("Farloop did not answer.")
            }
        }
    }

    /// Sets the relay pairing goes through, then asks for a code.
    func useRelay(_ address: String) {
        round += 1
        let current = round
        stage = .preparing("Asking for a pairing code…")
        DispatchQueue.global(qos: .userInitiated).async {
            let answer = DaemonLink.ask(["op": "set", "relay": address.trimmingCharacters(in: .whitespaces)], timeout: 2)
            DispatchQueue.main.async {
                guard current == self.round else { return }
                if answer?["event"] as? String == "done" {
                    self.ask(tunnel: false)
                } else {
                    self.stage = .failed(answer?["message"] as? String ?? "Farloop did not answer.")
                }
            }
        }
    }

    /// Goes back to the choice of how the phone connects.
    func choose() {
        round += 1
        stage = .choosing
    }

    /// Abandons whatever is on screen: a late answer for it is ignored from now on.
    func abandon() {
        round += 1
        stage = .preparing("")
    }

    /// Draws a QR code without smoothing, so its modules stay sharp at any size.
    static func qrCode(_ text: String) -> NSImage? {
        guard let filter = CIFilter(name: "CIQRCodeGenerator") else { return nil }
        filter.setValue(Data(text.utf8), forKey: "inputMessage")
        filter.setValue("M", forKey: "inputCorrectionLevel")
        guard let small = filter.outputImage else { return nil }
        let scale = (720 / small.extent.width).rounded(.down)
        let large = small.transformed(by: CGAffineTransform(scaleX: scale, y: scale))
        guard let rendered = CIContext().createCGImage(large, from: large.extent) else { return nil }
        return NSImage(cgImage: rendered, size: NSSize(width: 204, height: 204))
    }
}

/// What the pairing window shows.
struct PairingView: View {
    @ObservedObject var model: PairingModel
    var close: () -> Void = {}

    var body: some View {
        VStack(spacing: 0) {
            Brand(name: "Pair a phone", size: 15).padding(.top, 20)
            Spacer(minLength: 14)
            PairingStages(model: model, close: close)
            Spacer(minLength: 14)
        }
        .padding(.horizontal, 30)
        .padding(.bottom, 26)
        .frame(width: 400, height: 600)
        .background(Theme.background)
    }
}

/// Pairing, stage by stage: the choice of a way to connect, the code, how it ended. The
/// pairing window shows this, and so does first run in the main window.
struct PairingStages: View {
    @ObservedObject var model: PairingModel
    /// Inside first run: the words follow that step's, and the last button goes on.
    var firstRun = false
    var close: () -> Void = {}
    @State private var relay = ""
    @State private var wantsRelay = false
    @Environment(\.reducesMotion) private var reduceMotion

    init(model: PairingModel, firstRun: Bool = false, close: @escaping () -> Void = {}) {
        self.model = model
        self.firstRun = firstRun
        self.close = close
    }

    var body: some View {
        // One stage leaves, then the next settles in its place.
        ZStack {
            content
                .id(model.stageName)
                .transition(Motion.stage(still: reduceMotion))
        }
        .animation(Motion.enter, value: model.stageName)
    }

    @ViewBuilder private var content: some View {
        switch model.stage {
        case .choosing: choosing
        case .preparing(let message): preparing(message)
        case .code(let picture, let host, let hosted, let shown, let lifetime): code(picture, host: host, hosted: hosted, shown: shown, lifetime: lifetime)
        case .paired(let phone, let hosted): paired(phone, hosted: hosted)
        case .failed(let message): failed(message)
        }
    }

    private func headline(_ text: String, size: CGFloat = 30) -> some View {
        Text(text).display(size, width: 112).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
    }

    private func note(_ text: String) -> some View {
        Text(text).font(.system(size: 13)).foregroundStyle(Theme.ink2).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
    }

    // MARK: Choosing how the phone connects

    private var choosing: some View {
        VStack(spacing: 12) {
            headline("How should your phone reach this Mac?", size: 22)
            Card(padding: 15, radius: 22) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Through Farloop's relay").font(.system(size: 14.5, weight: .semibold)).foregroundStyle(Theme.ink)
                    Text("Nothing to set up. The relay passes sealed messages between this Mac and your phone, and can read none of them.")
                        .font(.system(size: 12.5))
                        .foregroundStyle(Theme.ink2)
                        .fixedSize(horizontal: false, vertical: true)
                    // An empty address means the default, and switches a tunnel off.
                    Button("Use Farloop's relay") { model.useRelay("") }.buttonStyle(PrimaryButtonStyle())
                }
            }
            Card(padding: 15, radius: 22) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Through a tunnel from this Mac").font(.system(size: 14.5, weight: .semibold)).foregroundStyle(Theme.ink)
                    Text("No relay at all. It needs the free `cloudflared` program, and the phone hears of a request only while Farloop is open on it.")
                        .font(.system(size: 12.5))
                        .foregroundStyle(Theme.ink2)
                        .fixedSize(horizontal: false, vertical: true)
                    Button("Use a tunnel") { model.ask(tunnel: true) }.buttonStyle(TonalButtonStyle(compact: true))
                }
            }
            Card(padding: 15, radius: 22) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Through a relay of your own").font(.system(size: 14.5, weight: .semibold)).foregroundStyle(Theme.ink)
                    if wantsRelay {
                        TextField("wss://relay.example.com/v1", text: $relay)
                            .textFieldStyle(.roundedBorder)
                            .font(.system(size: 12, design: .monospaced))
                            .transition(Motion.block(still: reduceMotion))
                        Button("Use this relay") { model.useRelay(relay) }
                            .buttonStyle(TonalButtonStyle(compact: true))
                            .disabled(relay.trimmingCharacters(in: .whitespaces).isEmpty)
                            .transition(Motion.block(still: reduceMotion))
                    } else {
                        Text("A server you or your team run.").font(.system(size: 12.5)).foregroundStyle(Theme.ink2).transition(.opacity.animation(Motion.leave))
                        Button("Enter its address…") {
                            if reduceMotion { wantsRelay = true } else { withAnimation(Motion.reveal) { wantsRelay = true } }
                        }
                        .buttonStyle(TonalButtonStyle(compact: true))
                        .transition(.opacity.animation(Motion.leave))
                    }
                }
            }
        }
    }

    // MARK: Waiting for the code

    private func preparing(_ message: String) -> some View {
        VStack(spacing: 22) {
            LoopTrack(stage: .pairing, searching: true, left: ("This Mac", ""), right: ("Your phone", ""))
            headline(message, size: 24).swaps(on: message)
            if message.contains("tunnel") { note("This takes about ten seconds.").transition(.opacity) }
        }
        .animation(reduceMotion ? nil : Motion.reveal, value: message)
    }

    // MARK: The code

    private func code(_ picture: NSImage, host: String, hosted: Bool, shown: Date, lifetime: TimeInterval) -> some View {
        VStack(spacing: 18) {
            headline(firstRun ? "Pair your phone." : "Close the first loop.")
            Image(nsImage: picture)
                .interpolation(.none)
                .resizable()
                .frame(width: 204, height: 204)
                .padding(14)
                .background(Color.white)
                .clipShape(RoundedRectangle(cornerRadius: 26, style: .continuous))
                .accessibilityLabel("Pairing code")
            LoopTrack(stage: .pairing, left: ("This Mac", hosted ? host : "through \(host)"), right: ("Your phone", "scan with Farloop"))
            TimelineView(.periodic(from: shown, by: 1)) { moment in
                let left = Int(max(0, lifetime - moment.date.timeIntervalSince(shown)))
                let clock = Text("\(left / 60):\(String(format: "%02d", left % 60))").fontWeight(.semibold).foregroundColor(left < 30 ? Theme.amber : Theme.ink)
                Text("This code works for \(clock)")
                    .font(.system(size: 12.5).monospacedDigit())
                    .foregroundStyle(Theme.ink2)
                    .contentTransition(reduceMotion ? .identity : .numericText(countsDown: true))
                    .animation(reduceMotion ? nil : Motion.swap, value: left)
            }
        }
    }

    // MARK: How it ended

    private func paired(_ phone: String, hosted: Bool) -> some View {
        VStack(spacing: 18) {
            // The first loop closes: out to the phone and back.
            LoopTrack(stage: .idle, from: .pairing, left: ("This Mac", ""), right: (phone, hosted ? "in reach, through a tunnel" : "in reach"))
            if firstRun { headline("Paired with \(phone).") } else { headline("Paired.", size: 44) }
            note("Sign-in requests go to \(phone) when you are away from this Mac.")
            if hosted {
                Notice(fill: Theme.tonal) {
                    Text("The phone reaches this Mac through the tunnel, and hears of a request while Farloop is open on it. After this Mac restarts, the tunnel has a new address: show the phone a new code then.")
                        .font(.system(size: 12))
                        .foregroundStyle(Theme.ink)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Button(firstRun ? "Continue" : "Done", action: close).buttonStyle(PrimaryButtonStyle()).keyboardShortcut(.defaultAction).padding(.top, 4)
        }
    }

    private func failed(_ message: String) -> some View {
        let missing = message.contains("cloudflared is not installed")
        let expired = message.contains("expired")
        return VStack(spacing: 16) {
            LoopTrack(stage: .ended, from: .pairing, left: ("This Mac", ""), right: ("Your phone", ""))
            headline(expired ? "The code expired." : missing ? "cloudflared is not installed." : "Pairing did not work.", size: 26)
            if missing {
                note("The tunnel is opened by Cloudflare's free `cloudflared` program. Install it, then try again:")
                HStack {
                    Text("brew install cloudflared").font(.system(size: 13, design: .monospaced)).foregroundStyle(Theme.ink).textSelection(.enabled)
                    Spacer()
                    Button("Copy") { Clipboard.copy("brew install cloudflared") }
                        .buttonStyle(TonalButtonStyle(compact: true))
                }
                .padding(.leading, 16)
                .padding(.trailing, 8)
                .padding(.vertical, 8)
                .background(Theme.surface)
                .clipShape(Capsule())
            } else if !expired {
                note(message.prefix(1).uppercased() + message.dropFirst() + (message.hasSuffix(".") ? "" : "."))
            }
            Button(expired ? "Show a new code" : "Try again") { model.begin() }.buttonStyle(PrimaryButtonStyle()).padding(.top, 4)
            if !expired {
                Button("Connect another way…") { model.choose() }
                    .buttonStyle(LinkButtonStyle())
            }
        }
    }
}

/// Shows the pairing code as a QR code and says how pairing ended.
///
/// The code holds a one-time secret. It lives in this window only: it is never written
/// to disk, logged or put on the clipboard, and it stops working after two minutes.
final class PairingWindow: NSObject, NSWindowDelegate {
    private var window: NSWindow?
    private let model = PairingModel()

    /// `choosing` opens on the choice of how the phone connects, whatever is set now.
    func show(choosing: Bool = false) {
        if window == nil { build() }
        if choosing { model.choose() } else { model.begin() }
        window?.center()
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    /// The view a picture of the window is taken of, while the window is open. The frame
    /// view draws the title bar buttons too, not only the contents.
    var pictured: NSView? {
        guard let window, window.isVisible else { return nil }
        return window.contentView?.superview ?? window.contentView
    }

    /// Saves a picture of the window. Used only for documentation screenshots.
    func snapshot(to file: URL) {
        guard let view = window?.contentView?.superview ?? window?.contentView else { return }
        Snapshot.save(view, to: file)
    }

    func windowWillClose(_ notification: Notification) {
        // Closing the window abandons the code on screen.
        model.abandon()
    }

    private func build() {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 400, height: 600), styleMask: [.titled, .closable, .fullSizeContentView], backing: .buffered, defer: false)
        window.title = "Pair a phone"
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.isMovableByWindowBackground = true
        window.isReleasedWhenClosed = false
        window.delegate = self
        window.contentView = NSHostingView(rootView: PairingView(model: model) { [weak window] in window?.close() }.modifier(FollowsReduceMotion()))
        self.window = window
    }
}
