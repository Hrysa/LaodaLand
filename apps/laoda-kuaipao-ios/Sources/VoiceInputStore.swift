import Foundation
import Observation
import LaodaCore

@MainActor protocol VoiceRecognizing: AnyObject {
    func start() async throws
    func finish() async throws -> String
    func cancel()
}

@MainActor protocol VoiceCapturing: AnyObject {
    func start() async throws
    func finish() throws -> URL
    func cancel()
}

@MainActor protocol VoiceFileTranscribing: AnyObject {
    func prepare() async throws
    func transcribe(_ file: URL) async throws -> String
    func cancel()
}

/// Capture never waits for language assets or recognition-model initialization.
@MainActor final class CaptureFirstVoiceRecognizer: VoiceRecognizing {
    private let capture: any VoiceCapturing
    private let makeTranscriber: @MainActor () async throws -> any VoiceFileTranscribing
    private var preparation: Task<Void, Error>?
    private var transcriber: (any VoiceFileTranscribing)?
    private var session: UUID?

    init(capture: any VoiceCapturing,
         makeTranscriber: @escaping @MainActor () async throws -> any VoiceFileTranscribing) {
        self.capture = capture
        self.makeTranscriber = makeTranscriber
    }

    func start() async throws {
        let id = UUID()
        session = id
        do {
            try await capture.start()
            try Task.checkCancellation()
            guard session == id else { throw CancellationError() }
            preparation = Task(priority: .utility) {
                let backend = try await makeTranscriber()
                do {
                    try Task.checkCancellation()
                    guard session == id else { throw CancellationError() }
                    transcriber = backend
                    try await backend.prepare()
                    try Task.checkCancellation()
                } catch {
                    backend.cancel()
                    throw error
                }
            }
        } catch {
            cancel()
            throw error
        }
    }

    func finish() async throws -> String {
        defer { cancel() }
        // Stop and finalize capture immediately, even if model preparation is pending.
        let file = try capture.finish()
        guard let preparation else { throw CancellationError() }
        try await preparation.value
        try Task.checkCancellation()
        guard let transcriber else { throw CancellationError() }
        return try await transcriber.transcribe(file)
    }

    func cancel() {
        session = nil
        preparation?.cancel(); preparation = nil
        transcriber?.cancel(); transcriber = nil
        capture.cancel()
    }
}

@MainActor @Observable final class VoiceInputStore {
    enum Phase { case idle, preparing, recording, recognizing, sending }
    private(set) var phase = Phase.idle
    private(set) var transcript = ""
    private(set) var message: String?
    private(set) var errorMessage: String?
    private(set) var receipt: InstructionReceipt?
    @ObservationIgnored private let makeRecognizer: @MainActor () -> any VoiceRecognizing
    @ObservationIgnored private let recordingLimit: Duration
    @ObservationIgnored private let recognitionLimit: Duration
    @ObservationIgnored private var recognizer: (any VoiceRecognizing)?
    @ObservationIgnored private var operation: Task<Void, Never>?
    @ObservationIgnored private var timeout: Task<Void, Never>?
    @ObservationIgnored private var session: UUID?
    @ObservationIgnored private var destination = ""
    @ObservationIgnored private var send: (@MainActor (String, String) async throws -> InstructionReceipt)?

    init(recordingLimit: Duration = .seconds(60), recognitionLimit: Duration = .seconds(20),
         makeRecognizer: @escaping @MainActor () -> any VoiceRecognizing) {
        self.recordingLimit = recordingLimit
        self.recognitionLimit = recognitionLimit
        self.makeRecognizer = makeRecognizer
    }

    func start(destination: String, send: @escaping @MainActor (String, String) async throws -> InstructionReceipt) {
        guard phase == .idle else { return }
        let id = UUID()
        let recognizer = makeRecognizer()
        session = id
        self.recognizer = recognizer
        self.destination = destination
        self.send = send
        transcript = ""; message = nil; errorMessage = nil; receipt = nil
        phase = .preparing
        operation = Task {
            do {
                try await recognizer.start()
                try Task.checkCancellation()
                guard session == id else { recognizer.cancel(); return }
                phase = .recording
                timeout = Task {
                    do { try await Task.sleep(for: recordingLimit) } catch { return }
                    guard session == id, phase == .recording else { return }
                    finishAndSend()
                }
            } catch {
                guard session == id else { return }
                finishSession(error: error.localizedDescription)
            }
        }
    }

    /// Releasing during preparation must never start a recording later.
    func release() {
        switch phase {
        case .preparing: cancel()
        case .recording: finishAndSend()
        default: break
        }
    }

    func finishAndSend() {
        guard phase == .recording, let id = session, let recognizer, let send else { return }
        phase = .recognizing
        timeout?.cancel()
        timeout = Task {
            do { try await Task.sleep(for: recognitionLimit) } catch { return }
            guard session == id, phase == .recognizing else { return }
            operation?.cancel()
            finishSession(error: "语音识别超时，请重试。")
        }
        let target = destination
        operation = Task {
            do {
                let text = try await recognizer.finish().trimmingCharacters(in: .whitespacesAndNewlines)
                try Task.checkCancellation()
                guard session == id else { return }
                timeout?.cancel()
                guard !text.isEmpty else { throw VoiceInputError.noSpeech }
                transcript = text
                phase = .sending
                let result = try await send(text, target)
                guard session == id else { return }
                receipt = result
                message = result.message
                finishSession()
            } catch {
                guard session == id else { return }
                finishSession(error: error.localizedDescription)
            }
        }
    }

    func cancel() {
        guard phase != .idle else { return }
        let wasSending = phase == .sending
        operation?.cancel()
        finishSession()
        message = wasSending ? "已停止等待；指令可能已送达中枢。" : "已取消，本次未发送。"
    }

    private func finishSession(error: String? = nil) {
        session = nil
        timeout?.cancel(); timeout = nil
        recognizer?.cancel(); recognizer = nil
        send = nil
        phase = .idle
        if let error { errorMessage = error }
    }
}

enum VoiceInputError: LocalizedError {
    case microphoneDenied, speechDenied, unsupported, microphoneUnavailable, noSpeech
    var errorDescription: String? {
        switch self {
        case .microphoneDenied: "请在 iPhone 设置中允许牢大快跑使用麦克风。"
        case .speechDenied: "请在 iPhone 设置中允许牢大快跑使用语音识别。"
        case .unsupported: "当前设备未提供可用的中文离线识别，请安装语言资源或稍后重试。"
        case .microphoneUnavailable: "麦克风暂时无法使用，请结束其他录音后重试。"
        case .noSpeech: "没有识别到语音，本次未发送。"
        }
    }
}
