import AVFoundation
import CoreImage
import SwiftUI
import UIKit

/// The scanner: the camera full screen, a reticle in the upper middle with the rest
/// dimmed, what to do above and below it, and the ways out.
///
/// It is always dark, whatever the phone's appearance, so it uses the dark tokens. Every
/// code it sees goes to `AppModel.scanned`, which also takes pasted codes. When that
/// refuses one, the reason is shown here and scanning goes on.
struct ScannerView: View {
    @ObservedObject var model: AppModel
    /// The camera may be used. False while iOS is still asking the person.
    let live: Bool
    let paste: () -> Void
    @State private var torch = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ZStack {
            GeometryReader { geometry in
                let side = min(geometry.size.width - 96, 280)
                let hole = CGRect(x: (geometry.size.width - side) / 2, y: geometry.size.height * 0.44 - side / 2, width: side, height: side)
                let wide = geometry.size.width - 2 * Theme.margin
                ZStack(alignment: .topLeading) {
                    feed
                        .frame(width: geometry.size.width, height: geometry.size.height)
                        .clipped()
                    Dimming(hole: hole)
                        .fill(Color.black.opacity(0.6), style: FillStyle(eoFill: true))
                    Reticle()
                        .stroke(Color.white, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                        .frame(width: side, height: side)
                        .overlay(alignment: .top) {
                            DisplayText("Scan the code on your computer", size: 26, color: .white, centred: true)
                                .frame(width: wide)
                                .alignmentGuide(.top) { $0[.bottom] + 26 }
                        }
                        .overlay(alignment: .bottom) {
                            Sentence([.plain("Run "), .chip("farloop pair"), .plain(", or choose Pair a phone from the menu bar icon.")], style: .body, color: Color.white.opacity(0.85), chipSize: 13.5, chipFill: Color.white.opacity(0.16), centred: true)
                                .frame(width: wide)
                                .alignmentGuide(.bottom) { $0[.top] - 22 }
                        }
                        .offset(x: hole.minX, y: hole.minY)
                }
            }
            .ignoresSafeArea()

            VStack(spacing: 12) {
                HStack {
                    RoundButton(symbol: "xmark", label: "Close", overCamera: true, action: model.closePairing)
                    Spacer()
                    if hasTorch {
                        RoundButton(symbol: torch ? "flashlight.on.fill" : "flashlight.off.fill", label: "Flashlight", overCamera: true, lit: torch) { torch.toggle() }
                            .accessibilityValue(torch ? "On" : "Off")
                    }
                }
                Spacer()
                if let note = model.scanNote {
                    WarningBox(verbatim: note)
                        // The camera's picture can be anything: the box gets a ground of its own.
                        .background(Color.black.opacity(0.7), in: RoundedRectangle(cornerRadius: 20, style: .continuous))
                        // Another refusal is another box: one fades out, the next comes in.
                        .id(note)
                        .transition(Motion.block(still: reduceMotion))
                }
                Button("Paste a code instead", action: paste)
                    .buttonStyle(QuietButtonStyle(color: .white))
            }
            .padding(.horizontal, Theme.margin)
            .padding(.top, 22)
            .padding(.bottom, Theme.bottom)
            .ignoresSafeArea(.container, edges: .bottom)
            // `reveal`: the note comes in above the button and goes again.
            .animation(Motion.room(opening: model.scanNote != nil, still: reduceMotion), value: model.scanNote)
        }
        .background(Color.black.ignoresSafeArea())
        .environment(\.colorScheme, .dark)
        .task(id: model.scanNotes) {
            // A refusal stays for a few seconds after the last time its code was seen.
            guard model.scanNote != nil else { return }
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled { model.clearScanNote() }
        }
    }

    @ViewBuilder private var feed: some View {
        #if DEBUG
        if let path = DebugArguments.scanImage {
            StandInFeed(path: path) { model.scanned($0) }
        } else {
            camera
        }
        #else
        camera
        #endif
    }

    @ViewBuilder private var camera: some View {
        if live {
            QRScanner(torch: torch) { model.scanned($0) }
                .accessibilityLabel("Camera")
        } else {
            Color.black
        }
    }

    private var hasTorch: Bool {
        #if DEBUG
        // The picture has no flashlight, but the button belongs in the picture of the screen.
        if DebugArguments.scanImage != nil { return true }
        #endif
        return live && AVCaptureDevice.default(for: .video)?.hasTorch == true
    }
}

/// The whole screen with a rounded square left out of it.
private struct Dimming: Shape {
    let hole: CGRect

    func path(in rect: CGRect) -> Path {
        var path = Path(rect)
        path.addRoundedRect(in: hole, cornerSize: CGSize(width: Reticle.radius, height: Reticle.radius), style: .circular)
        return path
    }
}

/// The reticle: the four corners of a rounded square, radius 32, each with a short
/// straight run on either side. Drawn just inside the hole's edge.
private struct Reticle: Shape {
    static let radius: CGFloat = 32
    /// How far each corner runs on along the sides.
    static let run: CGFloat = 22

    func path(in rect: CGRect) -> Path {
        let box = rect.insetBy(dx: 1.5, dy: 1.5)
        let radius = Self.radius - 1.5
        let reach = radius + Self.run
        var path = Path()
        // Top left, then clockwise.
        path.move(to: CGPoint(x: box.minX, y: box.minY + reach))
        path.addLine(to: CGPoint(x: box.minX, y: box.minY + radius))
        path.addArc(center: CGPoint(x: box.minX + radius, y: box.minY + radius), radius: radius, startAngle: .degrees(180), endAngle: .degrees(270), clockwise: false)
        path.addLine(to: CGPoint(x: box.minX + reach, y: box.minY))

        path.move(to: CGPoint(x: box.maxX - reach, y: box.minY))
        path.addLine(to: CGPoint(x: box.maxX - radius, y: box.minY))
        path.addArc(center: CGPoint(x: box.maxX - radius, y: box.minY + radius), radius: radius, startAngle: .degrees(270), endAngle: .degrees(360), clockwise: false)
        path.addLine(to: CGPoint(x: box.maxX, y: box.minY + reach))

        path.move(to: CGPoint(x: box.maxX, y: box.maxY - reach))
        path.addLine(to: CGPoint(x: box.maxX, y: box.maxY - radius))
        path.addArc(center: CGPoint(x: box.maxX - radius, y: box.maxY - radius), radius: radius, startAngle: .degrees(0), endAngle: .degrees(90), clockwise: false)
        path.addLine(to: CGPoint(x: box.maxX - reach, y: box.maxY))

        path.move(to: CGPoint(x: box.minX + reach, y: box.maxY))
        path.addLine(to: CGPoint(x: box.minX + radius, y: box.maxY))
        path.addArc(center: CGPoint(x: box.minX + radius, y: box.maxY - radius), radius: radius, startAngle: .degrees(90), endAngle: .degrees(180), clockwise: false)
        path.addLine(to: CGPoint(x: box.minX, y: box.maxY - reach))
        return path
    }
}

// MARK: Camera

/// A live camera view that reports the text of each QR code it sees.
private struct QRScanner: UIViewRepresentable {
    let torch: Bool
    let onCode: (String) -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(onCode: onCode)
    }

    func makeUIView(context: Context) -> CameraView {
        let view = CameraView()
        view.backgroundColor = .black
        view.preview.videoGravity = .resizeAspectFill
        view.preview.session = context.coordinator.session
        // The picture comes a moment after the screen: it fades in over the black that
        // is already there (`swap`), instead of cutting in.
        view.alpha = 0
        context.coordinator.onRunning = { [weak view] in
            UIView.animate(withDuration: Motion.swapSeconds, delay: 0, options: [.curveEaseInOut, .allowUserInteraction]) { view?.alpha = 1 }
        }
        context.coordinator.start()
        return view
    }

    func updateUIView(_ view: CameraView, context: Context) {
        context.coordinator.onCode = onCode
        context.coordinator.light(torch)
    }

    static func dismantleUIView(_ view: CameraView, coordinator: Coordinator) {
        coordinator.stop()
    }

    final class CameraView: UIView {
        override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
        var preview: AVCaptureVideoPreviewLayer { layer as! AVCaptureVideoPreviewLayer }
    }

    final class Coordinator: NSObject, AVCaptureMetadataOutputObjectsDelegate {
        let session = AVCaptureSession()
        var onCode: (String) -> Void
        /// Called on the main thread once the camera has been started.
        var onRunning: (() -> Void)?
        private let queue = DispatchQueue(label: "dev.farloop.ios.camera")
        private var quietUntil = Date.distantPast
        private var lit = false

        init(onCode: @escaping (String) -> Void) {
            self.onCode = onCode
        }

        func start() {
            queue.async { [self] in
                if session.inputs.isEmpty {
                    guard let camera = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: camera), session.canAddInput(input) else { return }
                    let output = AVCaptureMetadataOutput()
                    guard session.canAddOutput(output) else { return }
                    session.addInput(input)
                    session.addOutput(output)
                    output.setMetadataObjectsDelegate(self, queue: .main)
                    // QR codes only, and only after the output has joined the session.
                    output.metadataObjectTypes = [.qr]
                }
                session.startRunning()
                DispatchQueue.main.async { [self] in onRunning?() }
            }
        }

        func stop() {
            queue.async { [self] in
                set(torch: false)
                session.stopRunning()
            }
        }

        /// Turns the flashlight on or off, if this camera has one.
        func light(_ on: Bool) {
            guard on != lit else { return }
            lit = on
            queue.async { [self] in set(torch: on) }
        }

        private func set(torch on: Bool) {
            guard let camera = (session.inputs.first as? AVCaptureDeviceInput)?.device, camera.hasTorch, camera.isTorchAvailable else { return }
            guard (try? camera.lockForConfiguration()) != nil else { return }
            camera.torchMode = on ? .on : .off
            camera.unlockForConfiguration()
        }

        func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject], from connection: AVCaptureConnection) {
            // A code stays in view for many frames: report one, then look away for two seconds.
            guard Date() >= quietUntil, let text = objects.lazy.compactMap({ ($0 as? AVMetadataMachineReadableCodeObject)?.stringValue }).first else { return }
            quietUntil = Date().addingTimeInterval(2)
            onCode(text)
        }
    }
}

#if DEBUG
/// A picture standing in for the camera, where there is none (the simulator). It is
/// shown where the camera's picture would be, the QR code in it is read after
/// `-scanDelay` seconds, and the text is reported the way the camera reports one: again
/// and again for as long as the scanner is up, two seconds apart.
private struct StandInFeed: View {
    let path: String
    let onCode: (String) -> Void

    var body: some View {
        Group {
            if let picture = UIImage(contentsOfFile: path) {
                Image(uiImage: picture)
                    .resizable()
                    .scaledToFill()
            } else {
                Color.black
            }
        }
        .accessibilityHidden(true)
        .task {
            let text = Self.code(in: path)
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(max(DebugArguments.scanDelay, 0.2)))
                guard !Task.isCancelled, let text else { continue }
                onCode(text)
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }

    private static func code(in path: String) -> String? {
        guard let picture = CIImage(contentsOf: URL(fileURLWithPath: path)) else { return nil }
        let detector = CIDetector(ofType: CIDetectorTypeQRCode, context: nil, options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])
        return detector?.features(in: picture).lazy.compactMap { ($0 as? CIQRCodeFeature)?.messageString }.first
    }
}
#endif
