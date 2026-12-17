import Foundation
import Testing
import LaodaCore
@testable import LaodaRemoteState

@MainActor private final class FakeVoiceRecognizer: VoiceRecognizing {
    var result = "打开客厅灯"
    var startError: Error?
    var holdStart = false
    var holdFinish = false
    var startGate: CheckedContinuation<Void, Never>?
    var finishGate: CheckedContinuation<Void, Never>?
    var finishes = 0
    var cancellations = 0
    func start() async throws {
        if let startError { throw startError }
        if holdStart { await withCheckedContinuation { startGate = $0 } }
    }
    func finish() async throws -> String {
        finishes += 1
        if holdFinish { await withCheckedContinuation { finishGate = $0 } }
        return result
    }
    func cancel() { cancellations += 1 }
}

@MainActor private func waitFor(_ predicate: () -> Bool) async throws {
    let deadline = ContinuousClock.now.advanced(by: .seconds(3))
    while !predicate() {
        guard ContinuousClock.now < deadline else { throw VoiceInputError.noSpeech }
        try await Task.sleep(for: .milliseconds(5))
    }
}
private func receipt(_ text: String) throws -> InstructionReceipt {
    try JSONDecoder().decode(InstructionReceipt.self, from: JSONSerialization.data(withJSONObject: [
        "id": "receipt", "instruction": text, "source": "voice", "status": "received",
        "execution_status": "not_configured", "received_at": 1, "message": "已收到，本次未执行"
    ]))
}

@MainActor private final class FakeVoiceCapture: VoiceCapturing {
    var recording = false
    var finishes = 0
    var cleaned = false
    let file = URL(fileURLWithPath: "/tmp/voice-input-test.caf")
    func start() async throws { recording = true; cleaned = false }
    func finish() throws -> URL { recording = false; finishes += 1; return file }
    func cancel() { recording = false; cleaned = true }
}

@MainActor private final class SlowVoiceTranscriber: VoiceFileTranscribing {
    var gate: CheckedContinuation<Void, Never>?
    var failure: Error?
    var transcribed: URL?
    var cancellations = 0
    func prepare() async throws {
        await withCheckedContinuation { gate = $0 }
        if let failure { throw failure }
    }
    func transcribe(_ file: URL) async throws -> String { transcribed = file; return "这是语音测试" }
    func cancel() { cancellations += 1 }
    func ready() { gate?.resume(); gate = nil }
}

@MainActor @Suite struct CaptureFirstVoiceTests {
    @Test func recordsBeforeModelReadyAndStopsImmediatelyOnRelease() async throws {
        let capture = FakeVoiceCapture()
        let transcriber = SlowVoiceTranscriber()
        let recognizer = CaptureFirstVoiceRecognizer(capture: capture) { transcriber }
        let store = VoiceInputStore { recognizer }
        var sent: [String] = []
        store.start(destination: "hub") { text, _ in sent.append(text); return try receipt(text) }
        try await waitFor { store.phase == .recording && transcriber.gate != nil }
        #expect(capture.recording)
        store.release()
        try await waitFor { capture.finishes == 1 }
        #expect(!capture.recording && !capture.cleaned)
        #expect(store.phase == .recognizing && sent.isEmpty && transcriber.transcribed == nil)
        transcriber.ready()
        try await waitFor { store.phase == .idle }
        #expect(sent == ["这是语音测试"])
        #expect(transcriber.transcribed == capture.file && capture.cleaned)
    }

    @Test func cancellingWhileModelLoadsCleansCaptureAndPreventsLateSubmission() async throws {
        let capture = FakeVoiceCapture()
        let transcriber = SlowVoiceTranscriber()
        let recognizer = CaptureFirstVoiceRecognizer(capture: capture) { transcriber }
        let store = VoiceInputStore { recognizer }
        var sends = 0
        store.start(destination: "hub") { text, _ in sends += 1; return try receipt(text) }
        try await waitFor { store.phase == .recording && transcriber.gate != nil }
        store.cancel()
        #expect(!capture.recording && capture.cleaned)
        transcriber.ready()
        try await Task.sleep(for: .milliseconds(25))
        #expect(store.phase == .idle && sends == 0 && transcriber.transcribed == nil)
        #expect(transcriber.cancellations > 0)
    }

    @Test func failedPreparationAfterReleaseDoesNotSendAndDeletesAudio() async throws {
        let capture = FakeVoiceCapture()
        let transcriber = SlowVoiceTranscriber()
        transcriber.failure = VoiceInputError.unsupported
        let recognizer = CaptureFirstVoiceRecognizer(capture: capture) { transcriber }
        let store = VoiceInputStore { recognizer }
        var sends = 0
        store.start(destination: "hub") { text, _ in sends += 1; return try receipt(text) }
        try await waitFor { store.phase == .recording && transcriber.gate != nil }
        store.release()
        try await waitFor { capture.finishes == 1 }
        transcriber.ready()
        try await waitFor { store.phase == .idle }
        #expect(sends == 0 && capture.cleaned && store.errorMessage != nil)
    }
}

@MainActor @Suite struct VoiceInputTests {
    @Test func finalTextIsSentExactlyOnceAndDoesNotClaimExecution() async throws {
        let recognizer = FakeVoiceRecognizer()
        recognizer.result = "  打开客厅灯。  "
        let store = VoiceInputStore { recognizer }
        var sent: [(String, String)] = []
        store.start(destination: "http://hub-one.local") { text, address in
            sent.append((text, address)); return try receipt(text)
        }
        try await waitFor { store.phase == .recording }
        #expect(sent.isEmpty)
        store.release(); store.release()
        try await waitFor { store.phase == .idle }
        #expect(recognizer.finishes == 1 && sent.count == 1)
        #expect(sent.first?.0 == "打开客厅灯。")
        #expect(sent.first?.1 == "http://hub-one.local")
        #expect(store.receipt?.executionStatus == "not_configured")
    }

    @Test func releasedPreparationCannotStartOrSendLater() async throws {
        let recognizer = FakeVoiceRecognizer()
        recognizer.holdStart = true
        let store = VoiceInputStore { recognizer }
        var sends = 0
        store.start(destination: "old-hub") { text, _ in sends += 1; return try receipt(text) }
        try await waitFor { recognizer.startGate != nil }
        store.release()
        recognizer.startGate?.resume(); recognizer.startGate = nil
        try await Task.sleep(for: .milliseconds(25))
        #expect(store.phase == .idle && sends == 0)
        #expect(recognizer.cancellations > 0)
    }

    @Test func lateRecognitionAfterCancellationIsNeverSubmitted() async throws {
        let recognizer = FakeVoiceRecognizer()
        recognizer.holdFinish = true
        let store = VoiceInputStore { recognizer }
        var sends = 0
        store.start(destination: "old-hub") { text, _ in sends += 1; return try receipt(text) }
        try await waitFor { store.phase == .recording }
        store.finishAndSend()
        try await waitFor { recognizer.finishGate != nil }
        store.cancel()
        recognizer.finishGate?.resume(); recognizer.finishGate = nil
        try await Task.sleep(for: .milliseconds(25))
        #expect(sends == 0 && store.transcript.isEmpty)
    }

    @Test func silenceAndPermissionDenialDoNotSendRequests() async throws {
        for denied in [false, true] {
            let recognizer = FakeVoiceRecognizer()
            recognizer.result = "  \n "
            recognizer.startError = denied ? VoiceInputError.microphoneDenied : nil
            let store = VoiceInputStore { recognizer }
            var sends = 0
            store.start(destination: "hub") { text, _ in sends += 1; return try receipt(text) }
            try await waitFor { store.phase != .preparing }
            if !denied { store.finishAndSend() }
            try await waitFor { store.phase == .idle }
            #expect(sends == 0 && store.errorMessage != nil)
        }
    }

    @Test func failedSubmissionKeepsTranscriptAndDoesNotRetry() async throws {
        let recognizer = FakeVoiceRecognizer()
        let store = VoiceInputStore { recognizer }
        var sends = 0
        store.start(destination: "hub") { _, _ in sends += 1; throw URLError(.timedOut) }
        try await waitFor { store.phase == .recording }
        store.finishAndSend()
        try await waitFor { store.phase == .idle }
        #expect(sends == 1 && store.transcript == recognizer.result)
        #expect(store.receipt == nil && store.errorMessage != nil)
    }

    @Test func recordingLimitFinalizesAndSendsOnce() async throws {
        let recognizer = FakeVoiceRecognizer()
        let store = VoiceInputStore(recordingLimit: .milliseconds(25)) { recognizer }
        var sends = 0
        store.start(destination: "hub") { text, _ in sends += 1; return try receipt(text) }
        try await waitFor { store.phase == .idle }
        #expect(sends == 1 && recognizer.finishes == 1)
    }

    @Test func stalledRecognitionTimesOutWithoutSubmitting() async throws {
        let recognizer = FakeVoiceRecognizer()
        recognizer.holdFinish = true
        let store = VoiceInputStore(recognitionLimit: .milliseconds(25)) { recognizer }
        var sends = 0
        store.start(destination: "hub") { text, _ in sends += 1; return try receipt(text) }
        try await waitFor { store.phase == .recording }
        store.finishAndSend()
        try await waitFor { store.phase == .idle }
        recognizer.finishGate?.resume(); recognizer.finishGate = nil
        #expect(sends == 0 && store.errorMessage?.contains("超时") == true)
    }
}
