// Farloop for iPhone: receives a CLI's sign-in request from a paired computer, opens the
// sign-in page in the system auth browser, catches the redirect to localhost on this
// phone, and sends that address back. Everything it decides, the shared Rust engine decides.

import SwiftUI
import UIKit
import UserNotifications

@main
struct FarloopApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @StateObject private var model = AppModel.shared
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            HomeView(model: model)
                .modifier(OpensSettled(model: model))
                .onChange(of: phase, initial: true) { _, phase in
                    switch phase {
                    case .active: model.foreground()
                    case .background: model.background()
                    default: break
                    }
                }
        }
    }
}

/// Opened from cold, the app keeps the look of its launch screen for a moment while it
/// finds out what to open on. A sign-in that waits on a computer reaches this phone a
/// moment after the computer's relay does, and the home screen would otherwise show for
/// an instant before the request came up over it. So the launch look stays until a
/// request is here (its screen then comes up over it), or a computer has been in reach
/// for `settle` without one, or none can be reached: never longer than `longest`. It
/// holds nothing back: the link works meanwhile, and everything under it can be read
/// by VoiceOver as always.
private struct OpensSettled: ViewModifier {
    @ObservedObject var model: AppModel
    @State private var opening = true
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    /// How long a computer that was just reached is given to hand over a sign-in.
    private static let settle = 0.3
    /// The longest the launch look is kept.
    private static let longest = 1.2
    /// How long a request's screen takes to come up.
    private static let arrival = 0.45

    func body(content: Content) -> some View {
        content
            .overlay {
                if opening {
                    // The launch screen again: the same mark on the same ground (Info.plist),
                    // in the middle of the whole screen, as the system sets it.
                    ZStack {
                        Color("LaunchBackground")
                        Image("LaunchMark")
                    }
                    .ignoresSafeArea()
                    .transition(.opacity)
                        .accessibilityHidden(true)
                        .allowsHitTesting(false)
                }
            }
            .task {
                let started = Date()
                var reached: Date?
                var asked: Date?
                while Date().timeIntervalSince(started) < Self.longest {
                    if model.storageProblem != nil || model.pairingShown || model.computers.isEmpty { break }
                    let now = Date()
                    if model.prompt != nil {
                        // The request's screen is coming up over this one.
                        asked = asked ?? now
                        if now.timeIntervalSince(asked ?? now) >= Self.arrival { break }
                    } else {
                        let states = model.computers.map(model.reach(of:))
                        if states.contains(.connected) {
                            reached = reached ?? now
                            if now.timeIntervalSince(reached ?? now) >= Self.settle { break }
                        } else if !states.contains(.connecting) {
                            break
                        }
                    }
                    try? await Task.sleep(nanoseconds: 20_000_000)
                }
                // Under a request's screen it simply goes; otherwise it fades, as the
                // launch screen does.
                if model.prompt != nil || reduceMotion { opening = false } else { withAnimation(Motion.swap) { opening = false } }
            }
    }
}

/// Push only. The notification carries nothing: it brings the person to the app, and
/// the app then connects and gets the request from the relay like any other time.
final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        AppModel.shared.pushToken(deviceToken)
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        // Expected until the app is signed with the push entitlement (see the README).
        // Without a token the app still works whenever it is open.
    }

    /// In the foreground the request is already on screen; a banner would only repeat it.
    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        []
    }
}
