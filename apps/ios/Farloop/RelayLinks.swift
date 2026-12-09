import Foundation

/// Whether a computer can be reached: the state of the WebSocket to its relay.
enum Reach: Equatable {
    case connected
    case connecting
    /// Tries have failed. `lasting` once it has been down for about ten seconds, which
    /// is when the home screen says what to do about it.
    case unreachable(lasting: Bool)

    var isLasting: Bool { self == .unreachable(lasting: true) }
}

/// One WebSocket per relay. It moves text frames and understands none of them: what to
/// send and what a received frame means is the engine's business.
///
/// Everything here runs on the main thread (the URLSession delegate queue is the main queue).
final class RelayLinks: NSObject, URLSessionWebSocketDelegate {
    enum Status: Equatable {
        /// No computer is paired, so there is no relay to talk to.
        case none
        case connected
        case connecting
        /// The last try failed; another one is scheduled.
        case retrying
    }

    /// A socket to this relay just opened. The owner tells the engine and sends what it queues.
    var onOpen: ((String) -> Void)?
    /// A text frame arrived from this relay.
    var onFrame: ((String, String) -> Void)?
    var onChange: (() -> Void)?

    private final class Link {
        let relay: String
        var task: URLSessionWebSocketTask?
        var open = false
        var failures = 0
        /// Since when this link has been down while the app was in front. Nil while it is
        /// up, and while the app is in the background, where no link is expected to be.
        var downSince: Date?
        var retry: DispatchWorkItem?
        /// Frames queued while the socket was down, sent once it is up again. They are
        /// sealed envelopes and relay commands, in memory only.
        var held: [String] = []

        init(relay: String) {
            self.relay = relay
        }
    }

    private static let heldLimit = 64
    /// How long a link is down before that is worth telling the person about.
    private static let lasting: TimeInterval = 10
    private var links: [String: Link] = [:]
    private var foreground = false
    private var keepAlive: Timer?
    /// While a link's `onOpen` runs: the frames sent in it, so held copies are not sent twice.
    private var justSent: Set<String>?

    private lazy var session: URLSession = {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.timeoutIntervalForRequest = 60
        configuration.httpCookieStorage = nil
        configuration.urlCache = nil
        return URLSession(configuration: configuration, delegate: self, delegateQueue: .main)
    }()

    var status: Status {
        if links.isEmpty { return .none }
        if links.values.allSatisfy(\.open) { return .connected }
        if links.values.contains(where: { $0.retry != nil }) { return .retrying }
        return .connecting
    }

    /// The state of the link to one relay, for the computers reached through it.
    func reach(of relay: String) -> Reach {
        guard let link = links[relay] else { return .connecting }
        if link.open { return .connected }
        if let since = link.downSince, Date().timeIntervalSince(since) >= Self.lasting { return .unreachable(lasting: true) }
        // One dropped socket is not news: the first try again usually works.
        return link.failures >= 2 ? .unreachable(lasting: false) : .connecting
    }

    // MARK: What the owner asks for

    /// Holds a socket to exactly these relays. Sockets to others are closed, a moment
    /// later so that the goodbyes just sent on them (after forgetting a computer) can leave.
    func keep(_ relays: [String]) {
        for (relay, link) in links where !relays.contains(relay) {
            links[relay] = nil
            link.retry?.cancel()
            link.retry = nil
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { [weak self] in self?.close(link) }
        }
        for relay in relays where links[relay] == nil {
            let link = Link(relay: relay)
            links[relay] = link
            if foreground { down(link) }
            connect(link)
        }
        onChange?()
    }

    /// The app came to the foreground: connect now, whatever the backoff said.
    func resume() {
        foreground = true
        keepAlive?.invalidate()
        keepAlive = Timer.scheduledTimer(withTimeInterval: 20, repeats: true) { [weak self] _ in self?.ping() }
        for link in links.values where link.task == nil {
            link.failures = 0
            down(link)
            connect(link)
        }
        ping()
        onChange?()
    }

    /// The app left the foreground: iOS is about to freeze the sockets, so close them cleanly.
    func pause() {
        foreground = false
        keepAlive?.invalidate()
        keepAlive = nil
        links.values.forEach(close)
        links.values.forEach { $0.downSince = nil }
        onChange?()
    }

    /// Sends a frame to a relay, or holds it until the socket to that relay is up.
    func send(_ frame: String, to relay: String) {
        guard let link = links[relay] else { return }
        guard link.open, let task = link.task else {
            if !link.held.contains(frame) {
                link.held.append(frame)
                link.held.removeFirst(max(0, link.held.count - Self.heldLimit))
            }
            return
        }
        justSent?.insert(frame)
        task.send(.string(frame)) { [weak self, weak link, weak task] error in
            guard error != nil else { return }
            DispatchQueue.main.async {
                guard let self, let link, let task else { return }
                self.dropped(link, task)
            }
        }
    }

    // MARK: Connecting

    private func connect(_ link: Link) {
        link.retry?.cancel()
        link.retry = nil
        guard foreground, link.task == nil, let url = URL(string: link.relay) else { return }
        let task = session.webSocketTask(with: url)
        link.task = task
        task.resume()
        listen(link, task)
    }

    private func listen(_ link: Link, _ task: URLSessionWebSocketTask) {
        task.receive { [weak self, weak link] result in
            DispatchQueue.main.async {
                guard let self, let link, link.task === task else { return }
                switch result {
                case .success(.string(let frame)):
                    self.onFrame?(link.relay, frame)
                    self.listen(link, task)
                case .success:
                    self.listen(link, task)
                case .failure:
                    self.dropped(link, task)
                }
            }
        }
    }

    /// Notes that a link is down from now, and looks again once that has lasted.
    private func down(_ link: Link) {
        guard link.downSince == nil else { return }
        link.downSince = Date()
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.lasting + 0.1) { [weak self] in self?.onChange?() }
    }

    private func opened(_ link: Link) {
        link.open = true
        link.failures = 0
        link.downSince = nil
        let held = link.held
        link.held = []
        justSent = []
        onOpen?(link.relay)
        let fresh = justSent ?? []
        justSent = nil
        for frame in held where !fresh.contains(frame) {
            send(frame, to: link.relay)
        }
        onChange?()
    }

    /// The socket ended. Try again after 1, 2, 4… up to 30 seconds, while in the foreground.
    private func dropped(_ link: Link, _ task: URLSessionWebSocketTask) {
        guard link.task === task else { return }
        task.cancel()
        link.task = nil
        link.open = false
        if foreground, links[link.relay] === link {
            down(link)
            link.failures += 1
            let delay = min(30, pow(2, Double(link.failures - 1)))
            let retry = DispatchWorkItem { [weak self, weak link] in
                guard let self, let link else { return }
                link.retry = nil
                self.connect(link)
                self.onChange?()
            }
            link.retry = retry
            DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: retry)
        }
        onChange?()
    }

    private func close(_ link: Link) {
        link.retry?.cancel()
        link.retry = nil
        link.task?.cancel(with: .goingAway, reason: nil)
        link.task = nil
        link.open = false
    }

    /// Keeps idle sockets alive, and finds the dead ones.
    private func ping() {
        for link in links.values where link.open {
            guard let task = link.task else { continue }
            task.sendPing { [weak self, weak link, weak task] error in
                guard error != nil else { return }
                DispatchQueue.main.async {
                    guard let self, let link, let task else { return }
                    self.dropped(link, task)
                }
            }
        }
    }

    private func link(for task: URLSessionTask) -> Link? {
        links.values.first { $0.task === task }
    }

    // MARK: URLSessionWebSocketDelegate

    func urlSession(_ session: URLSession, webSocketTask: URLSessionWebSocketTask, didOpenWithProtocol protocol: String?) {
        guard let link = link(for: webSocketTask) else { return }
        opened(link)
    }

    func urlSession(_ session: URLSession, webSocketTask: URLSessionWebSocketTask, didCloseWith closeCode: URLSessionWebSocketTask.CloseCode, reason: Data?) {
        guard let link = link(for: webSocketTask) else { return }
        dropped(link, webSocketTask)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard let link = link(for: task), let socket = task as? URLSessionWebSocketTask else { return }
        dropped(link, socket)
    }
}
