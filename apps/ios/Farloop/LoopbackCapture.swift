import Foundation
import Network

/// Listens on the phone's own loopback for the browser's last redirect.
///
/// The CLI's redirect address points at `http://localhost:PORT/...`. On the phone nothing
/// listens there, so the app does, for as long as the sign-in sheet is on screen. Whether
/// a request is the login's callback is the engine's decision (`isCallback`); this class
/// only speaks enough HTTP to read the request line and answer it.
///
/// Nothing a request carries is logged or kept.
final class LoopbackCapture {
    private let port: UInt16
    private let redirectTo: String
    private let isCallback: (String) -> Bool
    private let onCallback: (String) -> Void
    private let onLost: () -> Void

    private let queue = DispatchQueue(label: "dev.farloop.ios.loopback")
    private var listeners: [NWListener] = []
    private var connections: [ObjectIdentifier: NWConnection] = [:]
    private var ready: Set<String> = []
    private var started: ((String?) -> Void)?
    private var captured = false
    private var stopped = false

    /// - Parameters:
    ///   - isCallback: given a request target (`/path?query`), says whether it is this
    ///     login's callback. Called on the capture's own queue.
    ///   - onCallback: called once, with the target of the callback, after which the
    ///     capture has stopped listening.
    ///   - onLost: a listener failed after it had started (iOS took the socket away).
    init(port: UInt16, redirectTo: String, isCallback: @escaping (String) -> Bool, onCallback: @escaping (String) -> Void, onLost: @escaping () -> Void) {
        self.port = port
        self.redirectTo = redirectTo
        self.isCallback = isCallback
        self.onCallback = onCallback
        self.onLost = onLost
    }

    /// Binds the port on both loopback families: the browser picks `::1` or `127.0.0.1`
    /// depending on how the redirect spells the host. `done` gets nil once both are
    /// listening, or the reason one could not (the port is taken, most likely).
    func start(_ done: @escaping (String?) -> Void) {
        queue.async { [weak self] in self?.bind(done) }
    }

    private func bind(_ done: @escaping (String?) -> Void) {
        started = done
        guard let port = NWEndpoint.Port(rawValue: port) else { return report("Port \(self.port) cannot be listened on.") }
        let families: [(String, NWEndpoint.Host)] = [("127.0.0.1", .ipv4(.loopback)), ("::1", .ipv6(.loopback))]
        for (family, host) in families {
            let parameters = NWParameters.tcp
            parameters.allowLocalEndpointReuse = true
            // Binding to the loopback address is what keeps other devices out. Do NOT
            // add `acceptLocalOnly`: with it the listener dropped every connection in testing.
            parameters.requiredLocalEndpoint = .hostPort(host: host, port: port)
            do {
                let listener = try NWListener(using: parameters)
                listener.stateUpdateHandler = { [weak self] state in
                    guard let self, !self.stopped else { return }
                    switch state {
                    case .ready:
                        self.ready.insert(family)
                        if self.ready.count == families.count { self.report(nil) }
                    case .waiting(let error), .failed(let error):
                        if self.started != nil {
                            self.report(self.describe(error, family: family))
                        } else if !self.captured {
                            self.onLost()
                        }
                    default:
                        break
                    }
                }
                listener.newConnectionHandler = { [weak self] connection in
                    guard let self, !self.stopped, !self.captured, self.connections.count < 32 else { return connection.cancel() }
                    self.connections[ObjectIdentifier(connection)] = connection
                    connection.start(queue: self.queue)
                    self.read(connection, buffer: Data())
                }
                listener.start(queue: queue)
                listeners.append(listener)
            } catch {
                return report("Port \(self.port) could not be opened on \(family): \(error.localizedDescription)")
            }
        }
        // A listener that neither starts nor fails must not leave the person waiting.
        queue.asyncAfter(deadline: .now() + 3) { [weak self] in
            guard let self, self.started != nil else { return }
            self.report("Port \(self.port) did not open in time.")
        }
    }

    func stop() {
        queue.async {
            self.stopped = true
            self.started = nil
            self.close()
        }
    }

    private func report(_ problem: String?) {
        guard let started else { return }
        self.started = nil
        if problem != nil {
            // Half a listener is no listener: give up the other family too.
            stopped = true
            close()
        }
        started(problem)
    }

    private func close() {
        listeners.forEach { $0.cancel() }
        listeners = []
        connections.values.forEach { $0.cancel() }
        connections = [:]
        ready = []
    }

    private func describe(_ error: NWError, family: String) -> String {
        if case .posix(let code) = error, code == .EADDRINUSE { return "Port \(port) is already in use on this phone (\(family))." }
        return "Port \(port) could not be opened on \(family): \(error.localizedDescription)"
    }

    // MARK: One request

    private func read(_ connection: NWConnection, buffer: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 16 * 1024) { [weak self] data, _, complete, error in
            guard let self, !self.stopped else { return connection.cancel() }
            var buffer = buffer
            if let data { buffer.append(data) }
            if let end = buffer.range(of: Data("\r\n\r\n".utf8)) {
                self.respond(connection, head: String(decoding: buffer[..<end.lowerBound], as: UTF8.self))
            } else if complete || error != nil || buffer.count > 64 * 1024 || buffer.first == 0x16 {
                // Not a request: the peer left, sent too much, or tried TLS (0x16 opens a ClientHello).
                self.drop(connection)
            } else {
                self.read(connection, buffer: buffer)
            }
        }
    }

    private func respond(_ connection: NWConnection, head: String) {
        let parts = head.components(separatedBy: "\r\n").first?.split(separator: " ", omittingEmptySubsequences: false) ?? []
        // A browser following a redirect sends `GET /path?query HTTP/1.1`. Anything else is not it.
        let wellFormed = parts.count == 3 && parts[0] == "GET" && parts[1].hasPrefix("/") && parts[2].hasPrefix("HTTP/1.")
        let target = wellFormed ? String(parts[1]) : nil

        let response: String
        if let target, !captured, isCallback(target) {
            captured = true
            // Stop accepting: this login has its one callback.
            listeners.forEach { $0.cancel() }
            listeners = []
            response = "HTTP/1.1 302 Found\r\nLocation: \(redirectTo)\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            onCallback(target)
        } else {
            response = "HTTP/1.1 404 Not Found\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        }
        connection.send(content: Data(response.utf8), completion: .contentProcessed { [weak self] _ in
            self?.drop(connection)
        })
    }

    private func drop(_ connection: NWConnection) {
        connection.cancel()
        connections[ObjectIdentifier(connection)] = nil
    }
}
