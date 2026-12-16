import AVFoundation
import Speech
import SwiftUI

@MainActor
final class Dictation: ObservableObject {
    enum Stage { case idle, requesting, recording, finishing }
    @Published private(set) var stage = Stage.idle
    @Published private(set) var transcript = ""
    @Published var error: String?
    private var token = UUID()
    private var engine: AVAudioEngine?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var recognition: SFSpeechRecognitionTask?
    private var timeout: Task<Void, Never>?
    private var original = ""
    private var selection = NSRange()
    private var recognizer: SFSpeechRecognizer?

    func start(_ session: WritingSession) {
        guard stage == .idle, let view = session.view, view.markedTextRange == nil else { return }
        guard let speech = SFSpeechRecognizer(locale: .current), speech.supportsOnDeviceRecognition else {
            error = "On-device dictation is unavailable for this language. Try the keyboard microphone."
            return
        }
        original = view.text
        selection = view.selectedRange
        let id = UUID()
        token = id
        stage = .requesting
        Task {
            let permission = await withCheckedContinuation { continuation in
                SFSpeechRecognizer.requestAuthorization { continuation.resume(returning: $0) }
            }
            guard id == token else { return }
            guard permission == .authorized, await AVAudioApplication.requestRecordPermission() else {
                if id == token { fail("Allow Speech Recognition and Microphone access in Settings.") }
                return
            }
            guard id == token, UIApplication.shared.applicationState != .background else { return }
            do { try record(speech, session, id) }
            catch { fail("Couldn’t start recording. Check your microphone and try again.") }
        }
    }

    private func record(_ speech: SFSpeechRecognizer, _ session: WritingSession, _ id: UUID) throws {
        let audio = AVAudioSession.sharedInstance()
        try audio.setCategory(.record, mode: .measurement)
        try audio.setActive(true)
        let engine = AVAudioEngine()
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else {
            try? audio.setActive(false, options: .notifyOthersOnDeactivation)
            fail("No microphone is available.")
            return
        }
        let request = SFSpeechAudioBufferRecognitionRequest()
        request.requiresOnDeviceRecognition = true
        request.shouldReportPartialResults = true
        request.addsPunctuation = DictationPreferences.automaticPunctuation
        self.engine = engine
        self.request = request
        recognizer = speech
        Self.attach(input, format, request)
        try engine.start()
        stage = .recording
        recognition = speech.recognitionTask(with: request) { [weak self] result, failure in
            let words = result?.bestTranscription.formattedString
            let final = result?.isFinal == true
            Task { @MainActor in
                guard let self, self.token == id else { return }
                if let words { self.transcript = words }
                if final { self.insert(session) }
                else if failure != nil { self.fail("Dictation stopped. Try again or check your language settings.") }
            }
        }
    }

    nonisolated private static func attach(_ input: AVAudioInputNode, _ format: AVAudioFormat,
                                           _ request: SFSpeechAudioBufferRecognitionRequest) {
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
            request.append(buffer)
        }
    }

    private func insert(_ session: WritingSession) {
        guard !transcript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            fail("No speech detected.")
            return
        }
        guard let view = session.view, view.markedTextRange == nil,
              view.text.utf8.elementsEqual(original.utf8), view.selectedRange == selection else {
            fail("The insertion point changed. Dictate again.")
            return
        }
        let words = transcript
        cancel()
        view.becomeFirstResponder()
        view.insertText(words)
        session.text?.wrappedValue = view.text
    }

    func finish() {
        guard stage == .recording else { return }
        stage = .finishing
        releaseAudio()
        request?.endAudio()
        timeout = Task {
            do { try await Task.sleep(for: .seconds(8)) } catch { return }
            fail("Dictation timed out. Try again.")
        }
    }

    private func releaseAudio() {
        guard let engine else { return }
        engine.stop()
        engine.inputNode.removeTap(onBus: 0)
        self.engine = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    private func fail(_ message: String) {
        cancel()
        error = message
    }

    func cancel() {
        token = UUID()
        timeout?.cancel()
        timeout = nil
        releaseAudio()
        recognition?.cancel()
        recognition = nil
        request = nil
        recognizer = nil
        original = ""
        transcript = ""
        stage = .idle
    }
}
