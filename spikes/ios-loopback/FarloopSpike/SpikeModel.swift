import AuthenticationServices
import SwiftUI

/// Runs one sign-in: loopback listener up, system auth sheet open, capture, sheet closed.
final class SpikeModel: NSObject, ObservableObject, ASWebAuthenticationPresentationContextProviding {
    struct Target {
        let host: String
        let port: UInt16
        let path: String
    }

    static let scheme = "farloopspike"

    @Published var urlText = ""
    @Published var privateSession = false
    @Published var finishWithScheme = true
    @Published var log: [String] = []
    @Published var captured: String?
    @Published var running = false

    private var capture: LoopbackCapture?
    private var session: ASWebAuthenticationSession?
    private var startedAt = Date()
    private var sessionEnded = true
    private var autotest = false
    private var onlyFamily: String?

    // MARK: Entry points

    /// Where the authorize URL says the browser will end up, if that is a loopback address.
    static func target(in authorize: URL) -> Target? {
        guard let items = URLComponents(url: authorize, resolvingAgainstBaseURL: false)?.queryItems,
              let raw = items.first(where: { $0.name == "redirect_uri" })?.value,
              let redirect = URLComponents(string: raw),
              redirect.scheme == "http",
              let host = redirect.host,
              ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host.lowercased()),
              let port = redirect.port.flatMap(UInt16.init(exactly:))
        else { return nil }
        return Target(host: host, port: port, path: redirect.path.isEmpty ? "/" : redirect.path)
    }

    func startFromText() {
        let text = urlText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let url = URL(string: text), url.scheme == "https" else {
            return reset(with: "That is not an https URL.")
        }
        guard let target = Self.target(in: url) else {
            return reset(with: "No http://localhost (or 127.0.0.1) redirect_uri in that URL, so there is nothing to capture.")
        }
        start(url: url, target: target)
    }

    /// No account needed: a public redirector plays the identity provider and bounces the
    /// sheet from an https page to http://localhost:PORT/callback, like a real login does.
    func selfTest() {
        let port = UInt16.random(in: 49152...60999)
        let final = "http://localhost:\(port)/callback?code=SELFTEST&state=\(UUID().uuidString)"
        let unreserved = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-._~"))
        let encoded = final.addingPercentEncoding(withAllowedCharacters: unreserved)!
        start(url: URL(string: "https://postman-echo.com/redirect-to?url=\(encoded)")!,
              target: Target(host: "localhost", port: port, path: "/callback"))
    }

    // MARK: One run

    private func reset(with message: String) {
        log = []
        captured = nil
        startedAt = Date()
        note(message)
    }

    private func start(url: URL, target: Target) {
        reset(with: "expecting \(url.host ?? "?") to end on http://\(target.host):\(target.port)\(target.path)")
        running = true
        sessionEnded = false

        let capture = LoopbackCapture(port: target.port, expectedPath: target.path,
                                      redirectTo: finishWithScheme ? "\(Self.scheme)://done" : nil,
                                      only: onlyFamily)
        capture.onEvent = { [weak self] text in self?.note(text) }
        capture.onHit = { [weak self] hit in DispatchQueue.main.async { self?.handle(hit, target: target) } }
        capture.start()
        self.capture = capture

        let session = ASWebAuthenticationSession(url: url, callback: .customScheme(Self.scheme)) { [weak self] callback, error in
            DispatchQueue.main.async { self?.sessionFinished(callback: callback, error: error) }
        }
        session.presentationContextProvider = self
        session.prefersEphemeralWebBrowserSession = privateSession
        self.session = session
        note(session.start()
             ? "auth sheet requested (\(privateSession ? "private" : "shared with Safari"), finish=\(finishWithScheme ? "302 to custom scheme" : "page + cancel()"))"
             : "auth sheet FAILED to start")
    }

    private func handle(_ hit: LoopbackCapture.Hit, target: Target) {
        guard captured == nil else { return note("extra request ignored: \(hit.method) on \(hit.family)") }
        captured = "http://\(target.host):\(target.port)\(hit.target)"
        let names = URLComponents(string: hit.target)?.queryItems?.map(\.name).joined(separator: ",") ?? ""
        note("CAPTURED over \(hit.family): \(hit.method) \(target.path) params=[\(names)] Host=\(hit.host ?? "-")")

        // The 302 should close the sheet by itself. If it has not, close it and say so.
        DispatchQueue.main.asyncAfter(deadline: .now() + (finishWithScheme ? 2.5 : 0.7)) { [weak self] in
            guard let self, !self.sessionEnded else { return }
            self.note(self.finishWithScheme
                      ? "the custom-scheme redirect did NOT close the sheet; calling cancel()"
                      : "calling cancel() to close the sheet")
            self.session?.cancel()
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [weak self] in
                guard let self, !self.sessionEnded else { return }
                self.note("cancel() did not report back; finishing anyway")
                self.finish()
            }
        }
    }

    private func sessionFinished(callback: URL?, error: Error?) {
        guard !sessionEnded else { return }
        if let callback {
            note("sheet closed itself on the \(callback.scheme ?? "?"):// redirect")
        } else if let error = error as? ASWebAuthenticationSessionError, error.code == .canceledLogin {
            note(captured == nil ? "sheet cancelled before anything was captured" : "sheet closed by cancel()")
        } else {
            note("sheet ended: \(error?.localizedDescription ?? "no reason given")")
        }
        finish()
    }

    private func finish() {
        sessionEnded = true
        capture?.stop()
        capture = nil
        session = nil
        running = false
        note(captured == nil ? "RESULT: nothing captured" : "RESULT: captured the localhost redirect")
        if autotest {
            print("SPIKE-RESULT \(captured == nil ? "nothing" : "captured")")
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { exit(self.captured == nil ? 1 : 0) }
        }
    }

    // MARK: Log

    func note(_ text: String) {
        DispatchQueue.main.async {
            let line = String(format: "%5.1fs  %@", Date().timeIntervalSince(self.startedAt), text)
            self.log.append(line)
            print("SPIKE \(line)")
        }
    }

    // MARK: Unattended run (simulator)

    /// `-autotest` runs the self-test and exits. A private session is used there because
    /// it skips the consent alert nobody is around to tap. `-cancel` tests the other finish;
    /// `-v4only` / `-v6only` bind a single loopback family.
    func runAutotestIfRequested() {
        let arguments = ProcessInfo.processInfo.arguments
        guard arguments.contains("-autotest"), !autotest else { return }
        autotest = true
        setvbuf(stdout, nil, _IONBF, 0)
        privateSession = true
        finishWithScheme = !arguments.contains("-cancel")
        onlyFamily = arguments.contains("-v4only") ? "IPv4" : arguments.contains("-v6only") ? "IPv6" : nil
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { self.selfTest() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 45) {
            print("SPIKE-RESULT timeout")
            exit(2)
        }
    }

    // MARK: ASWebAuthenticationPresentationContextProviding

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.flatMap(\.windows).first { $0.isKeyWindow } ?? ASPresentationAnchor()
    }
}
