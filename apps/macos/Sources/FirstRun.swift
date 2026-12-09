import SwiftUI

/// First run, in the main window: five steps, one at a time, each with one headline, a
/// line or two and one main button. One step leaves, then the next settles in its place.
struct FirstRun: View {
    let step: MainModel.Step
    @ObservedObject var state: MainModel
    @ObservedObject var model: StatusModel
    @ObservedObject var app: AppModel
    @ObservedObject var pairing: PairingModel
    var actions = StatusActions()
    @Environment(\.reducesMotion) private var reduceMotion

    var body: some View {
        VStack(spacing: 0) {
            Brand(size: 15).padding(.top, 20)
            // The step sits in the middle of the room there is, and scrolls in a window
            // made too short for it.
            GeometryReader { room in
                ScrollView(.vertical) {
                    ZStack {
                        content
                            .id(step)
                            .transition(Motion.stage(still: reduceMotion))
                    }
                    .animation(Motion.enter, value: step)
                    .frame(maxWidth: .infinity, minHeight: room.size.height)
                }
            }
            StepDots(count: MainModel.Step.allCases.count, reached: step.rawValue).padding(.top, 10).padding(.bottom, 22)
        }
        // Farloop became the default browser: macOS asked, and the person said yes.
        .onChange(of: model.isDefaultBrowser) { isDefault in
            if isDefault, step == .catchSignIns { next() }
        }
        // A phone was paired some other way before first run got anywhere: there is
        // nothing left to walk through.
        .onChange(of: model.status?.phone) { phone in
            if phone != nil, step == .welcome { state.finish() }
        }
    }

    private func next() {
        state.advance(paired: model.status?.phone != nil, isDefaultBrowser: model.isDefaultBrowser)
    }

    @ViewBuilder private var content: some View {
        switch step {
        case .welcome: welcome
        case .phoneApp: phoneApp
        case .pair: PairingStages(model: pairing, firstRun: true) { next() }.frame(width: 340).padding(.vertical, 10)
        case .catchSignIns: catching
        case .set: allSet
        }
    }

    private func headline(_ text: String) -> some View {
        Text(text).display(30, width: 112).multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
    }

    private func note(_ text: String) -> some View {
        Text(text).font(.system(size: 13.5)).foregroundStyle(Theme.ink2).multilineTextAlignment(.center).lineSpacing(2).fixedSize(horizontal: false, vertical: true)
    }

    /// The loop over a step: dotted until a phone is paired, whole after.
    private func loop(_ stage: LoopTrack.Stage) -> some View {
        LoopTrack(stage: stage, height: 48, left: ("This Mac", ""), right: (model.status?.phone ?? "Your phone", "")).frame(width: 320)
    }

    private func main(_ title: String, width: CGFloat = 260, action: @escaping () -> Void) -> some View {
        Button(title, action: action).buttonStyle(PrimaryButtonStyle()).keyboardShortcut(.defaultAction).frame(width: width).padding(.top, 6)
    }

    // MARK: The steps

    private var welcome: some View {
        VStack(spacing: 20) {
            loop(.pairing)
            headline("Finish CLI logins from your phone.")
            note("When a tool on this Mac needs you to sign in and you are away, Farloop sends the sign-in to your phone.")
            main("Get started", action: next)
        }
        .frame(width: 420)
    }

    private var phoneApp: some View {
        VStack(spacing: 18) {
            headline("Get Farloop on your phone.")
            if let picture = Self.download {
                Image(nsImage: picture)
                    .interpolation(.none)
                    .resizable()
                    .frame(width: 164, height: 164)
                    .padding(12)
                    .background(Color.white)
                    .clipShape(RoundedRectangle(cornerRadius: 22, style: .continuous))
                    .accessibilityLabel("QR code for farloop.dev")
            }
            note("farloop.dev on your phone")
            main("I have it", action: next)
        }
        .frame(width: 420)
    }

    /// Where the phone apps are. The code is drawn once.
    private static let download = PairingModel.qrCode("https://farloop.dev/#download")

    private var catching: some View {
        VStack(spacing: 20) {
            loop(.idle)
            headline("Let Farloop catch sign-ins.")
            note("Tools open a web page to sign you in. To see that page, Farloop has to be the default browser. Your links still open in \(model.browserName ?? "your browser"), as before.")
            main("Make Farloop the default browser…", width: 300, action: actions.becomeDefault)
            Button("Not now", action: next).buttonStyle(LinkButtonStyle())
        }
        .frame(width: 420)
    }

    private var allSet: some View {
        VStack(spacing: 20) {
            loop(.idle)
            headline("You're set.")
            note("The next time a tool asks you to sign in while you are away, your phone will ask you.")
            main("Done", action: next)
        }
        .frame(width: 420)
    }
}

/// Where first run is: small dots, set like the loop's dotted line. Those reached are in ink.
struct StepDots: View {
    let count: Int
    let reached: Int

    var body: some View {
        HStack(spacing: 10) {
            ForEach(0..<count, id: \.self) { index in
                Circle().fill(index <= reached ? Theme.ink : Theme.ink3).frame(width: 5, height: 5)
            }
        }
        .animation(Motion.swap, value: reached)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Step \(reached + 1) of \(count)")
    }
}
