// Farloop spike (throwaway): can an app registered as an http/https handler see the
// login URLs that CLIs open, tell loopback OAuth logins apart from ordinary links,
// and find the CLI process that is waiting for the callback?
//
// It logs what it sees and forwards every URL to the real browser, so nothing breaks
// while it is the default handler. It never sends anything anywhere.

import AppKit
import Carbon.HIToolbox

// MARK: - Options

let arguments = CommandLine.arguments
func option(_ name: String) -> String? {
    guard let i = arguments.firstIndex(of: name), i + 1 < arguments.count else { return nil }
    return arguments[i + 1]
}

/// `--no-forward` keeps URLs from reaching a real browser (used by the automated self-test).
let forwardingEnabled = !arguments.contains("--no-forward")

let logURL: URL = {
    if let path = option("--log") { return URL(fileURLWithPath: path) }
    let dir = FileManager.default.urls(for: .libraryDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("Logs/FarloopSpike", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir.appendingPathComponent("intercept.log")
}()

func log(_ line: String) {
    let data = Data("\(ISO8601DateFormatter().string(from: Date())) \(line)\n".utf8)
    if let handle = try? FileHandle(forWritingTo: logURL) {
        handle.seekToEndOfFile()
        handle.write(data)
        try? handle.close()
    } else {
        try? data.write(to: logURL)
    }
}

func run(_ tool: String, _ toolArguments: [String]) -> String {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: tool)
    process.arguments = toolArguments
    let pipe = Pipe()
    process.standardOutput = pipe
    process.standardError = Pipe()
    do { try process.run() } catch { return "" }
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    return String(decoding: data, as: UTF8.self)
}

// MARK: - Who asked, and who is listening

/// "open(123) <- claude(100) <- zsh(90)", or a note that the sender is already gone.
func ancestry(of pid: Int32, depth: Int = 6) -> String {
    var chain: [String] = []
    var current = pid
    for _ in 0..<depth {
        let row = run("/bin/ps", ["-o", "ppid=,comm=", "-p", String(current)])
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let fields = row.split(separator: " ", maxSplits: 1, omittingEmptySubsequences: true)
        guard fields.count == 2, let parent = Int32(fields[0]) else { break }
        chain.append("\((String(fields[1]) as NSString).lastPathComponent)(\(current))")
        if parent <= 1 { break }
        current = parent
    }
    return chain.isEmpty ? "pid \(pid), already exited" : chain.joined(separator: " <- ")
}

struct Listener {
    let pid: Int32
    let address: String
    let commandLine: String
    let ownedByMe: Bool
}

/// Processes with a TCP socket in LISTEN state on `port`.
func listeners(onPort port: Int) -> [Listener] {
    let fields = run("/usr/sbin/lsof", ["-nP", "-iTCP:\(port)", "-sTCP:LISTEN", "-Fpn"])
    var found: [Listener] = []
    var pid: Int32?
    for line in fields.split(separator: "\n") {
        guard let tag = line.first else { continue }
        let value = String(line.dropFirst())
        if tag == "p" {
            pid = Int32(value)
        } else if tag == "n", let pid {
            let uid = run("/bin/ps", ["-o", "uid=", "-p", String(pid)])
                .trimmingCharacters(in: .whitespacesAndNewlines)
            let commandLine = run("/bin/ps", ["-o", "args=", "-p", String(pid)])
                .trimmingCharacters(in: .whitespacesAndNewlines)
            found.append(Listener(pid: pid, address: value, commandLine: commandLine,
                                  ownedByMe: uid == String(getuid())))
        }
    }
    return found
}

// MARK: - Is this a loopback OAuth login?

struct LoopbackLogin {
    let redirect: URLComponents
    let port: Int
    let hasState: Bool
}

/// Spike-grade check. The real rule set is the security boundary and gets its own tests.
func loopbackLogin(in url: URL) -> LoopbackLogin? {
    guard url.scheme == "https",
          let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
          let raw = query.first(where: { $0.name == "redirect_uri" })?.value,
          let redirect = URLComponents(string: raw),
          redirect.scheme == "http",
          let host = redirect.host?.lowercased(),
          ["localhost", "127.0.0.1", "::1", "[::1]"].contains(host),
          let port = redirect.port
    else { return nil }
    return LoopbackLogin(redirect: redirect, port: port,
                         hasState: query.contains { $0.name == "state" && !($0.value ?? "").isEmpty })
}

/// Query values can carry state and PKCE challenges, so only names are logged.
func describe(_ url: URL) -> String {
    let names = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.map(\.name) ?? []
    return "\(url.scheme ?? "?")://\(url.host ?? "?")\(url.path) params=[\(names.joined(separator: ","))]"
}

// MARK: - App

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var statusItem: NSStatusItem!
    private let me = Bundle.main.bundleURL.standardizedFileURL

    func applicationWillFinishLaunching(_ notification: Notification) {
        NSAppleEventManager.shared().setEventHandler(
            self, andSelector: #selector(handleGetURL(_:withReplyEvent:)),
            forEventClass: AEEventClass(kInternetEventClass), andEventID: AEEventID(kAEGetURL))
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        statusItem.button?.title = "⇄ spike"
        let menu = NSMenu()
        menu.addItem(withTitle: "Make FarloopSpike the default browser…", action: #selector(makeDefault), keyEquivalent: "")
        menu.addItem(withTitle: "Restore previous default browser…", action: #selector(restoreDefault), keyEquivalent: "")
        menu.addItem(.separator())
        menu.addItem(withTitle: "Show log", action: #selector(showLog), keyEquivalent: "")
        menu.addItem(withTitle: "Quit", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        for item in menu.items where item.action != #selector(NSApplication.terminate(_:)) { item.target = self }
        statusItem.menu = menu
        log("started pid=\(getpid()) forwarding=\(forwardingEnabled) default-handler=\(isDefault())")
    }

    // MARK: URL handling

    @objc func handleGetURL(_ event: NSAppleEventDescriptor, withReplyEvent reply: NSAppleEventDescriptor) {
        guard let string = event.paramDescriptor(forKeyword: AEKeyword(keyDirectObject))?.stringValue,
              let url = URL(string: string) else { return }
        let sender = event.attributeDescriptor(forKeyword: AEKeyword(keySenderPIDAttr))?.int32Value
        log("URL \(describe(url))")
        log("  sender: \(sender.map { ancestry(of: $0) } ?? "unknown")")

        if let login = loopbackLogin(in: url) {
            let found = listeners(onPort: login.port)
            log("  LOOPBACK LOGIN redirect=\(login.redirect.scheme ?? "")://\(login.redirect.host ?? ""):\(login.port)\(login.redirect.path) state=\(login.hasState ? "present" : "MISSING")")
            if found.isEmpty {
                log("  listener: none on port \(login.port) -> would NOT intercept")
            }
            for listener in found {
                log("  listener: pid=\(listener.pid) addr=\(listener.address) mine=\(listener.ownedByMe) cmd=\(listener.commandLine)")
                log("  listener ancestry: \(ancestry(of: listener.pid))")
            }
            if found.contains(where: \.ownedByMe) {
                log("  -> would offer this login to the phone when the user is away")
            }
        } else {
            log("  ordinary link -> forward untouched")
        }
        forward(url)
    }

    private func forward(_ url: URL) {
        guard forwardingEnabled else { return log("  (forwarding disabled for this run)") }
        guard let browser = realBrowser() else { return log("  no other browser found to forward to") }
        NSWorkspace.shared.open([url], withApplicationAt: browser, configuration: NSWorkspace.OpenConfiguration()) { _, error in
            log(error.map { "  forward failed: \($0.localizedDescription)" } ?? "  forwarded to \(browser.lastPathComponent)")
        }
    }

    // MARK: Default-browser plumbing

    private var probe: URL { URL(string: "https://example.com")! }

    private func isDefault() -> Bool {
        NSWorkspace.shared.urlForApplication(toOpen: probe)?.standardizedFileURL == me
    }

    /// The browser to hand links to: the one that was default before the spike, else any other.
    private func realBrowser() -> URL? {
        if let id = UserDefaults.standard.string(forKey: "previousDefault"),
           let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) { return url }
        return NSWorkspace.shared.urlsForApplications(toOpen: probe).first { $0.standardizedFileURL != me }
    }

    @objc private func makeDefault() {
        if !isDefault(), let current = NSWorkspace.shared.urlForApplication(toOpen: probe),
           let id = Bundle(url: current)?.bundleIdentifier {
            UserDefaults.standard.set(id, forKey: "previousDefault")
            log("remembering previous default: \(id)")
        }
        setDefault(Bundle.main.bundleURL)
    }

    @objc private func restoreDefault() {
        guard let browser = realBrowser() else { return log("no previous default recorded") }
        setDefault(browser)
    }

    /// macOS shows its own confirmation dialog; the choice stays with the user.
    private func setDefault(_ application: URL) {
        NSWorkspace.shared.setDefaultApplication(at: application, toOpenURLsWithScheme: "http") { error in
            log(error.map { "set default (http) failed: \($0.localizedDescription)" }
                ?? "default for http is now \(application.lastPathComponent)")
            NSWorkspace.shared.setDefaultApplication(at: application, toOpenURLsWithScheme: "https") { error in
                log(error.map { "set default (https) failed: \($0.localizedDescription)" }
                    ?? "default for https is now \(application.lastPathComponent)")
            }
        }
    }

    @objc private func showLog() {
        NSWorkspace.shared.open(logURL)
    }
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
