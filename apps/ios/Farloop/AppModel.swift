import SwiftUI
import UIKit
import UserNotifications

/// What a paired computer asked this phone for: a login, or to add a machine.
struct Prompt: Identifiable, Equatable {
    struct DeviceCode: Equatable {
        let userCode: String
        let verificationUrl: String
    }

    /// The attempt, as the engine names it.
    let id: String
    let computer: String
    let cli: String
    /// Where the person will sign in. This is what they check before going on.
    let host: String
    let expires: Date
    /// Set for a device-code login: a code to type on a page, and no redirect to catch.
    let code: DeviceCode?
    /// Set when the computer asks for no login at all, but to add a machine that has no
    /// screen to show a pairing code on: the machine's name. `cli` and `host` are empty then.
    var machine: String?
}

/// How a login ended, in words for the result screen.
struct Ending: Equatable {
    enum Kind {
        case accepted, denied, expired, listenerGone, rejected, failed
    }

    let kind: Kind
    let sentence: String
    var detail = ""

    var title: String {
        switch kind {
        case .accepted: "Signed in."
        case .denied: "Denied."
        case .expired: "Expired."
        case .listenerGone, .rejected, .failed: "Not signed in."
        }
    }

    /// How a question about a machine ended. Its words are the screen's own (see
    /// `MachineView.swift`): only what the computer said about a failure is carried here.
    static func machine(_ kind: Kind, detail: String = "") -> Ending {
        Ending(kind: kind, sentence: "", detail: detail)
    }
}

enum Stage: Equatable {
    /// Waiting for the person: Continue or Deny (or, for a device code, the code is shown;
    /// for a machine, Add or Don't add).
    case asking
    /// Binding the redirect port before the browser opens.
    case opening
    /// The system sign-in browser is on screen.
    case signingIn
    /// The callback is on its way to the computer. For a machine: the person agreed, and
    /// the computer has not said yet that it is done.
    case sending
    case ended(Ending)
}

enum PairingState: Equatable {
    case idle
    /// The code was read and the computer has not answered yet. `slow` after twenty seconds.
    case waiting(computer: String, slow: Bool)
    case failed(String)
    /// `route` is how the computer is reached: "through its tunnel", or the relay's host.
    case paired(computer: String, hosted: Bool, route: String)
}

/// The app's one object: it owns the engine, moves frames between it and the relay
/// sockets, and turns the engine's events into what the screens show.
///
/// It decides nothing about the protocol. Which requests are genuine, which address is a
/// login's callback and what may be sent back are all answered by the engine (`Phone`).
///
/// Used from the main thread.
final class AppModel: ObservableObject {
    static let shared = AppModel()

    @Published private(set) var computers: [Computer] = []
    /// The state of the link to each relay, by the relay's address.
    @Published private(set) var reach: [String: Reach] = [:]
    /// What is asked of the person right now: a sign-in, or a machine to add. One at a
    /// time; the next waits its turn.
    @Published private(set) var prompt: Prompt?
    @Published private(set) var stage = Stage.asking
    /// Shown on the request screen after a try that did not finish.
    @Published private(set) var note: String?
    /// The pairing screens are up (the scanner, or what follows a code).
    @Published private(set) var pairingShown = false
    /// They opened on the field for a pasted code, not on the camera.
    @Published private(set) var pairingByPaste = false
    @Published private(set) var pairing = PairingState.idle
    /// Why the last thing scanned or pasted was not taken. The scanner goes on scanning.
    @Published private(set) var scanNote: String?
    /// Goes up with every `scanNote`, so that a view can tell a repeated one from the last.
    @Published private(set) var scanNotes = 0
    /// The last sign-ins that went through this phone, newest first.
    @Published private(set) var recent = History.load()
    /// Set when the saved pairings could not be read. Nothing is saved while it is.
    @Published private(set) var storageProblem: String?

    private var phone = Phone(saved: nil)
    private let links = RelayLinks()
    private var saved: String?
    private var waiting: [Prompt] = []
    /// Logins whose screen was closed while the callback was on its way: their result
    /// still belongs in the Recent list when it comes.
    private var parted: [Prompt] = []
    /// Machines this phone agreed to add and has not heard back about, by attempt: the
    /// engine's identifier of each. See `settle`.
    private var agreed: [String: String] = [:]
    private var run: SignInRun?
    private var sweeper: Timer?
    private var started = false
    /// Goes up with every pairing started or given up, so that a timer set for one
    /// pairing does nothing to the next.
    private var pairingRun = 0
    /// When the screen that waits for the computer's answer came up, for a pairing and
    /// for a sign-in. The track on it keeps still while the screen arrives, and the
    /// haptic that goes with the track waits as long (`LoopTrack.hold`).
    private var pairingSince = Date.distantPast
    private var outcomeSince = Date.distantPast

    private init() {
        links.onOpen = { [weak self] relay in
            self?.phone.connected(relay: relay)
            self?.flush()
        }
        links.onFrame = { [weak self] relay, frame in self?.received(relay, frame) }
        links.onChange = { [weak self] in self?.updateReach() }
        load()
    }

    // MARK: Engine and storage

    /// Reads the saved state. A Keychain that refuses is not the same as an empty one:
    /// starting as a new phone there would overwrite the pairings on the next save.
    func load() {
        switch Keychain.load() {
        case .value(let text):
            phone = Phone(saved: text)
            saved = text
            storageProblem = nil
        case .nothing:
            phone = Phone(saved: nil)
            saved = nil
            storageProblem = nil
        case .failed(let status):
            let advice = switch status {
            case errSecInteractionNotAllowed: "Unlock the phone, then try again."
            case errSecMissingEntitlement: "This build is not signed, so it has no Keychain. Build it with apps/ios/build.sh or from Xcode."
            default: "Nothing was changed. Try again."
            }
            storageProblem = "Farloop could not read its saved pairings (Keychain error \(status)). \(advice)"
        }
        refresh()
    }

    private func save() {
        guard storageProblem == nil else { return }
        let state = phone.save()
        guard state != saved else { return }
        let status = Keychain.store(state)
        if status == errSecSuccess {
            saved = state
        } else {
            log("could not save to the Keychain: \(status)")
        }
    }

    /// Sends what the engine has queued. Called after every engine call that may queue frames.
    private func flush() {
        for outgoing in phone.takeOutgoing() {
            links.send(outgoing.frame, to: outgoing.relay)
        }
    }

    private func refresh() {
        computers = phone.computers()
        links.keep(storageProblem == nil ? phone.relays() : [])
    }

    private func received(_ relay: String, _ frame: String) {
        let events = phone.received(relay: relay, frame: frame)
        flush()
        events.forEach(handle)
    }

    // MARK: Whether each computer can be reached

    func reach(of computer: Computer) -> Reach {
        reach[computer.relay] ?? .connecting
    }

    private func updateReach() {
        var now: [String: Reach] = [:]
        for computer in computers {
            now[computer.relay] = links.reach(of: computer.relay)
        }
        guard now != reach else { return }
        for computer in computers where now[computer.relay]?.isLasting == true && reach[computer.relay]?.isLasting != true {
            announce("\(computer.name) cannot be reached.")
        }
        reach = now
    }

    // MARK: App life

    /// The app is in front, for whatever reason (opened, or a notification was tapped):
    /// connect, and the engine delivers whatever is waiting at the relay.
    func foreground() {
        links.resume()
        if sweeper == nil {
            sweeper = Timer.scheduledTimer(withTimeInterval: 5, repeats: true) { [weak self] _ in self?.sweep() }
        }
        sweep()
        guard !started else { return }
        started = true
        askForNotifications()
        #if DEBUG
        guard storageProblem == nil else { return }
        if let code = DebugArguments.pairingCode {
            openPairing()
            scanned(code)
        } else if DebugArguments.scanImage != nil || DebugArguments.camera != nil {
            openPairing()
        }
        #endif
    }

    func background() {
        links.pause()
        sweeper?.invalidate()
        sweeper = nil
    }

    // MARK: Pairing

    /// Shows the pairing screens: the scanner, or the field for a pasted code.
    func openPairing(paste: Bool = false) {
        guard storageProblem == nil else { return }
        if case .waiting = pairing {} else { pairing = .idle }
        scanNote = nil
        pairingByPaste = paste
        pairingShown = true
    }

    /// Closes the pairing screens. A pairing the computer has not answered is given up.
    func closePairing() {
        cancelPairing()
        let paired = if case .paired = pairing { true } else { false }
        pairing = .idle
        scanNote = nil
        pairingShown = false
        if paired { askForNotifications() }
    }

    /// The one way a pairing code comes in: from the camera, from the paste field, and
    /// in debug builds from an image file or a launch argument. The code is a one-time
    /// secret: it goes to the engine and is kept nowhere here.
    func scanned(_ text: String) {
        guard storageProblem == nil, pairing == .idle else { return }
        do {
            let computer = try phone.beginPairing(code: text.trimmingCharacters(in: .whitespacesAndNewlines), phoneName: UIDevice.current.name)
            scanNote = nil
            pairingRun += 1
            let run = pairingRun
            pairing = .waiting(computer: computer, slow: false)
            pairingSince = Date()
            links.keep(phone.relays())
            flush()
            DispatchQueue.main.asyncAfter(deadline: .now() + 20) { [weak self] in
                guard let self, self.pairingRun == run, case .waiting = self.pairing else { return }
                self.pairing = .waiting(computer: computer, slow: true)
                self.announce("Still waiting for \(computer).")
            }
            // The code works for two minutes. After that no answer can come.
            DispatchQueue.main.asyncAfter(deadline: .now() + 120) { [weak self] in
                guard let self, self.pairingRun == run, case .waiting = self.pairing else { return }
                self.giveUpPairing()
                self.pairing = .failed("\(computer) did not answer before the code ran out. Show a new code on the computer and scan it.")
            }
        } catch {
            // The engine says why. Its reason for something that is no pairing code at
            // all gets the one sentence every Farloop app uses for it.
            let reason = Self.reason(error)
            let note = reason.contains("not a Farloop pairing code") ? "That is not a Farloop pairing code." : Self.sentence(reason)
            // The camera reports a code it keeps seeing every two seconds. Said aloud once.
            if note != scanNote { announce(note) }
            scanNote = note
            scanNotes += 1
        }
    }

    func clearScanNote() {
        scanNote = nil
    }

    /// Gives up a pairing the computer has not answered.
    func cancelPairing() {
        guard case .waiting = pairing else { return }
        giveUpPairing()
        pairing = .idle
    }

    private func giveUpPairing() {
        pairingRun += 1
        phone.cancelPairing()
        flush()
        links.keep(phone.relays())
    }

    /// Back to the scanner after a pairing that did not work.
    func resetPairing() {
        if case .waiting = pairing { return }
        pairing = .idle
        scanNote = nil
    }

    func forget(_ computer: Computer) {
        phone.forget(computerId: computer.id)
        flush()
        save()
        refresh()
    }

    // MARK: Push

    /// Asked once a computer that can send a push is paired. The push only wakes the
    /// person; it carries nothing. A computer reached through its own tunnel has no relay
    /// with push credentials, so for those alone there is nothing to ask for.
    private func askForNotifications() {
        guard computers.contains(where: { !$0.hosted }) else { return }
        #if DEBUG
        // A run nobody touches has nobody to answer the system's alert, which would cover the app.
        if DebugArguments.autoApprove { return }
        #endif
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in
            DispatchQueue.main.async { UIApplication.shared.registerForRemoteNotifications() }
        }
    }

    func pushToken(_ token: Data) {
        guard storageProblem == nil else { return }
        #if DEBUG
        let sandbox = true
        #else
        let sandbox = false
        #endif
        phone.setPush(platform: "apns", deviceToken: token.map { String(format: "%02x", $0) }.joined(), sandbox: sandbox)
        flush()
        save()
    }

    // MARK: Events

    private func handle(_ event: PhoneEvent) {
        switch event {
        case .paired(let computer):
            log("paired")
            save()
            refresh()
            pairingRun += 1
            // Pairing again with a computer this phone knows replaces its entry, and
            // either way the engine puts the new pairing last.
            pairing = .paired(computer: computer, hosted: computers.last?.hosted ?? false, route: computers.last?.route ?? "")
            // The haptic comes with the point lighting up at this phone's end: once the
            // way out has been drawn.
            let wait = UIAccessibility.isReduceMotionEnabled ? 0 : LoopTrack.hold(since: pairingSince) + LoopTrack.joining
            DispatchQueue.main.asyncAfter(deadline: .now() + wait) {
                UINotificationFeedbackGenerator().notificationOccurred(.success)
            }
            announce("Paired with \(computer).")

        case .pairingFailed(let reason):
            pairingRun += 1
            pairing = .failed(Self.sentence(reason))
            links.keep(phone.relays())

        case .request(let attempt, let computer, let signInHost, let cli, let expiresInSeconds):
            log("request to sign in at \(signInHost)")
            offer(Prompt(id: attempt, computer: computer, cli: cli, host: signInHost, expires: Date().addingTimeInterval(TimeInterval(expiresInSeconds)), code: nil))

        case .code(let attempt, let computer, let host, let userCode, let verificationUrl, let cli, let expiresInSeconds):
            log("device code for \(host)")
            let code = Prompt.DeviceCode(userCode: userCode, verificationUrl: verificationUrl)
            offer(Prompt(id: attempt, computer: computer, cli: cli, host: host, expires: Date().addingTimeInterval(TimeInterval(expiresInSeconds)), code: code))

        case .refused(let attempt, let reason, let isFinal):
            guard let prompt, prompt.id == attempt else { return }
            log("refused by the computer: \(reason)")
            closeRun()
            if isFinal {
                end(Ending(kind: .failed, sentence: "\(prompt.computer) did not pass the sign-in on to the command.", detail: Self.sentence(reason)))
            } else {
                stage = .asking
                note = "\(prompt.computer) did not accept that sign-in: \(reason). You can try again."
            }

        case .introduction(let attempt, let computer, let name, let expiresInSeconds):
            log("asked to add a machine")
            // Shown and queued like a sign-in request. Being asked adds nothing: only
            // `addMachine`, from the person's tap, does.
            offer(Prompt(id: attempt, computer: computer, cli: "", host: "", expires: Date().addingTimeInterval(TimeInterval(expiresInSeconds)), code: nil, machine: name))

        case .outcome(let attempt, let result, let detail):
            log("outcome: \(result)")
            settle(attempt, result)
            guard let prompt, prompt.id == attempt else {
                waiting.removeAll { $0.id == attempt }
                if let index = parted.firstIndex(where: { $0.id == attempt }) {
                    remember(parted.remove(at: index), Self.ending(result, detail: detail, computer: "").kind)
                }
                return
            }
            closeRun()
            if prompt.machine != nil {
                // `sending` is where `addMachine` leaves it: this phone agreed.
                end(Self.machineEnding(result, detail: detail, agreed: stage == .sending))
                return
            }
            // What this phone already said about how it ended stays: the computer's
            // "denied" that follows a denial made here would only say less.
            end(Self.ending(result, detail: detail, computer: prompt.computer))
        }
    }

    /// How a question about a machine ended. "Added." takes both: the person agreed on
    /// this phone, and the computer says it is done. A computer that says "accepted" for
    /// a machine nobody agreed to here has added nothing, and its word for it is not shown.
    private static func machineEnding(_ result: Outcome, detail: String, agreed: Bool) -> Ending {
        switch result {
        case .accepted: .machine(agreed ? .accepted : .failed)
        case .expired: .machine(.expired)
        case .listenerGone: .machine(.listenerGone)
        case .denied, .rejected, .failed: .machine(.failed, detail: sentence(detail))
        }
    }

    /// The computer's last word on a machine this phone agreed to add.
    ///
    /// The engine adds the machine when the person agrees, before the computer has made
    /// its setup key. When the computer then says anything but "accepted" (the question
    /// had just run out or been taken back there, or no key could be made), no key for
    /// the machine exists and none will: it is taken off this phone again, so that the
    /// list never holds a machine the result screen says was not added.
    private func settle(_ attempt: String, _ result: Outcome) {
        guard let id = agreed.removeValue(forKey: attempt) else { return }
        if case .accepted = result { return }
        phone.forget(computerId: id)
        flush()
        save()
        refresh()
    }

    private static func ending(_ result: Outcome, detail: String, computer: String) -> Ending {
        switch result {
        case .accepted:
            Ending(kind: .accepted, sentence: "The command on \(computer) took the sign-in.")
        case .denied:
            Ending(kind: .denied, sentence: "The sign-in request was denied.")
        case .expired:
            Ending(kind: .expired, sentence: "The sign-in request expired before anyone signed in.")
        case .listenerGone:
            Ending(kind: .listenerGone, sentence: "The command stopped waiting. It may have finished on the computer.")
        case .rejected:
            Ending(kind: .rejected, sentence: "The command on \(computer) answered the sign-in with an error.", detail: sentence(detail))
        case .failed:
            Ending(kind: .failed, sentence: "The sign-in did not go through.", detail: sentence(detail))
        }
    }

    // MARK: Prompts

    private func offer(_ new: Prompt) {
        guard prompt?.id != new.id, !waiting.contains(where: { $0.id == new.id }) else { return }
        if prompt == nil {
            show(new)
        } else {
            waiting.append(new)
        }
    }

    private func show(_ new: Prompt) {
        prompt = new
        stage = .asking
        note = nil
        #if DEBUG
        // A sign-in only. Nothing but the person's tap adds a machine, in any build.
        if DebugArguments.autoApprove, new.code == nil, new.machine == nil {
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in
                guard let self, self.prompt?.id == new.id, self.stage == .asking else { return }
                self.signIn()
            }
        }
        #endif
    }

    /// The login on screen is over: show how, keep it for the Recent list, and let the
    /// person feel it. Does nothing the second time.
    private func end(_ ending: Ending) {
        guard let prompt else { return }
        if case .ended = stage { return }
        // The screen for the result is up already when the callback was on its way.
        // Otherwise it comes up now.
        if stage != .sending { outcomeSince = Date() }
        stage = .ended(ending)
        note = nil
        // The Recent list is for sign-ins. A machine that was added is in the list of computers.
        if prompt.machine == nil { remember(prompt, ending.kind) }
        guard ending.kind == .accepted else {
            UINotificationFeedbackGenerator().notificationOccurred(ending.kind == .denied ? .warning : .error)
            return
        }
        // The success haptic comes with the check: once the way back has been drawn.
        let wait = UIAccessibility.isReduceMotionEnabled ? 0 : LoopTrack.hold(since: outcomeSince) + LoopTrack.closing
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) {
            UINotificationFeedbackGenerator().notificationOccurred(.success)
        }
    }

    /// The person is done with the result screen (or closed the one that waits for the result).
    func dismiss() {
        closeRun()
        if let prompt, stage == .sending, prompt.machine == nil {
            parted.append(prompt)
            parted.removeFirst(max(0, parted.count - 8))
        }
        prompt = nil
        sweep()
        if !waiting.isEmpty { show(waiting.removeFirst()) }
    }

    /// A request nobody answered in time is over, connected or not.
    private func sweep() {
        let now = Date()
        waiting.removeAll { $0.expires <= now }
        parted.removeAll { $0.expires.addingTimeInterval(600) <= now }
        if let prompt, prompt.expires <= now, stage == .asking {
            end(prompt.machine == nil ? Ending(kind: .expired, sentence: "The sign-in request expired before anyone signed in.") : .machine(.expired))
        }
    }

    // MARK: The Recent list

    private func remember(_ prompt: Prompt, _ kind: Ending.Kind) {
        let result: PastSignIn.Result = switch kind {
        case .accepted: .signedIn
        case .denied: .denied
        case .expired: .expired
        case .listenerGone: .stopped
        case .rejected: .rejected
        case .failed: .failed
        }
        // Only the command's name is kept, as in the computer's own journal: what follows
        // it on the command line is shown while the request is open and stored nowhere.
        recent.insert(PastSignIn(host: prompt.host, command: prompt.command, computer: prompt.computer, result: result, time: Date()), at: 0)
        recent = Array(recent.prefix(History.kept))
        History.store(recent)
    }

    func clearRecent() {
        recent = []
        History.store(recent)
    }

    // MARK: What the person taps

    /// Starts the sign-in. Only the person's tap on Continue to sign in leads here (and
    /// the DEBUG `-autoApprove` launch argument).
    func signIn() {
        guard let prompt, prompt.code == nil, prompt.machine == nil, stage == .asking else { return }
        guard let signIn = phone.signIn(attempt: prompt.id) else {
            end(Ending(kind: .failed, sentence: "This sign-in request is no longer open."))
            return
        }
        note = nil
        stage = .opening

        let attempt = prompt.id
        let phone = self.phone
        // The address a request to the listener stands for: the redirect's own host and
        // port, as the engine read them, and the request target as the browser sent it.
        let origin = "http://\(signIn.redirectHost):\(signIn.redirectPort)"
        var ephemeral = false
        #if DEBUG
        ephemeral = DebugArguments.privateSession
        #endif

        let run = SignInRun(authorizeUrl: signIn.authorizeUrl, port: signIn.redirectPort, ephemeral: ephemeral) { target in
            phone.callbackProblem(attempt: attempt, url: origin + target) == nil
        }
        run.onOpened = { [weak self, weak run] in
            guard let self, self.run === run, self.stage == .opening else { return }
            self.stage = .signingIn
        }
        run.onCaptured = { [weak self, weak run] target in
            guard let self, self.run === run else { return }
            self.send(callback: origin + target, attempt: attempt)
        }
        run.onEnded = { [weak self, weak run] ending in
            guard let self, self.run === run else { return }
            self.run = nil
            self.ended(ending, attempt: attempt)
        }
        self.run = run
        run.start()
    }

    private func send(callback url: String, attempt: String) {
        do {
            // The engine checks the address once more before it leaves the phone.
            try phone.sendCallback(attempt: attempt, url: url)
            flush()
            stage = .sending
            outcomeSince = Date()
            log("callback sent")
        } catch {
            end(Ending(kind: .failed, sentence: "The sign-in could not be sent to the computer.", detail: Self.sentence(Self.reason(error))))
        }
    }

    private func ended(_ ending: SignInRun.Ending, attempt: String) {
        switch ending {
        case .closed(let reason):
            // With a callback sent, the computer's answer decides what is shown next.
            guard stage == .opening || stage == .signingIn else { return }
            stage = .asking
            note = reason
        case .notOpened(let why):
            guard stage == .opening || stage == .signingIn else { return }
            stage = .asking
            note = why
        case .portUnavailable(let why):
            // Without the port there is no way to catch the redirect, so the computer is told no.
            try? phone.deny(attempt: attempt)
            flush()
            end(Ending(kind: .failed, sentence: "Farloop could not listen for the sign-in on this phone, so it was denied.", detail: why))
        }
    }

    func deny() {
        guard let prompt else { return }
        closeRun()
        do {
            try phone.deny(attempt: prompt.id)
            flush()
            end(Ending(kind: .denied, sentence: "You denied this sign-in request."))
        } catch {
            end(Ending(kind: .failed, sentence: "This sign-in request is no longer open.", detail: Self.sentence(Self.reason(error))))
        }
    }

    private func closeRun() {
        run?.cancel()
        run = nil
    }

    /// Adds the machine a computer asked for. Only the person's tap on Add leads here:
    /// no launch argument does, in any build.
    func addMachine() {
        guard storageProblem == nil, let prompt, prompt.machine != nil, stage == .asking else { return }
        do {
            let name = try phone.acceptIntroduction(attempt: prompt.id)
            // The machine is one of this phone's computers from now on, exactly as after
            // a pairing. It is stored first, and only then does the computer hear the
            // yes: the setup key it prints is for a machine this phone still knows
            // after a restart.
            save()
            flush()
            refresh()
            // The engine puts what it adds last.
            if let added = computers.last, added.name == name, added.addedBy == prompt.computer {
                agreed[prompt.id] = added.id
            }
            stage = .sending
            outcomeSince = Date()
            log("agreed to add a machine")
        } catch {
            // The engine has already told the computer no, where there was anything to tell.
            flush()
            end(.machine(.failed, detail: Self.sentence(Self.reason(error))))
        }
    }

    /// Says no to the machine and closes the question at once. The computer's "denied"
    /// that follows finds no screen to change.
    func declineMachine() {
        guard let prompt, prompt.machine != nil, stage == .asking else { return }
        try? phone.deny(attempt: prompt.id)
        flush()
        dismiss()
    }

    // MARK: Small things

    /// The engine's reasons are lowercase fragments; on their own they read as a sentence.
    private static func sentence(_ text: String) -> String {
        guard !text.isEmpty else { return "" }
        return text.prefix(1).uppercased() + text.dropFirst() + (text.hasSuffix(".") ? "" : ".")
    }

    private static func reason(_ error: Error) -> String {
        if let error = error as? PhoneError, case .Refused(let reason) = error { return reason }
        return error.localizedDescription
    }

    /// Says a change of state to someone using VoiceOver. Nobody else notices.
    private func announce(_ text: String) {
        guard UIAccessibility.isVoiceOverRunning else { return }
        UIAccessibility.post(notification: .announcement, argument: text)
    }

    /// For the Xcode console in debug builds: event names, hosts and outcomes. Never a
    /// URL, a code or a `state`.
    private func log(_ text: String) {
        #if DEBUG
        print("farloop: \(text)")
        #endif
    }
}

#if DEBUG
/// Launch arguments for driving a debug build without touching it. See the README.
enum DebugArguments {
    private static func value(after name: String) -> String? {
        let arguments = ProcessInfo.processInfo.arguments
        guard let index = arguments.firstIndex(of: name), index + 1 < arguments.count else { return nil }
        return arguments[index + 1]
    }

    /// `-pairingCode <text>`: pair at launch with this code.
    static var pairingCode: String? { value(after: "-pairingCode") }
    /// `-scanImage <path>`: open the scanner at launch with this picture standing in for
    /// the camera. A QR code in it is read and handed on exactly as the camera's are.
    static var scanImage: String? { value(after: "-scanImage") }
    /// `-scanDelay <seconds>`: how long the picture is looked at before its code is read.
    static var scanDelay: TimeInterval { value(after: "-scanDelay").flatMap(TimeInterval.init) ?? 1 }
    /// `-camera refused`: open the scanner at launch as if the camera had been refused.
    static var camera: String? { value(after: "-camera") }
    /// `-autoApprove YES`: tap Continue to sign in when a request arrives.
    static var autoApprove: Bool { value(after: "-autoApprove") == "YES" }
    /// `-privateSession YES`: an ephemeral browser session, which iOS opens without its
    /// "wants to use … to sign in" alert. Nobody is there to tap it in an unattended run.
    static var privateSession: Bool { value(after: "-privateSession") == "YES" }
}
#endif
