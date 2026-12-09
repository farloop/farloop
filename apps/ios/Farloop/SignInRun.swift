import AuthenticationServices
import UIKit

/// One sign-in on this phone: the loopback listener is up for exactly as long as the
/// system sign-in sheet is on screen, and both go away together.
///
/// Farloop only opens the page and catches the redirect. The page lives in the system's
/// own auth browser (`ASWebAuthenticationSession`), where the app can neither read nor
/// touch it. The authorize URL is handed to that session and kept nowhere else.
///
/// Used from the main thread.
final class SignInRun: NSObject, ASWebAuthenticationPresentationContextProviding {
    enum Ending {
        /// The sheet is gone. `reason` is set when it went before any callback was caught.
        case closed(reason: String?)
        /// The redirect port could not be bound on this phone.
        case portUnavailable(String)
        /// The system would not show the sign-in page.
        case notOpened(String)
    }

    /// Where the sheet is sent once the callback is caught, which closes it.
    static let scheme = "farloop"

    /// The sheet is on screen and the listener is up.
    var onOpened: (() -> Void)?
    /// The login's callback arrived; this is its request target (`/path?query`).
    var onCaptured: ((String) -> Void)?
    /// Called once, unless `cancel()` ended the run.
    var onEnded: ((Ending) -> Void)?

    /// Dropped as soon as the system session has it.
    private var authorizeUrl: String?
    private let port: UInt16
    private let ephemeral: Bool
    private let isCallback: (String) -> Bool

    private var capture: LoopbackCapture?
    private var session: ASWebAuthenticationSession?
    private var background = UIBackgroundTaskIdentifier.invalid
    private var captured = false
    private var ended = false
    private var revivals = 0

    /// - Parameter isCallback: the engine's answer for a request target, asked on the listener's queue.
    init(authorizeUrl: String, port: UInt16, ephemeral: Bool, isCallback: @escaping (String) -> Bool) {
        self.authorizeUrl = authorizeUrl
        self.port = port
        self.ephemeral = ephemeral
        self.isCallback = isCallback
    }

    func start() {
        // The engine has already checked this URL character by character. If Foundation
        // would have to rewrite it to accept it, it is refused instead.
        let address = authorizeUrl ?? ""
        authorizeUrl = nil
        guard let url = URL(string: address, encodingInvalidCharacters: false), url.scheme == "https" else {
            return end(.notOpened("The sign-in address is not one this phone can open."))
        }
        // Switching to an authenticator app for a moment must not freeze the listener.
        background = UIApplication.shared.beginBackgroundTask(withName: "Farloop sign-in") { [weak self] in self?.releaseBackground() }
        listen { [weak self] problem in
            guard let self, !self.ended else { return }
            if let problem { return self.end(.portUnavailable(problem)) }
            self.open(url)
        }
    }

    /// Closes the sheet and stops listening, without reporting an ending.
    func cancel() {
        guard !ended else { return }
        ended = true
        tearDown(closeSheet: true)
    }

    // MARK: Listener

    private func listen(_ done: @escaping (String?) -> Void) {
        let capture = LoopbackCapture(
            port: port,
            redirectTo: "\(Self.scheme)://done",
            isCallback: isCallback,
            onCallback: { [weak self] target in DispatchQueue.main.async { self?.caught(target) } },
            onLost: { [weak self] in DispatchQueue.main.async { self?.revive() } }
        )
        self.capture = capture
        capture.start { problem in DispatchQueue.main.async { done(problem) } }
    }

    /// iOS can take a listening socket away while the app is in the background (the person
    /// went to their authenticator app). The sheet is still open, so listen again.
    private func revive() {
        guard !ended, !captured, session != nil, revivals < 3 else { return }
        revivals += 1
        capture?.stop()
        listen { [weak self] problem in
            guard let self, !self.ended, let problem else { return }
            self.session?.cancel()
            self.end(.portUnavailable(problem))
        }
    }

    private func caught(_ target: String) {
        guard !ended, !captured else { return }
        captured = true
        onCaptured?(target)
        // The 302 to farloop://done closes the sheet by itself. If the page was not a plain
        // navigation and it has not, close it. `cancel()` does not always report back.
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.5) { [weak self] in
            guard let self, !self.ended else { return }
            self.session?.cancel()
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [weak self] in self?.end(.closed(reason: nil)) }
        }
    }

    // MARK: Sheet

    private func open(_ url: URL) {
        let session = ASWebAuthenticationSession(url: url, callback: .customScheme(Self.scheme)) { [weak self] _, error in
            // The address the sheet ended on is deliberately not looked at: only a request
            // that reached the listener and passed the engine's check counts.
            DispatchQueue.main.async { self?.sheetClosed(error) }
        }
        session.presentationContextProvider = self
        session.prefersEphemeralWebBrowserSession = ephemeral
        self.session = session
        guard session.start() else { return end(.notOpened("The system did not show the sign-in page.")) }
        onOpened?()
    }

    private func sheetClosed(_ error: Error?) {
        guard !ended else { return }
        if captured { return end(.closed(reason: nil)) }
        if let error = error as? ASWebAuthenticationSessionError, error.code != .canceledLogin {
            return end(.notOpened(error.localizedDescription))
        }
        end(.closed(reason: error == nil ? "The sign-in page closed before it finished." : "You closed the sign-in page before it finished."))
    }

    private func end(_ ending: Ending) {
        guard !ended else { return }
        ended = true
        tearDown(closeSheet: false)
        onEnded?(ending)
    }

    private func tearDown(closeSheet: Bool) {
        capture?.stop()
        capture = nil
        if closeSheet { session?.cancel() }
        session = nil
        releaseBackground()
    }

    private func releaseBackground() {
        guard background != .invalid else { return }
        UIApplication.shared.endBackgroundTask(background)
        background = .invalid
    }

    // MARK: ASWebAuthenticationPresentationContextProviding

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let active = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        return active?.windows.first { $0.isKeyWindow } ?? active?.windows.first ?? ASPresentationAnchor()
    }
}
