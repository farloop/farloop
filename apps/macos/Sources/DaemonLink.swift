import Foundation

/// Talks to the farloop daemon over its local socket: one JSON object per line.
enum DaemonLink {
    /// The directory the daemon keeps its socket in. Must match `paths.rs`.
    static var directory: URL {
        if let home = ProcessInfo.processInfo.environment["FARLOOP_HOME"] {
            return URL(fileURLWithPath: home)
        }
        return FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/Farloop")
    }

    /// Sends one request and returns the first answer, or nil when the daemon is not
    /// there or does not answer in time. Callers treat nil as "carry on without Farloop".
    static func ask(_ request: [String: Any], timeout: TimeInterval) -> [String: Any]? {
        var answer: [String: Any]?
        stream(request, timeout: timeout) { event in
            answer = event
            return false
        }
        return answer
    }

    /// Ends a `stream` that is still waiting, from another thread. The daemon sees the
    /// connection close, which is how a question it has passed on to the phone is taken back.
    final class Cancel {
        private let lock = NSLock()
        private var descriptor: Int32 = -1
        private var cancelled = false

        func cancel() {
            lock.lock()
            cancelled = true
            if descriptor >= 0 { shutdown(descriptor, SHUT_RDWR) }
            lock.unlock()
        }

        /// False when it was cancelled before there was a connection to close.
        fileprivate func watch(_ descriptor: Int32) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            if cancelled { return false }
            self.descriptor = descriptor
            return true
        }

        fileprivate func forget() {
            lock.lock()
            descriptor = -1
            lock.unlock()
        }
    }

    /// Sends one request and hands over each answer as it arrives, for requests the
    /// daemon answers more than once (pairing: first the code, later how it ended).
    /// `each` returns false to stop listening. `timeout` is the longest wait for any one answer.
    static func stream(_ request: [String: Any], timeout: TimeInterval, cancel: Cancel? = nil, each: ([String: Any]) -> Bool) {
        let path = directory.appendingPathComponent("daemon.sock").path
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let capacity = MemoryLayout.size(ofValue: address.sun_path)
        guard path.utf8.count < capacity else { return }
        withUnsafeMutablePointer(to: &address.sun_path) { pointer in
            pointer.withMemoryRebound(to: CChar.self, capacity: capacity) { _ = strlcpy($0, path, capacity) }
        }

        let descriptor = socket(AF_UNIX, SOCK_STREAM, 0)
        guard descriptor >= 0 else { return }
        defer {
            cancel?.forget()
            close(descriptor)
        }
        if let cancel, !cancel.watch(descriptor) { return }
        var limit = timeval(tv_sec: Int(timeout), tv_usec: Int32((timeout - timeout.rounded(.down)) * 1_000_000))
        setsockopt(descriptor, SOL_SOCKET, SO_RCVTIMEO, &limit, socklen_t(MemoryLayout<timeval>.size))
        setsockopt(descriptor, SOL_SOCKET, SO_SNDTIMEO, &limit, socklen_t(MemoryLayout<timeval>.size))
        let connected = withUnsafePointer(to: &address) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(descriptor, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard connected == 0, var line = try? JSONSerialization.data(withJSONObject: request) else { return }
        line.append(0x0A)
        let sent = line.withUnsafeBytes { send(descriptor, $0.baseAddress, $0.count, 0) }
        guard sent == line.count else { return }

        var pending = Data()
        var chunk = [UInt8](repeating: 0, count: 16 * 1024)
        while pending.count < 1 << 20 {
            while let end = pending.firstIndex(of: 0x0A) {
                let event = (try? JSONSerialization.jsonObject(with: pending[pending.startIndex..<end])) as? [String: Any]
                pending.removeSubrange(pending.startIndex...end)
                guard let event, each(event) else { return }
            }
            let count = recv(descriptor, &chunk, chunk.count, 0)
            guard count > 0 else { return }
            pending.append(chunk, count: count)
        }
    }
}

/// Keeps the daemon that ships inside the app running while the app runs.
final class DaemonProcess {
    private var child: Process?
    private var stopping = false

    private var helper: URL {
        Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/farloop")
    }

    /// Does nothing when a daemon already answers, whoever started it.
    func ensureRunning() {
        if DaemonLink.ask(["op": "status"], timeout: 0.3) != nil || child?.isRunning == true { return }
        let process = Process()
        process.executableURL = helper
        // The daemon follows this app's lifetime, even if the app is killed.
        process.arguments = ["daemon", "--exit-with-parent"]
        process.standardInput = FileHandle.nullDevice
        process.standardOutput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        process.terminationHandler = { [weak self] _ in
            DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
                guard let self, !self.stopping else { return }
                self.child = nil
                self.ensureRunning()
            }
        }
        do {
            try process.run()
            child = process
        } catch {
            NSLog("Farloop: could not start the daemon at %@: %@", helper.path, error.localizedDescription)
        }
    }

    /// Stops the daemon this app started. One started from a terminal is left alone.
    func stop() {
        stopping = true
        child?.terminate()
    }
}
