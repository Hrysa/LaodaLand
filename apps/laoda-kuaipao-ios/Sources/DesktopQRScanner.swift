import AVFoundation
import SwiftUI

struct DesktopQRScanner: UIViewControllerRepresentable {
    var guideText = "将电视上的二维码对准取景框"
    let result: (String) -> Void

    func makeUIViewController(context: Context) -> QRScannerController {
        QRScannerController(guideText: guideText, result: result)
    }
    func updateUIViewController(_ controller: QRScannerController, context: Context) {}
}

@MainActor
final class QRScannerController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    private let result: (String) -> Void
    private let camera = QRCamera()
    private let status = UILabel()
    private let guide = UIView()
    private let preview = QRPreviewView()
    private var receivedCode = false
    private var visible = false
    private var previewCheck: Task<Void, Never>?
    private var cameraEvents: [NSObjectProtocol] = []

    private let guideText: String

    init(guideText: String, result: @escaping (String) -> Void) {
        self.guideText = guideText
        self.result = result
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { nil }

    override func loadView() { view = preview }

    override func viewDidLoad() {
        super.viewDidLoad()
        preview.backgroundColor = .black
        preview.videoLayer.videoGravity = .resizeAspectFill
        preview.videoLayer.session = camera.session
        camera.output.setMetadataObjectsDelegate(self, queue: .main)

        guide.layer.borderColor = UIColor.white.withAlphaComponent(0.65).cgColor
        guide.layer.borderWidth = 1.5
        guide.layer.cornerRadius = 18
        guide.isUserInteractionEnabled = false
        status.textColor = .white
        status.backgroundColor = UIColor.black.withAlphaComponent(0.85)
        status.layer.cornerRadius = 12
        status.clipsToBounds = true
        status.textAlignment = .center
        status.numberOfLines = 0
        status.font = .preferredFont(forTextStyle: .subheadline)
        for item in [guide, status] {
            item.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(item)
        }
        let safe = view.safeAreaLayoutGuide
        NSLayoutConstraint.activate([
            guide.centerXAnchor.constraint(equalTo: safe.centerXAnchor), guide.centerYAnchor.constraint(equalTo: safe.centerYAnchor),
            guide.widthAnchor.constraint(equalTo: safe.widthAnchor, multiplier: 0.68), guide.heightAnchor.constraint(equalTo: guide.widthAnchor),
            status.topAnchor.constraint(equalTo: guide.bottomAnchor, constant: 18),
            status.leadingAnchor.constraint(equalTo: safe.leadingAnchor, constant: 20),
            status.trailingAnchor.constraint(equalTo: safe.trailingAnchor, constant: -20),
            status.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
        ])
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        visible = true
        registerCameraEvents()
        showStatus("正在打开相机…")
        camera.start { [weak self] running in
            guard let self, self.visible else { return }
            if running { self.checkPreview() }
            else { self.showStatus("相机未能开启。关闭扫码页后重试。") }
        }
    }

    override func viewWillDisappear(_ animated: Bool) {
        visible = false
        previewCheck?.cancel()
        cameraEvents.forEach(NotificationCenter.default.removeObserver)
        cameraEvents.removeAll()
        camera.stop()
        super.viewWillDisappear(animated)
    }

    private func registerCameraEvents() {
        let center = NotificationCenter.default
        cameraEvents.append(center.addObserver(forName: AVCaptureSession.wasInterruptedNotification,
                                               object: camera.session, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.previewCheck?.cancel()
                self?.showStatus("相机暂时不可用。请关闭正在使用相机的应用，或稍后重试。")
            }
        })
        cameraEvents.append(center.addObserver(forName: AVCaptureSession.interruptionEndedNotification,
                                               object: camera.session, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.checkPreview() }
        })
        cameraEvents.append(center.addObserver(forName: AVCaptureSession.runtimeErrorNotification,
                                               object: camera.session, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.previewCheck?.cancel()
                self?.showStatus("相机预览出错。关闭扫码页后重试。")
            }
        })
    }

    private func showStatus(_ message: String) {
        status.text = message
    }

    private func checkPreview() {
        guard visible else { return }
        previewCheck?.cancel()
        previewCheck = Task { [weak self] in
            for _ in 0..<16 {
                guard let self, self.visible else { return }
                if self.preview.videoLayer.isPreviewing {
                    if let connection = self.preview.videoLayer.connection, connection.isVideoRotationAngleSupported(90) {
                        connection.videoRotationAngle = 90
                    }
                    self.showStatus(self.guideText)
                    return
                }
                do { try await Task.sleep(for: .milliseconds(150)) } catch { return }
            }
            self?.showStatus("相机没有显示预览。关闭扫码页后重试。")
        }
    }

    nonisolated func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput metadataObjects: [AVMetadataObject],
                                    from connection: AVCaptureConnection) {
        guard let value = metadataObjects.lazy.compactMap({ ($0 as? AVMetadataMachineReadableCodeObject)?.stringValue }).first else { return }
        // This delegate is registered on the main queue.
        MainActor.assumeIsolated {
            guard visible, !receivedCode else { return }
            receivedCode = true
            result(value)
        }
    }
}

private final class QRPreviewView: UIView {
    override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
    var videoLayer: AVCaptureVideoPreviewLayer { layer as! AVCaptureVideoPreviewLayer }
}

/// All session setup and start/stop calls run on the same serial queue.
private final class QRCamera: @unchecked Sendable {
    let session = AVCaptureSession()
    let output = AVCaptureMetadataOutput()
    private let queue = DispatchQueue(label: "com.laoda.desktop.qr-camera", qos: .userInitiated)
    private var configured = false

    func start(completion: @escaping @MainActor @Sendable (Bool) -> Void) {
        queue.async {
            if !self.configured { self.configured = self.configure() }
            if self.configured && !self.session.isRunning { self.session.startRunning() }
            let running = self.session.isRunning
            Task { @MainActor in completion(running) }
        }
    }

    func stop() {
        queue.async { if self.session.isRunning { self.session.stopRunning() } }
    }

    private func configure() -> Bool {
        guard let device = AVCaptureDevice.default(.builtInWideAngleCamera, for: .video, position: .back),
              let input = try? AVCaptureDeviceInput(device: device) else { return false }
        session.beginConfiguration()
        defer { session.commitConfiguration() }
        if session.canSetSessionPreset(.hd1280x720) { session.sessionPreset = .hd1280x720 }
        guard session.canAddInput(input) else { return false }
        session.addInput(input)
        guard session.canAddOutput(output) else { session.removeInput(input); return false }
        session.addOutput(output)
        guard output.availableMetadataObjectTypes.contains(.qr) else {
            session.removeOutput(output); session.removeInput(input); return false
        }
        output.metadataObjectTypes = [.qr]
        return true
    }
}
