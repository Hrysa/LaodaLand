import Foundation
import AVFAudio
import Speech

/// Audio stays in an app-private temporary file and is deleted on finish/cancellation.
@MainActor final class SystemVoiceRecognizer: VoiceRecognizing {
    private let recognizer = CaptureFirstVoiceRecognizer(capture: SystemVoiceCapture()) {
        if #available(iOS 26, *) {
            return try await AnalyzerVoiceTranscriber.make(locale: Locale(identifier: "zh-CN"))
        }
        return LegacyVoiceTranscriber()
    }

    func start() async throws { try await recognizer.start() }
    func finish() async throws -> String { try await recognizer.finish() }
    func cancel() { recognizer.cancel() }

    static func prepareForPress() { VoiceCaptureWarmup.shared.prepareForPress() }
    static func stopWarmup() { VoiceCaptureWarmup.shared.stop() }

    /// Run once at app launch, before a recording can exist in this process.
    static func removeAbandonedRecordings() {
        let directory = FileManager.default.temporaryDirectory
        guard let files = try? FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil) else { return }
        for file in files where file.lastPathComponent.hasPrefix("laoda-voice-") && ["wav", "caf"].contains(file.pathExtension) {
            try? FileManager.default.removeItem(at: file)
        }
    }
}

/// Reserve audio resources on page entry; no tap or engine is running until pressed.
@MainActor private final class VoiceCaptureWarmup {
    static let shared = VoiceCaptureWarmup()
    private var keepingWarm = false
    private var active = false
    private var idleEngine: AVAudioEngine?

    func prepareForPress() {
        keepingWarm = true
        guard AVAudioApplication.shared.recordPermission == .granted else { return }
        do {
            try activate()
            if idleEngine == nil {
                let engine = AVAudioEngine()
                _ = engine.inputNode
                engine.prepare()
                idleEngine = engine
            }
        } catch { stop() } // A press retries and reports any actual capture error.
    }

    func takeEngine() throws -> AVAudioEngine {
        try activate()
        let engine = idleEngine ?? AVAudioEngine()
        idleEngine = nil
        return engine
    }

    func returnEngine(_ engine: AVAudioEngine) {
        if keepingWarm { idleEngine = engine }
    }

    func releaseCapture() {
        if !keepingWarm { stop() }
    }

    func stop() {
        keepingWarm = false
        idleEngine?.stop(); idleEngine = nil
        guard active else { return }
        active = false
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    private func activate() throws {
        guard !active else { return }
        let session = AVAudioSession.sharedInstance()
        try session.setCategory(.record, mode: .measurement)
        try session.setActive(true)
        active = true
    }
}

@MainActor private final class SystemVoiceCapture: VoiceCapturing {
    private var engine: AVAudioEngine?
    private var writer: VoiceAudioWriter?
    private var recordingStarted: ContinuousClock.Instant?
    private var file: URL?
    private var sessionActive = false
    #if DEBUG
    private var captureStartupSeconds: Double = 0
    #endif

    func start() async throws {
        #if DEBUG
        let requestedAt = ContinuousClock.now
        #endif
        if AVAudioApplication.shared.recordPermission != .granted {
            guard await AVAudioApplication.requestRecordPermission() else { throw VoiceInputError.microphoneDenied }
        }
        try Task.checkCancellation()
        let engine = try VoiceCaptureWarmup.shared.takeEngine()
        sessionActive = true
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { throw VoiceInputError.microphoneUnavailable }
        let file = FileManager.default.temporaryDirectory.appendingPathComponent("laoda-voice-\(UUID().uuidString).caf")
        self.file = file
        let writer = try VoiceAudioWriter(url: file, format: format)
        self.writer = writer
        try FileManager.default.setAttributes([.protectionKey: FileProtectionType.complete], ofItemAtPath: file.path)
        input.installTap(onBus: 0, bufferSize: 2048, format: format) { @Sendable buffer, _ in writer.write(buffer) }
        self.engine = engine
        engine.prepare()
        try engine.start()
        recordingStarted = .now
        #if DEBUG
        let startup = requestedAt.duration(to: .now).components
        captureStartupSeconds = Double(startup.seconds) + Double(startup.attoseconds) / 1e18
        #endif
    }

    func finish() throws -> URL {
        #if DEBUG
        let elapsed = recordingStarted?.duration(to: .now).components
        let duration = elapsed.map { Double($0.seconds) + Double($0.attoseconds) / 1e18 } ?? 0
        #endif
        let captureError = stopCapture()
        deactivateAudio()
        guard let file else { throw VoiceInputError.noSpeech }
        #if DEBUG
        writeCaptureDiagnostics(file: file, duration: duration)
        #endif
        if let captureError { throw captureError }
        guard try AVAudioFile(forReading: file).length > 0 else { throw VoiceInputError.microphoneUnavailable }
        return file
    }

    #if DEBUG
    /// Numeric capture diagnostics only; never retain or export recorded speech.
    private func writeCaptureDiagnostics(file: URL, duration: TimeInterval) {
        do {
            let audio = try AVAudioFile(forReading: file)
            let buffer = AVAudioPCMBuffer(pcmFormat: audio.processingFormat, frameCapacity: 4096)!
            var peak: Float = 0
            var energy: Double = 0
            var samples = 0
            while audio.framePosition < audio.length {
                try audio.read(into: buffer)
                guard buffer.frameLength > 0, let data = buffer.floatChannelData?[0] else { break }
                for index in 0..<Int(buffer.frameLength) {
                    let value = data[index]
                    peak = max(peak, abs(value)); energy += Double(value * value); samples += 1
                }
            }
            let metadata: [String: Any] = ["duration_seconds": duration, "frames": audio.length,
                "capture_startup_seconds": captureStartupSeconds,
                "sample_rate": audio.processingFormat.sampleRate, "peak": peak,
                "rms_db": 10 * log10(max(energy / Double(max(samples, 1)), 1e-12))]
            let json = try JSONSerialization.data(withJSONObject: metadata, options: .sortedKeys)
            try json.write(to: FileManager.default.temporaryDirectory.appendingPathComponent("laoda-voice-capture.json"), options: .atomic)
        } catch { /* Diagnostics must never block voice input. */ }
    }
    #endif

    func cancel() {
        _ = stopCapture()
        deactivateAudio()
        removeFile()
    }

    private func stopCapture() -> Error? {
        if let engine {
            engine.inputNode.removeTap(onBus: 0)
            engine.stop()
            VoiceCaptureWarmup.shared.returnEngine(engine)
        }
        engine = nil
        recordingStarted = nil
        let failure = writer?.close()
        writer = nil
        return failure
    }

    private func deactivateAudio() {
        guard sessionActive else { return }
        sessionActive = false
        VoiceCaptureWarmup.shared.releaseCapture()
    }
    private func removeFile() {
        if let file { try? FileManager.default.removeItem(at: file) }
        file = nil
    }
}

/// The audio callback and MainActor share this writer; the lock protects writes and finalization.
private final class VoiceAudioWriter: @unchecked Sendable {
    private let lock = NSLock()
    private var audio: AVAudioFile?
    private var failure: Error?

    init(url: URL, format: AVAudioFormat) throws {
        audio = try AVAudioFile(forWriting: url, settings: format.settings,
                                commonFormat: format.commonFormat, interleaved: format.isInterleaved)
    }

    func write(_ buffer: AVAudioPCMBuffer) {
        lock.lock(); defer { lock.unlock() }
        guard let audio, failure == nil else { return }
        do { try audio.write(from: buffer) } catch { failure = error }
    }

    func close() -> Error? {
        lock.lock(); defer { lock.unlock() }
        audio = nil // Close and finalize the file before opening it for recognition.
        return failure
    }
}

@available(iOS 26, *)
@MainActor private final class AnalyzerVoiceTranscriber: VoiceFileTranscribing {
    private let module: any SpeechModule
    private let analyzer: SpeechAnalyzer
    private let collect: @MainActor () async throws -> String
    private var results: Task<String, Error>?

    private init(module: any SpeechModule, collect: @escaping @MainActor () async throws -> String) {
        self.module = module
        self.analyzer = SpeechAnalyzer(modules: [module])
        self.collect = collect
    }

    static func make(locale: Locale) async throws -> AnalyzerVoiceTranscriber {
        if SpeechTranscriber.isAvailable, let supported = await SpeechTranscriber.supportedLocale(equivalentTo: locale) {
            let module = SpeechTranscriber(locale: supported, preset: .transcription)
            return AnalyzerVoiceTranscriber(module: module) {
                var final = ""
                for try await result in module.results {
                    try Task.checkCancellation()
                    if result.isFinal { final += String(result.text.characters) }
                }
                return final
            }
        }
        if let supported = await DictationTranscriber.supportedLocale(equivalentTo: locale) {
            let module = DictationTranscriber(locale: supported, preset: .shortDictation)
            return AnalyzerVoiceTranscriber(module: module) {
                var final = ""
                for try await result in module.results {
                    try Task.checkCancellation()
                    if result.isFinal { final += String(result.text.characters) }
                }
                return final
            }
        }
        throw VoiceInputError.unsupported
    }

    func prepare() async throws {
        if let installation = try await AssetInventory.assetInstallationRequest(supporting: [module]) {
            try await installation.downloadAndInstall()
        }
        try Task.checkCancellation()
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [module]) else {
            throw VoiceInputError.unsupported
        }
        try await analyzer.prepareToAnalyze(in: format)
    }

    func transcribe(_ file: URL) async throws -> String {
        let collect = self.collect
        let task = Task { try await collect() }
        results = task
        let audio = try AVAudioFile(forReading: file)
        try await analyzer.start(inputAudioFile: audio, finishAfterFile: true)
        return try await task.value
    }

    func cancel() {
        results?.cancel(); results = nil
        let analyzer = analyzer
        Task { await analyzer.cancelAndFinishNow() }
    }
}

@MainActor private final class LegacyVoiceTranscriber: VoiceFileTranscribing {
    private var recognizer: SFSpeechRecognizer?
    private var task: SFSpeechRecognitionTask?
    private var completion: CheckedContinuation<String, Error>?

    func prepare() async throws {
        let status = await withCheckedContinuation { continuation in
            SFSpeechRecognizer.requestAuthorization { continuation.resume(returning: $0) }
        }
        guard status == .authorized else { throw VoiceInputError.speechDenied }
        try Task.checkCancellation()
        guard let recognizer = SFSpeechRecognizer(locale: Locale(identifier: "zh-CN")),
              recognizer.isAvailable, recognizer.supportsOnDeviceRecognition else { throw VoiceInputError.unsupported }
        self.recognizer = recognizer
    }

    func transcribe(_ file: URL) async throws -> String {
        guard let recognizer else { throw VoiceInputError.unsupported }
        let request = SFSpeechURLRecognitionRequest(url: file)
        request.requiresOnDeviceRecognition = true
        request.shouldReportPartialResults = false
        return try await withCheckedThrowingContinuation { continuation in
            completion = continuation
            task = recognizer.recognitionTask(with: request) { [weak self] result, error in
                let text = result?.isFinal == true ? result?.bestTranscription.formattedString : nil
                let failure = error?.localizedDescription
                Task { @MainActor [weak self] in
                    guard let self, let completion = self.completion else { return }
                    if let text {
                        self.completion = nil
                        completion.resume(returning: text)
                    } else if let failure {
                        self.completion = nil
                        completion.resume(throwing: NSError(domain: "VoiceRecognition", code: 1, userInfo: [NSLocalizedDescriptionKey: failure]))
                    }
                }
            }
        }
    }

    func cancel() {
        task?.cancel(); task = nil
        completion?.resume(throwing: CancellationError()); completion = nil
    }
}
