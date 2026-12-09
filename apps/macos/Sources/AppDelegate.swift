import AppKit
import ServiceManagement
import SwiftUI

final class AppDelegate: NSObject, NSApplicationDelegate, NSPopoverDelegate {
    private var statusItem: NSStatusItem!
    private let daemon = DaemonProcess()
    private let settings = AppSettings.store
    private let probe = URL(string: "https://example.com")!
    private let me = Bundle.main.bundleURL.standardizedFileURL
    private let pairing = PairingWindow()
    private let model = StatusModel()
    private let app = AppModel()
    private lazy var main = MainWindow(model: model, app: app, actions: actions)
    private let popover = NSPopover()
    /// Asks the daemon again every two seconds while the panel or the main window is open.
    private var refreshing: Timer?
    /// For documentation pictures: see `watchForSnapshotRequests`.
    private var snapshotSignals: [DispatchSourceSignal] = []
    private var snapshots = 0
    /// How many pictures one request saves: more than one shows motion frame by frame.
    private var snapshotFrames = 1

    /// How long a possible login may wait for the daemon's decision. Past this the link
    /// opens in the browser as if Farloop were not there.
    private let decisionTimeout: TimeInterval = 0.3

    /// `--test-trace <file>`: write each decision to the file and open no browser. Lets
    /// the handler be tested without tabs appearing.
    ///
    /// Nothing else outside the app is changed either: the default browser, the login
    /// item, the log's window and the clipboard are left alone. What would have been done
    /// is written to the file, and the app carries on as if macOS had agreed, so that
    /// the buttons for these can be tried too.
    private let trace: URL? = {
        let arguments = CommandLine.arguments
        guard let index = arguments.firstIndex(of: "--test-trace"), index + 1 < arguments.count else { return nil }
        return URL(fileURLWithPath: arguments[index + 1])
    }()
    private var rehearsing: Bool { trace != nil }
    /// Shown as the default browser without being it: `--as-default-browser`, for
    /// pictures, or a rehearsal in which the person agreed.
    private var pretendsDefault = CommandLine.arguments.contains("--as-default-browser")
    /// A rehearsal's login item.
    private var pretendsLogin = false

    // MARK: Launch

    func applicationWillFinishLaunching(_ notification: Notification) {
        NSAppleEventManager.shared().setEventHandler(
            self, andSelector: #selector(handleGetURL(_:withReplyEvent:)),
            forEventClass: AEEventClass(kInternetEventClass), andEventID: AEEventID(kAEGetURL))
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let arguments = CommandLine.arguments
        func value(after flag: String) -> String? {
            guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else { return nil }
            return arguments[index + 1]
        }
        // `--appearance dark|light` fixes the look, for pictures of both.
        if let appearance = value(after: "--appearance") {
            NSApp.appearance = NSAppearance(named: appearance == "dark" ? .darkAqua : .aqua)
            // The panel would otherwise take its look from the menu bar it hangs from.
            popover.appearance = NSApp.appearance
        }

        Theme.registerFonts()
        buildMenus()
        main.changed = { [weak self] in self?.mainChanged() }
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        statusItem.button?.image = Mark.menuBarImage()
        statusItem.button?.target = self
        statusItem.button?.action = #selector(togglePanel)

        let panel = NSHostingController(rootView: StatusPanel(model: model, actions: actions).modifier(FollowsReduceMotion()))
        panel.sizingOptions = .preferredContentSize
        popover.contentViewController = panel
        popover.behavior = .transient
        popover.delegate = self

        daemon.ensureRunning()
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
            self.tellDaemonTheBrowser()
            // So that the panel opens on things as they stand, not on an empty one.
            self.refresh(watched: false)
        }

        // For pictures of the app, and for trying it without clicking: `--show-pairing`
        // opens the pairing window, `--show-panel` the panel, `--show-window [home|devices|
        // settings]` the main window, and `--snapshot-dir <folder>` saves pictures on
        // request. `--still` makes it behave as with Reduce Motion on. `--settings <name>`
        // keeps the app's own settings apart from the real ones (see `AppSettings`),
        // `--browsers <name,name>` lists only those browsers in the Settings tab, and
        // `--pictures-of <name,name>` limits a run of pictures to those windows.
        if arguments.contains("--show-pairing") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 2) { self.pairing.show() }
        }
        if arguments.contains("--show-panel") {
            DispatchQueue.main.asyncAfter(deadline: .now() + 2.5) { self.togglePanel() }
        }
        if arguments.contains("--show-window") {
            let tab = value(after: "--show-window").flatMap(MainModel.Tab.init(named:))
            DispatchQueue.main.asyncAfter(deadline: .now() + 2) { self.showMain(tab) }
        }
        let folder = value(after: "--snapshot-dir")
        if let folder {
            snapshotFrames = max(1, value(after: "--frames").flatMap(Int.init) ?? 1)
            // The panel stays open while pictures are taken of it.
            popover.behavior = .applicationDefined
            watchForSnapshotRequests(into: URL(fileURLWithPath: folder))
        }

        // The window opens by itself the first time Farloop runs, and whenever the person
        // opens Farloop themselves. Started at login, or to pass on a link, Farloop stays
        // in the menu bar. A run that takes pictures or is being tested opens only what
        // it was asked to.
        let firstLaunch = !settings.bool(forKey: "launchedBefore")
        if folder == nil, !rehearsing {
            settings.set(true, forKey: "launchedBefore")
            if firstLaunch || Self.openedByThePerson { openAtLaunch() }
        }
    }

    /// Whether Farloop was opened as an app is opened by hand: from the Finder, Spotlight
    /// or the Dock. macOS marks a start at login, and a start to open a link is another
    /// event altogether.
    private static var openedByThePerson: Bool {
        guard let event = NSAppleEventManager.shared().currentAppleEvent, event.eventID == AEEventID(kAEOpenApplication) else { return false }
        return event.paramDescriptor(forKeyword: AEKeyword(keyAEPropData))?.enumCodeValue != OSType(keyAELaunchedAsLogInItem)
    }

    /// Opens the main window once the daemon has said how things stand, so that it opens
    /// on that and not on an empty page. The daemon gets two seconds to start.
    private func openAtLaunch(attempt: Int = 0) {
        refresh(watched: false) {
            if self.model.status == nil, attempt < 6 {
                return DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { self.openAtLaunch(attempt: attempt + 1) }
            }
            self.showMain()
        }
    }

    /// Farloop is already running and was opened again, or its Dock icon was clicked.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        showMain()
        return false
    }

    /// Back from System Settings, perhaps: what it says may have changed.
    func applicationDidBecomeActive(_ notification: Notification) {
        if main.isVisible { refresh() }
    }

    /// With `--snapshot-dir <folder>`: each SIGUSR1 saves the pairing window, the panel and
    /// the main window as `pairing-N.png`, `status-N.png` and `window-N.png` (with a sheet
    /// up, also `sheet-N.png` and the two together as `window-with-sheet-N.png`), and each
    /// SIGUSR2 switches between the light and the dark look. This is how the pictures in
    /// the documentation are made where the screen itself cannot be captured.
    ///
    /// With `--frames <count>` as well, each SIGUSR1 asks the daemon how things stand at
    /// once and saves that many pictures, thirty a second, as `status-N-01.png` and so
    /// on: a change of state can then be looked at frame by frame.
    private func watchForSnapshotRequests(into folder: URL) {
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let on = { (number: Int32, handler: @escaping () -> Void) in
            signal(number, SIG_IGN)
            let source = DispatchSource.makeSignalSource(signal: number, queue: .main)
            source.setEventHandler(handler: handler)
            source.resume()
            self.snapshotSignals.append(source)
        }
        on(SIGUSR1) {
            self.snapshots += 1
            guard self.snapshotFrames > 1 else {
                self.pairing.snapshot(to: folder.appendingPathComponent("pairing-\(self.snapshots).png"))
                self.snapshotPanel(to: folder.appendingPathComponent("status-\(self.snapshots).png"))
                self.main.snapshot(
                    window: folder.appendingPathComponent("window-\(self.snapshots).png"), sheet: folder.appendingPathComponent("sheet-\(self.snapshots).png"),
                    both: folder.appendingPathComponent("window-with-sheet-\(self.snapshots).png"))
                return
            }
            let panel = self.popover.isShown ? self.popover.contentViewController?.view : nil
            // Under a sheet the window does not change, so the sheet is pictured alone.
            let sheet = self.main.sheetPictured
            var views = [("status", panel), ("pairing", self.pairing.pictured), ("window", sheet == nil ? self.main.pictured : nil), ("sheet", sheet)]
            // `--pictures-of <name,name>`: only these. Each one pictured takes time, and
            // the fewer there are, the closer the pictures come to thirty a second.
            if let index = CommandLine.arguments.firstIndex(of: "--pictures-of"), index + 1 < CommandLine.arguments.count {
                let wanted = CommandLine.arguments[index + 1].components(separatedBy: ",")
                views = views.filter { wanted.contains($0.0) }
            }
            Snapshot.run(of: views, number: self.snapshots, frames: self.snapshotFrames, in: folder)
            if panel != nil || self.main.isVisible { self.refresh() }
        }
        on(SIGUSR2) {
            let dark = NSApp.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            NSApp.appearance = NSAppearance(named: dark ? .aqua : .darkAqua)
            self.popover.appearance = NSApp.appearance
        }
    }

    func applicationWillTerminate(_ notification: Notification) {
        daemon.stop()
    }

    // MARK: Links

    @objc private func handleGetURL(_ event: NSAppleEventDescriptor, withReplyEvent reply: NSAppleEventDescriptor) {
        guard let text = event.paramDescriptor(forKeyword: AEKeyword(keyDirectObject))?.stringValue,
              let url = URL(string: text) else { return }

        // Nearly every link is an ordinary one and must not wait on anything. Only a URL
        // that mentions a redirect can be a login; the daemon applies the real rule. A
        // miss here opens the link in the browser, which is what happens without Farloop.
        guard text.range(of: "redirect", options: .caseInsensitive) != nil else {
            return forward(url, why: "ordinary link")
        }
        DispatchQueue.global(qos: .userInitiated).async {
            let answer = DaemonLink.ask(["op": "open", "url": text], timeout: self.decisionTimeout)
            DispatchQueue.main.async {
                let route = answer?["route"] as? String ?? "local"
                let reason = answer?["reason"] as? String ?? "the daemon did not answer"
                if route != "phone" {
                    self.forward(url, why: reason)
                } else {
                    self.record("phone \(url.host ?? "?") (\(reason))")
                }
                if answer == nil { self.daemon.ensureRunning() }
            }
        }
    }

    private func forward(_ url: URL, why: String) {
        record("browser \(url.host ?? "?") (\(why))")
        guard trace == nil else { return }
        guard let browser = browser() else {
            // No other browser at all. Opening the URL normally would come straight back here.
            return NSLog("Farloop: no browser to open links with")
        }
        NSWorkspace.shared.open([url], withApplicationAt: browser, configuration: NSWorkspace.OpenConfiguration()) { _, error in
            if let error { NSLog("Farloop: could not open a link in %@: %@", browser.lastPathComponent, error.localizedDescription) }
        }
    }

    private func record(_ line: String) {
        guard let trace else { return }
        let data = Data((line + "\n").utf8)
        if let handle = try? FileHandle(forWritingTo: trace) {
            handle.seekToEndOfFile()
            handle.write(data)
            try? handle.close()
        } else {
            try? data.write(to: trace)
        }
    }

    // MARK: Browsers

    private var isDefaultBrowser: Bool {
        NSWorkspace.shared.urlForApplication(toOpen: probe)?.standardizedFileURL == me
    }

    /// `--browsers <name,name>`: only these are listed in the Settings tab, for pictures.
    private let listedBrowsers: [String]? = {
        let arguments = CommandLine.arguments
        guard let index = arguments.firstIndex(of: "--browsers"), index + 1 < arguments.count else { return nil }
        return arguments[index + 1].components(separatedBy: ",")
    }()

    /// Reads what the Settings tab shows of this Mac: its browsers, the one ordinary
    /// links go to, and whether Farloop opens at login.
    private func readSystem() {
        // An app can be on this Mac twice, on a disk image for one. It is listed once.
        var seen = Set<String>()
        let browsers = installedBrowsers().compactMap { application -> AppModel.Browser? in
            guard let id = Bundle(url: application)?.bundleIdentifier, seen.insert(id).inserted else { return nil }
            let name = name(of: application)
            if let listedBrowsers, !listedBrowsers.contains(name) { return nil }
            return AppModel.Browser(id: id, name: name, location: application)
        }
        app.take(browsers: browsers, chosen: browser().flatMap { Bundle(url: $0)?.bundleIdentifier }, opensAtLogin: opensAtLogin)
    }

    private func installedBrowsers() -> [URL] {
        NSWorkspace.shared.urlsForApplications(toOpen: probe)
            .filter { $0.standardizedFileURL != me && Bundle(url: $0)?.bundleIdentifier != Bundle.main.bundleIdentifier }
    }

    /// The browser ordinary links go to: the one chosen in the menu, else whatever was the
    /// default before Farloop, else the first one installed.
    private func browser() -> URL? {
        if let id = settings.string(forKey: "browser"), let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) {
            return url
        }
        if !isDefaultBrowser, let current = NSWorkspace.shared.urlForApplication(toOpen: probe) { return current }
        return installedBrowsers().first
    }

    private func name(of application: URL) -> String {
        FileManager.default.displayName(atPath: application.path).replacingOccurrences(of: ".app", with: "")
    }

    /// The `farloop` command opens links too, and must not send them back to Farloop
    /// while Farloop is the default browser.
    private func tellDaemonTheBrowser() {
        let id = isDefaultBrowser ? (browser().flatMap { Bundle(url: $0)?.bundleIdentifier } ?? "") : ""
        DispatchQueue.global().async { _ = DaemonLink.ask(["op": "set", "browser": id], timeout: 1) }
    }

    private func setDefaultBrowser(_ application: URL) {
        guard !rehearsing else {
            record("default browser \(name(of: application))")
            pretendsDefault = application.standardizedFileURL == me
            return refresh()
        }
        // macOS asks the person to confirm the change for http; https follows.
        NSWorkspace.shared.setDefaultApplication(at: application, toOpenURLsWithScheme: "http") { error in
            if let error { return NSLog("Farloop: the default browser was not changed: %@", error.localizedDescription) }
            NSWorkspace.shared.setDefaultApplication(at: application, toOpenURLsWithScheme: "https") { _ in
                DispatchQueue.main.async {
                    self.tellDaemonTheBrowser()
                    self.refresh()
                }
            }
        }
    }

    // MARK: The panel under the menu bar icon

    /// What the buttons of the panel and of the main window do.
    private var actions: StatusActions {
        var actions = StatusActions()
        actions.pair = { [weak self] in self?.pairPhone() }
        actions.becomeDefault = { [weak self] in self?.becomeDefault() }
        actions.setPolicy = { [weak self] policy in
            DispatchQueue.global().async {
                _ = DaemonLink.ask(["op": "set", "policy": policy], timeout: 1)
                DispatchQueue.main.async { self?.refresh() }
            }
        }
        actions.startDaemon = { [weak self] in
            self?.daemon.ensureRunning()
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { self?.refresh() }
        }
        actions.more = { [weak self] in self?.showMoreMenu() }
        actions.open = { [weak self] in self?.showMain() }
        actions.restoreDefault = { [weak self] in self?.restoreDefault() }
        actions.chooseBrowser = { [weak self] id in self?.chooseBrowser(id) }
        actions.forgetPhone = { [weak self] in self?.unpairPhone() }
        actions.chooseConnection = { [weak self] in self?.chooseConnection() }
        actions.setOpensAtLogin = { [weak self] on in self?.setOpensAtLogin(on) }
        actions.copyInstallCommand = { [weak self] in self?.copyInstallCommand() }
        actions.showLog = { [weak self] in self?.showLog() }
        actions.forgetRemote = { [weak self] id in
            DispatchQueue.global().async {
                _ = DaemonLink.ask(["op": "forget_remote", "id": id], timeout: 1)
                DispatchQueue.main.async { self?.refresh() }
            }
        }
        actions.refresh = { [weak self] in self?.refresh() }
        return actions
    }

    @objc private func togglePanel() {
        if popover.isShown { return popover.performClose(nil) }
        guard let button = statusItem.button else { return }
        refresh(watched: false)
        popover.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
        popover.contentViewController?.view.window?.makeKey()
        keepRefreshing()
    }

    func popoverDidClose(_ notification: Notification) {
        keepRefreshing()
    }

    /// Asks the daemon every two seconds while there is something on screen to keep right.
    private func keepRefreshing() {
        let wanted = popover.isShown || main.isVisible
        if wanted, refreshing == nil {
            refreshing = Timer.scheduledTimer(withTimeInterval: 2, repeats: true) { [weak self] _ in self?.refresh() }
        } else if !wanted {
            refreshing?.invalidate()
            refreshing = nil
        }
    }

    /// Asks the daemon how things stand and shows the answer in the panel and the main
    /// window. `watched` is false when neither is on screen yet: they then open on the
    /// answer, and nothing moves.
    private func refresh(watched: Bool = true, then: (() -> Void)? = nil) {
        let isDefault = showsAsDefaultBrowser
        let browserName = browser().map(name(of:))
        if main.isVisible { readSystem() }
        DispatchQueue.global(qos: .userInitiated).async {
            let status = DaemonStatus(DaemonLink.ask(["op": "status"], timeout: 0.5))
            DispatchQueue.main.async {
                self.model.take(status, isDefaultBrowser: isDefault, browserName: browserName, watched: watched && (self.popover.isShown || self.main.isVisible))
                then?()
            }
        }
    }

    /// Whether the panel and the main window are told that Farloop is the default
    /// browser. Pictures can be taken as if it were.
    private var showsAsDefaultBrowser: Bool {
        pretendsDefault || isDefaultBrowser
    }

    // MARK: The main window

    /// Shows the main window, and with it Farloop in the Dock and among the open apps.
    private func showMain(_ tab: MainModel.Tab? = nil) {
        popover.performClose(nil)
        NSApp.setActivationPolicy(.regular)
        readSystem()
        main.show(tab: tab, paired: model.status?.phone != nil, isDefaultBrowser: showsAsDefaultBrowser)
        NSApp.activate(ignoringOtherApps: true)
        refresh(watched: false)
    }

    /// The main window came, went, or was put in the Dock. Without it Farloop is a menu
    /// bar item only, as before it was opened.
    private func mainChanged() {
        keepRefreshing()
        guard !main.isOpen else { return }
        DispatchQueue.main.async {
            if !self.main.isOpen { NSApp.setActivationPolicy(.accessory) }
        }
    }

    @objc private func openMain() {
        showMain()
    }

    @objc private func openSettings() {
        showMain(.settings)
    }

    @objc private func openTab(_ item: NSMenuItem) {
        showMain(MainModel.Tab(rawValue: item.tag))
    }

    /// The menus an app has while it is in the Dock. They also give the windows their
    /// keys when it is not: Command-W, Command-comma, copy and paste in a text field.
    private func buildMenus() {
        func item(_ title: String, _ selector: Selector?, _ key: String = "", _ modifiers: NSEvent.ModifierFlags = .command, target: AnyObject? = nil) -> NSMenuItem {
            let item = NSMenuItem(title: title, action: selector, keyEquivalent: key)
            item.keyEquivalentModifierMask = modifiers
            item.target = target
            return item
        }
        func menu(_ title: String, _ items: [NSMenuItem]) -> NSMenuItem {
            let menu = NSMenu(title: title)
            items.forEach(menu.addItem)
            let holder = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            holder.submenu = menu
            return holder
        }
        let tabs = MainModel.Tab.allCases.map { tab -> NSMenuItem in
            let item = item(tab.title, #selector(openTab(_:)), "\(tab.rawValue + 1)", target: self)
            item.tag = tab.rawValue
            return item
        }
        let window = menu("Window", [
            item("Minimize", #selector(NSWindow.performMiniaturize(_:)), "m"),
            item("Zoom", #selector(NSWindow.performZoom(_:))),
            .separator(),
            item("Farloop", #selector(openMain), "0", target: self),
            .separator(),
            item("Bring All to Front", #selector(NSApplication.arrangeInFront(_:))),
        ])
        let bar = NSMenu()
        bar.addItem(menu("Farloop", [
            item("About Farloop", #selector(NSApplication.orderFrontStandardAboutPanel(_:))),
            .separator(),
            item("Settings…", #selector(openSettings), ",", target: self),
            .separator(),
            item("Hide Farloop", #selector(NSApplication.hide(_:)), "h"),
            item("Hide Others", #selector(NSApplication.hideOtherApplications(_:)), "h", [.command, .option]),
            item("Show All", #selector(NSApplication.unhideAllApplications(_:))),
            .separator(),
            item("Quit Farloop", #selector(NSApplication.terminate(_:)), "q"),
        ]))
        bar.addItem(menu("File", [item("Close Window", #selector(NSWindow.performClose(_:)), "w")]))
        bar.addItem(menu("Edit", [
            item("Undo", Selector(("undo:")), "z"),
            item("Redo", Selector(("redo:")), "z", [.command, .shift]),
            .separator(),
            item("Cut", #selector(NSText.cut(_:)), "x"),
            item("Copy", #selector(NSText.copy(_:)), "c"),
            item("Paste", #selector(NSText.paste(_:)), "v"),
            item("Select All", #selector(NSText.selectAll(_:)), "a"),
        ]))
        bar.addItem(menu("View", tabs))
        bar.addItem(window)
        NSApp.mainMenu = bar
        NSApp.windowsMenu = window.submenu
    }

    /// Saves a picture of the panel. Used only for documentation screenshots.
    private func snapshotPanel(to file: URL) {
        model.take(DaemonStatus(DaemonLink.ask(["op": "status"], timeout: 1)), isDefaultBrowser: showsAsDefaultBrowser, browserName: browser().map(name(of:)), watched: false)
        let view = NSHostingView(rootView: StatusPanel(model: model, actions: actions).modifier(FollowsReduceMotion()))
        view.frame = NSRect(origin: .zero, size: view.fittingSize)
        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        // Without this, closing the window releases it once more than it was retained.
        window.isReleasedWhenClosed = false
        window.contentView = view
        view.layoutSubtreeIfNeeded()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) {
            Snapshot.save(view, to: file)
            window.close()
        }
    }

    // MARK: The menu behind the gear

    /// The way to Settings, and quitting. Everything else that was here is in the main
    /// window, under Devices and Settings.
    private func showMoreMenu() {
        let menu = NSMenu()
        menu.addItem(action("Settings…", #selector(openSettings)))
        menu.addItem(.separator())
        menu.addItem(NSMenuItem(title: "Quit Farloop", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"))
        menu.popUp(positioning: nil, at: NSEvent.mouseLocation, in: nil)
    }

    private func action(_ title: String, _ selector: Selector) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: selector, keyEquivalent: "")
        item.target = self
        return item
    }

    @objc private func becomeDefault() {
        // Remember where links went before, so they keep going there.
        if settings.string(forKey: "browser") == nil, !isDefaultBrowser,
           let current = NSWorkspace.shared.urlForApplication(toOpen: probe),
           let id = Bundle(url: current)?.bundleIdentifier {
            settings.set(id, forKey: "browser")
        }
        setDefaultBrowser(me)
    }

    @objc private func restoreDefault() {
        if let browser = browser() { setDefaultBrowser(browser) }
    }

    /// The browser ordinary links go to, by its bundle identifier.
    private func chooseBrowser(_ id: String) {
        settings.set(id, forKey: "browser")
        tellDaemonTheBrowser()
        readSystem()
        refresh()
    }

    private func pairPhone() {
        popover.performClose(nil)
        // First run is showing a pairing code already: that is the one to scan.
        if main.isPairing { return showMain() }
        pairing.show()
    }

    /// Farloop only sees a login while it runs, so most people want it started with the Mac.
    /// macOS lists it under Login Items, where it can be switched off as well.
    private func setOpensAtLogin(_ on: Bool) {
        if rehearsing {
            record("login item \(on ? "on" : "off")")
            pretendsLogin = on
        } else {
            let service = SMAppService.mainApp
            do {
                if on { try service.register() } else { try service.unregister() }
            } catch {
                NSLog("Farloop: could not change whether it opens at login: %@", error.localizedDescription)
            }
        }
        readSystem()
    }

    private var opensAtLogin: Bool {
        rehearsing ? pretendsLogin : SMAppService.mainApp.status == .enabled
    }

    private func chooseConnection() {
        popover.performClose(nil)
        pairing.show(choosing: true)
    }

    private func unpairPhone() {
        DispatchQueue.global().async {
            _ = DaemonLink.ask(["op": "unpair"], timeout: 1)
            DispatchQueue.main.async { self.refresh() }
        }
    }

    private func copyInstallCommand() {
        Clipboard.copy(app.installCommand)
    }

    private func showLog() {
        if rehearsing { return record("show the log") }
        NSWorkspace.shared.open(DaemonLink.directory.appendingPathComponent("farloop.log"))
    }
}
