import Foundation
import Network

/// Listens on the phone's own loopback for the browser's final redirect.
///
/// The CLI's redirect URI points at `http://localhost:PORT/...`. On the phone nothing
/// listens there, so the app does, for as long as the sign-in sheet is on screen, and
/// records the one request that matches the expected path.
final class LoopbackCapture {
    struct Hit {
        let family: String
        let method: String
        let target: String
        let host: String?
    }

    var onEvent: ((String) -> Void)?
    var onHit: ((Hit) -> Void)?

    private let port: UInt16
    private let expectedPath: String
    private let redirectTo: String?
    private let only: String?
    private var listeners: [NWListener] = []
    private let queue = DispatchQueue(label: "dev.farloop.spike.loopback")

    /// - Parameter redirectTo: when set, the matching request is answered with a 302 to this
    ///   URL (a custom scheme the auth session is waiting for); otherwise with a plain page.
    /// - Parameter only: "IPv4" or "IPv6" to bind a single family (to learn whether the
    ///   browser falls back to the other one); nil binds both, which is what a real app does.
    init(port: UInt16, expectedPath: String, redirectTo: String?, only: String? = nil) {
        self.port = port
        self.expectedPath = expectedPath
        self.redirectTo = redirectTo
        self.only = only
    }

    /// Binds both loopback families: which one the browser picks for "localhost" is one
    /// of the things this spike is meant to find out.
    func start() {
        let families: [(String, NWEndpoint.Host)] = [
            ("IPv4 127.0.0.1", .ipv4(.loopback)),
            ("IPv6 ::1", .ipv6(.loopback)),
        ]
        for (family, host) in families where only == nil || family.hasPrefix(only!) {
            let parameters = NWParameters.tcp
            parameters.allowLocalEndpointReuse = true
            // Binding to the loopback address is what keeps other devices out. Do not add
            // `acceptLocalOnly`: with it the listener dropped every connection in testing.
            parameters.requiredLocalEndpoint = .hostPort(host: host, port: NWEndpoint.Port(rawValue: port)!)
            do {
                let listener = try NWListener(using: parameters)
                listener.stateUpdateHandler = { [weak self] state in
                    switch state {
                    case .ready: self?.onEvent?("listener ready on \(family) port \(self?.port ?? 0)")
                    case .waiting(let error): self?.onEvent?("listener WAITING on \(family): \(error)")
                    case .failed(let error): self?.onEvent?("listener FAILED on \(family): \(error)")
                    default: break
                    }
                }
                listener.newConnectionHandler = { [weak self] connection in
                    guard let self else { return connection.cancel() }
                    self.onEvent?("connection accepted on \(family)")
                    connection.stateUpdateHandler = { [weak self] state in
                        if case .failed(let error) = state { self?.onEvent?("connection failed on \(family): \(error)") }
                    }
                    connection.start(queue: self.queue)
                    self.read(connection, family: family, buffer: Data())
                }
                listener.start(queue: queue)
                listeners.append(listener)
            } catch {
                onEvent?("could not create listener on \(family): \(error)")
            }
        }
    }

    func stop() {
        listeners.forEach { $0.cancel() }
        listeners = []
    }

    private func read(_ connection: NWConnection, family: String, buffer: Data) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 16 * 1024) { [weak self] data, _, complete, error in
            guard let self else { return connection.cancel() }
            var buffer = buffer
            if let data { buffer.append(data) }
            if buffer.first == 0x16 {
                // A TLS ClientHello: the browser tried to upgrade the navigation to HTTPS.
                self.onEvent?("TLS handshake on \(family): the browser tried HTTPS first; dropped")
                return connection.cancel()
            }
            if let end = buffer.range(of: Data("\r\n\r\n".utf8)) {
                self.respond(connection, family: family, head: String(decoding: buffer[..<end.lowerBound], as: UTF8.self))
            } else if complete || error != nil || buffer.count > 64 * 1024 {
                self.onEvent?("connection on \(family) ended after \(buffer.count) bytes without a full request"
                              + (error.map { " (\($0))" } ?? ""))
                connection.cancel()
            } else {
                self.read(connection, family: family, buffer: buffer)
            }
        }
    }

    private func respond(_ connection: NWConnection, family: String, head: String) {
        let lines = head.components(separatedBy: "\r\n")
        let parts = lines.first?.split(separator: " ") ?? []
        guard parts.count == 3 else { return connection.cancel() }
        let method = String(parts[0])
        let target = String(parts[1])
        let path = target.split(separator: "?", maxSplits: 1).first.map(String.init) ?? target
        let host = lines.dropFirst()
            .first { $0.lowercased().hasPrefix("host:") }
            .map { $0.dropFirst(5).trimmingCharacters(in: .whitespaces) }

        let response: String
        if path == expectedPath {
            onHit?(Hit(family: family, method: method, target: target, host: host))
            if let redirectTo {
                response = "HTTP/1.1 302 Found\r\nLocation: \(redirectTo)\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                let body = "<!doctype html><meta name=viewport content='width=device-width'><body style='font:17px -apple-system;padding:2em'>Captured. Returning to the app…"
                response = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n\(body)"
            }
        } else {
            onEvent?("unrelated request on \(family): \(method) \(path)")
            response = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        }
        connection.send(content: Data(response.utf8), completion: .contentProcessed { _ in connection.cancel() })
    }
}
