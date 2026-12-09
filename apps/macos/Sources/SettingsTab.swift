import AppKit
import SwiftUI

/// The third tab: everything that is changed rarely. Which sign-ins Farloop sees and
/// where ordinary links go, opening at login, the `farloop` command, how the phone
/// connects, the log.
struct SettingsTab: View {
    @ObservedObject var model: StatusModel
    @ObservedObject var app: AppModel
    var actions = StatusActions()

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            catching
            atLogin
            commandLine
            if let status = model.status { connection(status) }
            foot
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func words(_ text: LocalizedStringKey) -> some View {
        Text(text).font(.system(size: 13)).foregroundStyle(Theme.ink).fixedSize(horizontal: false, vertical: true)
    }

    // MARK: Catch sign-ins

    private var catching: some View {
        VStack(alignment: .leading, spacing: 8) {
            Caption("Catch sign-ins")
            Card {
                VStack(alignment: .leading, spacing: 14) {
                    VStack(alignment: .leading, spacing: 10) {
                        if model.isDefaultBrowser {
                            if let browser = model.browserName {
                                words("Farloop is the default browser. Your links still open in \(browser).")
                                Button("Make \(browser) the default browser again…", action: actions.restoreDefault).buttonStyle(TonalButtonStyle(compact: true))
                            } else {
                                words("Farloop is the default browser.")
                            }
                        } else {
                            words("Farloop only sees sign-ins from commands you start with `farloop run`.")
                            Button("Make Farloop the default browser…", action: actions.becomeDefault).buttonStyle(PrimaryButtonStyle(compact: true))
                        }
                    }
                    .swaps(on: model.isDefaultBrowser)
                    if !app.browsers.isEmpty {
                        Hairline()
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Open ordinary links in").font(.system(size: 12, weight: .semibold)).foregroundStyle(Theme.ink2).padding(.bottom, 2)
                            ForEach(app.browsers) { browser in
                                row(browser, chosen: browser.id == app.chosenBrowser)
                            }
                        }
                    }
                }
            }
        }
    }

    private func row(_ browser: AppModel.Browser, chosen: Bool) -> some View {
        Button {
            actions.chooseBrowser(browser.id)
        } label: {
            HStack(spacing: 10) {
                Image(nsImage: NSWorkspace.shared.icon(forFile: browser.location.path)).resizable().frame(width: 22, height: 22).accessibilityHidden(true)
                Text(browser.name).font(.system(size: 13.5, weight: chosen ? .semibold : .regular)).foregroundStyle(Theme.ink).lineLimit(1)
                Spacer(minLength: 8)
                Image(systemName: "checkmark").font(.system(size: 11, weight: .bold)).foregroundStyle(Theme.ink).opacity(chosen ? 1 : 0).accessibilityHidden(true)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .contentShape(Rectangle())
            .animation(Motion.swap, value: chosen)
        }
        .buttonStyle(RowButtonStyle())
        .padding(.horizontal, -8)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }

    /// A row that can be chosen: the same veil under the pointer as the other controls.
    private struct RowButtonStyle: ButtonStyle {
        func makeBody(configuration: Configuration) -> some View {
            Row(configuration: configuration)
        }

        private struct Row: View {
            let configuration: ButtonStyleConfiguration
            @State private var hovering = false

            var body: some View {
                let pressed = configuration.isPressed
                configuration.label
                    .background(Theme.ink.opacity(pressed ? 0.11 : hovering ? 0.05 : 0).clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous)))
                    .onHover { hovering = $0 }
                    .animation(pressed ? Motion.pressIn : Motion.pressOut, value: pressed)
                    .animation(Motion.pressOut, value: hovering)
            }
        }
    }

    // MARK: Open at login

    private var atLogin: some View {
        Card {
            // The switch shows what macOS says, so it only moves once macOS has agreed.
            Toggle(isOn: Binding(get: { app.opensAtLogin }, set: { actions.setOpensAtLogin($0) })) {
                Text("Open at login").font(.system(size: 13.5, weight: .semibold)).foregroundStyle(Theme.ink)
            }
            .toggleStyle(SwitchStyle())
        }
    }

    // MARK: Command line

    private var commandLine: some View {
        VStack(alignment: .leading, spacing: 8) {
            Caption("Command line")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    words("The `farloop` command comes with this app. To use it in a terminal, run this once:")
                    CodeBlock(lines: [app.installCommand], fill: Theme.tonal)
                    CopyButton(style: TonalButtonStyle(compact: true), copy: actions.copyInstallCommand)
                }
            }
        }
    }

    // MARK: How the phone connects

    private func connection(_ status: DaemonStatus) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Caption("How the phone connects")
            Card {
                HStack(spacing: 12) {
                    Text(Self.how(status)).font(.system(size: 13.5)).foregroundStyle(Theme.ink).lineLimit(1).truncationMode(.middle).swaps(on: Self.how(status))
                    Spacer(minLength: 8)
                    Button("Change…", action: actions.chooseConnection).buttonStyle(TonalButtonStyle(compact: true))
                }
            }
        }
    }

    private static func how(_ status: DaemonStatus) -> String {
        if status.tunnel != nil { return "A tunnel from this Mac" }
        return status.relay.map { status.relayIsDefault ? "Farloop's relay" : "The relay at \(DaemonStatus.host(of: $0))" } ?? "Farloop's relay"
    }

    // MARK: The log and the version

    private var foot: some View {
        HStack {
            Button("Show the log", action: actions.showLog).buttonStyle(LinkButtonStyle(size: 12.5))
            Spacer()
            Text("Farloop \(app.version)").font(.system(size: 12)).foregroundStyle(Theme.ink2)
        }
        .padding(.horizontal, 2)
    }
}
