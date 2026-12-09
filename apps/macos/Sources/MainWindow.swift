import AppKit
import Combine
import SwiftUI
import SystemConfiguration

/// What the main window is showing: one of its tabs, or a step of first run.
final class MainModel: ObservableObject {
    enum Tab: Int, CaseIterable {
        case home, devices, settings

        var title: String {
            switch self {
            case .home: return "Home"
            case .devices: return "Devices"
            case .settings: return "Settings"
            }
        }

        /// From a name on the command line.
        init?(named name: String) {
            guard let tab = Tab.allCases.first(where: { $0.title.lowercased() == name.lowercased() }) else { return nil }
            self = tab
        }
    }

    /// First run, one step at a time.
    enum Step: Int, CaseIterable {
        case welcome, phoneApp, pair, catchSignIns, set
    }

    @Published var tab = Tab.home
    /// The step of first run on screen. Nil once first run is over, or was never needed.
    @Published var step: Step?
    /// The sheet that adds a remote machine is up.
    @Published var addingRemote = false

    private let store = AppSettings.store

    /// Decides what the window opens on. First run is for someone who has never finished
    /// it and has no phone paired. It picks up at the first step that is not done yet.
    func open(paired: Bool, isDefaultBrowser: Bool) {
        guard !store.bool(forKey: "firstRunDone") else { return step = nil }
        let reached = Step(rawValue: store.integer(forKey: "firstRunStep")) ?? .welcome
        // Someone who paired a phone before there was a first run never sees it.
        if reached == .welcome, paired { return finish() }
        step = Self.unfinished(from: reached, paired: paired, isDefaultBrowser: isDefaultBrowser)
    }

    /// Goes on from the step on screen to the next one that is not done yet.
    func advance(paired: Bool, isDefaultBrowser: Bool) {
        guard let step else { return }
        guard let following = Step(rawValue: step.rawValue + 1) else { return finish() }
        let next = Self.unfinished(from: following, paired: paired, isDefaultBrowser: isDefaultBrowser)
        store.set(next.rawValue, forKey: "firstRunStep")
        self.step = next
    }

    /// First run is over: the window shows Home, now and from here on.
    func finish() {
        store.set(true, forKey: "firstRunDone")
        store.removeObject(forKey: "firstRunStep")
        tab = .home
        step = nil
    }

    /// The first step from `step` on that still has something to do.
    private static func unfinished(from step: Step, paired: Bool, isDefaultBrowser: Bool) -> Step {
        var next = step
        if next == .phoneApp || next == .pair, paired { next = .catchSignIns }
        if next == .catchSignIns, isDefaultBrowser { next = .set }
        return next
    }
}

/// What the main window shows that does not come from the daemon: this Mac's name, the
/// browsers on it, whether Farloop opens at login.
final class AppModel: ObservableObject {
    struct Browser: Identifiable, Equatable {
        /// Its bundle identifier.
        let id: String
        let name: String
        let location: URL
    }

    @Published var browsers: [Browser] = []
    /// The browser ordinary links go to.
    @Published var chosenBrowser: String?
    @Published var opensAtLogin = false

    /// This Mac's name, as in System Settings.
    let computer = (SCDynamicStoreCopyComputerName(nil, nil) as String?) ?? "This Mac"
    let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
    /// The command that puts `farloop` where a terminal finds it. `/usr/local/bin` is on
    /// every Mac's path, but is not there until something makes it.
    let installCommand: String = {
        let helper = Bundle.main.bundleURL.appendingPathComponent("Contents/Helpers/farloop").path
        return "sudo mkdir -p /usr/local/bin && sudo ln -sf '\(helper)' /usr/local/bin/farloop"
    }()

    /// Takes in what the system says now. Nothing is published when nothing changed.
    func take(browsers: [Browser], chosen: String?, opensAtLogin: Bool) {
        if self.browsers != browsers { self.browsers = browsers }
        if chosenBrowser != chosen { chosenBrowser = chosen }
        if self.opensAtLogin != opensAtLogin { self.opensAtLogin = opensAtLogin }
    }
}

/// The main window: Home, Devices and Settings, and first run the first time.
///
/// While it is open Farloop is an app like any other, with an icon in the Dock. The app
/// delegate sees to that: it is told through `changed`.
final class MainWindow: NSObject, NSWindowDelegate {
    let state = MainModel()
    /// First run pairs in this window, with a code of its own.
    let pairing = PairingModel()
    let remote = RemoteModel()
    /// Called when the window has come on screen, gone into the Dock, or been closed.
    var changed: () -> Void = {}

    private var window: NSWindow?
    private let model: StatusModel
    private let app: AppModel
    private let actions: StatusActions
    private var watching: AnyCancellable?
    /// Opened and not closed since. It may be in the Dock as a miniature.
    private(set) var isOpen = false
    private let store = AppSettings.store

    init(model: StatusModel, app: AppModel, actions: StatusActions) {
        self.model = model
        self.app = app
        self.actions = actions
        super.init()
        // The pairing step asks for its code when it comes on screen.
        watching = state.$step.sink { [weak self] step in
            guard let self, self.isOpen, step == .pair else { return }
            self.pairing.begin()
        }
    }

    /// On screen, and not put away in the Dock.
    var isVisible: Bool { window?.isVisible == true }

    /// Whether first run is at the step that shows a pairing code.
    var isPairing: Bool { isOpen && state.step == .pair }

    /// Shows the window, on `tab` if one is given. What it opens on is decided when it
    /// comes on screen, not while it is there.
    func show(tab: MainModel.Tab? = nil, paired: Bool, isDefaultBrowser: Bool) {
        if window == nil { build() }
        guard let window else { return }
        if let tab { state.tab = tab }
        if !isOpen {
            isOpen = true
            state.open(paired: paired, isDefaultBrowser: isDefaultBrowser)
        }
        if window.isMiniaturized { window.deminiaturize(nil) }
        window.makeKeyAndOrderFront(nil)
        changed()
    }

    /// Opens the sheet that adds a remote machine.
    func addRemote() {
        remote.begin()
        state.addingRemote = true
    }

    func close() {
        window?.performClose(nil)
    }

    func windowWillClose(_ notification: Notification) {
        isOpen = false
        // Closing the window abandons a pairing code on screen, as in the pairing window.
        pairing.abandon()
        remember()
        changed()
    }

    func windowDidMove(_ notification: Notification) {
        remember()
    }

    /// The smallest the window gets: the column with its margins, and room for a tab's
    /// first block.
    static let smallest = NSSize(width: 640, height: 480)

    /// Held here as well as on the window: the window's own limit was found gone once
    /// the view inside it had laid itself out.
    func windowWillResize(_ sender: NSWindow, to size: NSSize) -> NSSize {
        NSSize(width: max(size.width, Self.smallest.width), height: max(size.height, Self.smallest.height))
    }

    func windowDidEndLiveResize(_ notification: Notification) {
        remember()
    }

    func windowDidDeminiaturize(_ notification: Notification) {
        changed()
    }

    func windowDidMiniaturize(_ notification: Notification) {
        changed()
    }

    /// Keeps the window's place and size, so that it comes back where it was.
    private func remember() {
        guard let window, !window.isMiniaturized else { return }
        store.set(window.frameDescriptor, forKey: "window")
    }

    // MARK: Pictures

    /// The views a picture of the window is taken of, while it is open: the window with
    /// its title bar buttons, and the sheet hanging from it.
    var pictured: NSView? {
        guard let window, window.isVisible else { return nil }
        return window.contentView?.superview ?? window.contentView
    }

    var sheetPictured: NSView? {
        guard let sheet = window?.attachedSheet else { return nil }
        return sheet.contentView?.superview ?? sheet.contentView
    }

    /// Saves pictures of the window and of its sheet. Used only for documentation screenshots.
    func snapshot(window file: URL, sheet: URL, both: URL) {
        guard let pictured else { return }
        Snapshot.save(pictured, to: file)
        guard let sheetPictured else { return }
        Snapshot.save(sheetPictured, to: sheet)
        Snapshot.save(pictured, under: sheetPictured, to: both)
    }

    private func build() {
        let size = NSSize(width: 720, height: 560)
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView], backing: .buffered,
            defer: false)
        window.title = "Farloop"
        // The tabs take the title's place. The name is still the window's, for the Window
        // menu, Mission Control and VoiceOver.
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.isMovableByWindowBackground = true
        window.isReleasedWhenClosed = false
        // A column of settings gains nothing from a screen of its own.
        window.collectionBehavior = [.fullScreenNone]
        window.delegate = self
        let view = MainView(state: state, model: model, app: app, pairing: pairing, remote: remote, actions: actions) { [weak self] in self?.addRemote() }
        let host = NSHostingView(rootView: view.modifier(FollowsReduceMotion()))
        // The window's sizes are set here, not worked out from what is in it: that would
        // add the title bar's height to the smallest one.
        host.sizingOptions = []
        window.contentView = host
        window.contentMinSize = Self.smallest
        window.setContentSize(size)
        if let place = store.string(forKey: "window") {
            window.setFrame(from: place)
        } else {
            window.center()
        }
        self.window = window
    }
}

/// What the main window shows: first run, or the three tabs.
struct MainView: View {
    @ObservedObject var state: MainModel
    @ObservedObject var model: StatusModel
    @ObservedObject var app: AppModel
    @ObservedObject var pairing: PairingModel
    @ObservedObject var remote: RemoteModel
    var actions = StatusActions()
    var addRemote: () -> Void = {}
    @Environment(\.reducesMotion) private var reduceMotion

    var body: some View {
        // First run leaves, then the tabs settle in its place.
        ZStack {
            if let step = state.step {
                FirstRun(step: step, state: state, model: model, app: app, pairing: pairing, actions: actions)
                    .transition(Motion.stage(still: reduceMotion))
            } else {
                tabs.transition(Motion.stage(still: reduceMotion))
            }
        }
        .animation(Motion.enter, value: state.step == nil)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        // The window has no title bar of its own: what is in it is set from its top edge.
        .ignoresSafeArea(.container, edges: .top)
        .background(Theme.background)
        .sheet(isPresented: $state.addingRemote) {
            // However the sheet went away: a question still with the phone is taken
            // back, and the list is read again.
            remote.cancel()
            actions.refresh()
        } content: {
            RemoteSheet(model: remote, phone: model.status?.phone) { state.addingRemote = false }
                .modifier(FollowsReduceMotion())
        }
    }

    private var tabs: some View {
        VStack(spacing: 0) {
            Segments(titles: MainModel.Tab.allCases.map(\.title), chosen: state.tab.rawValue) { index in
                if let tab = MainModel.Tab(rawValue: index) { state.tab = tab }
            }
            .frame(width: 300)
            // The pill slides to the chosen tab, however it was chosen.
            .animation(reduceMotion ? nil : Motion.reveal, value: state.tab)
            // Clear of the strip the window is dragged by, and of its three buttons.
            .padding(.top, 34)
            .padding(.bottom, 8)
            // One tab leaves, then the next settles in its place.
            ZStack {
                page
                    .id(state.tab)
                    .transition(Motion.stage(still: reduceMotion))
            }
            .animation(Motion.enter, value: state.tab)
        }
    }

    @ViewBuilder private var page: some View {
        switch state.tab {
        case .home: Page { HomeTab(model: model, app: app, actions: actions) }
        case .devices: Page { DevicesTab(model: model, actions: actions, addRemote: addRemote) }
        case .settings: Page { SettingsTab(model: model, app: app, actions: actions) }
        }
    }
}

/// One tab's contents: a column in the middle of the window, which scrolls when the
/// window is too short for it.
struct Page<Content: View>: View {
    @ViewBuilder var content: Content

    var body: some View {
        ScrollView(.vertical) {
            content
                .frame(maxWidth: 520)
                .padding(.horizontal, 30)
                .padding(.top, 18)
                .padding(.bottom, 32)
                .frame(maxWidth: .infinity)
        }
    }
}
