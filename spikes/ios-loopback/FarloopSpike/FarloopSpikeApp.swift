// Farloop spike (throwaway): can an iOS app capture a redirect to http://localhost:PORT
// from the system auth browser, without a web view and without owning the OAuth client?

import SwiftUI

@main
struct FarloopSpikeApp: App {
    @StateObject private var model = SpikeModel()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            ContentView(model: model)
                .onAppear { model.runAutotestIfRequested() }
                .onChange(of: phase) { _, phase in model.note("app is now \(phase)") }
        }
    }
}

struct ContentView: View {
    @ObservedObject var model: SpikeModel

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("https://…/authorize?…redirect_uri=http://localhost…", text: $model.urlText, axis: .vertical)
                        .lineLimit(3...6)
                        .font(.footnote.monospaced())
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .keyboardType(.URL)
                    Button("Paste from clipboard") {
                        model.urlText = UIPasteboard.general.string ?? ""
                    }
                } header: {
                    Text("Authorize URL from the CLI")
                }

                Section {
                    Toggle("Private session (no Safari cookies)", isOn: $model.privateSession)
                    Toggle("Close the sheet with a 302 to a custom scheme", isOn: $model.finishWithScheme)
                } header: {
                    Text("Options")
                } footer: {
                    Text("Off: the listener serves a page and the app closes the sheet with cancel().")
                }

                Section {
                    Button("Start sign-in") { model.startFromText() }
                        .disabled(model.running || model.urlText.isEmpty)
                    Button("Run self-test (no account needed)") { model.selfTest() }
                        .disabled(model.running)
                }

                if let captured = model.captured {
                    Section {
                        Text(captured)
                            .font(.footnote.monospaced())
                            .textSelection(.enabled)
                        Button("Copy captured URL") { UIPasteboard.general.string = captured }
                    } header: {
                        Text("Captured callback URL")
                    }
                }

                if !model.log.isEmpty {
                    Section {
                        ForEach(Array(model.log.enumerated()), id: \.offset) { _, line in
                            Text(line).font(.caption2.monospaced())
                        }
                        Button("Copy log") { UIPasteboard.general.string = model.log.joined(separator: "\n") }
                    } header: {
                        Text("Log")
                    }
                }
            }
            .navigationTitle("Loopback spike")
            .navigationBarTitleDisplayMode(.inline)
        }
    }
}
