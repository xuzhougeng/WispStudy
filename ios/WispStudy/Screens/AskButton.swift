import AVFoundation
import Speech
import SwiftUI

/// Whom the floating button asks: a library, or a paper of it.
struct AskTarget: Equatable {
    var library: String
    var paper: String?
    /// The library's name or the paper's title, said while listening and under the conversation's title.
    var title: String
}

/// The floating button at the bottom right: a tap opens a conversation, a press held talks. What was said is the
/// question, sent when the finger lifts; slid up and away, it is let go of.
struct AskButton: View {
    let target: AskTarget
    @Environment(Router.self) private var router
    @Environment(AppModel.self) private var model
    @Environment(\.inList) private var inList
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var listener = Listener()
    @State private var pressing = false
    /// The press was held past `hold`: whatever happens next, it is not a tap.
    @State private var held = false
    @State private var cancelling = false
    @State private var holdTask: Task<Void, Never>?
    @State private var denied: Listener.Refusal?

    /// How long a press is held before it talks rather than taps.
    private static let hold: Duration = .milliseconds(350)
    /// How far up the finger goes to let what was said go.
    private static let away: CGFloat = 70

    var body: some View {
        // On a large screen the list's button gives way while something is open beside it, which has its own.
        let aside = inList && router.split < router.path.count
        button
            .opacity(aside ? 0 : 1)
            .allowsHitTesting(!aside)
            .accessibilityHidden(aside)
    }

    private var button: some View {
        VStack(alignment: .trailing, spacing: 12) {
            if listener.listening {
                Hearing(target: target, words: listener.words, cancelling: cancelling)
                    .transition(.opacity.combined(with: .move(edge: .bottom)))
            }
            Image(systemName: listener.listening ? "waveform" : "bubble.left.and.text.bubble.right.fill")
                .font(.title2.weight(.semibold))
                .symbolEffect(.variableColor.iterative, isActive: listener.listening && !reduceMotion)
                .foregroundStyle(.white)
                .frame(width: 58, height: 58)
                .background(Circle().fill(cancelling ? Color.red : Palette.accent))
                .shadow(color: .black.opacity(0.18), radius: 8, y: 3)
                .scaleEffect(listener.listening ? 1.12 : (pressing ? 0.94 : 1))
                .animation(.snappy, value: listener.listening)
                .animation(.snappy, value: pressing)
                .contentShape(Circle())
                .gesture(press)
                .accessibilityElement()
                .accessibilityLabel(Text(target.paper == nil ? "问助手" : "问这篇文献"))
                .accessibilityHint(Text("按住说话，松开发送"))
                .accessibilityAddTraits(.isButton)
                .accessibilityAction { open(nil) }
                .accessibilityIdentifier("ask")
        }
        .padding(.trailing, 20)
        .padding(.bottom, 16)
        .animation(.snappy, value: listener.listening)
        .alert("用不了语音", isPresented: Binding { denied != nil } set: { if !$0 { denied = nil } }, presenting: denied) { refusal in
            if refusal.settings {
                Button("打开设置") { if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) } }
            }
            Button("好", role: .cancel) {}
        } message: { refusal in
            Text(verbatim: refusal.reason)
        }
        .onDisappear { listener.cancel() }
    }

    /// One finger down: a tap when it lifts before `hold`, talking from then on.
    private var press: some Gesture {
        DragGesture(minimumDistance: 0)
            .onChanged { drag in
                if !pressing {
                    pressing = true
                    held = false
                    holdTask = Task {
                        try? await Task.sleep(for: Self.hold)
                        guard !Task.isCancelled, pressing else { return }
                        held = true
                        UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                        // A podcast playing is paused while the question is said: the microphone takes the sound.
                        if model.player.playing { model.player.pause() }
                        if let refused = await listener.start() { denied = refused; return }
                        // The finger lifted while it was being set up (the first time, the system asks for
                        // permission first): nothing was said, so nothing is heard.
                        if !pressing { listener.cancel() }
                    }
                }
                cancelling = listener.listening && drag.translation.height < -Self.away
            }
            .onEnded { _ in
                let was = (held: held, listening: listener.listening, cancelling: cancelling)
                if !was.held { holdTask?.cancel() }
                pressing = false
                held = false
                cancelling = false
                if !was.held { open(nil); return }
                guard was.listening else { return }
                if was.cancelling { listener.cancel(); return }
                Task {
                    let said = await listener.stop()
                    guard !said.isEmpty else { return }
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    open(said)
                }
            }
    }

    private func open(_ question: String?) {
        router.push(.assistant(library: target.library, paper: target.paper, conversation: nil, title: target.title, ask: question), fromList: inList)
    }
}

/// The card over the button while it listens: whom it asks, what was heard so far, and how to send or let go.
private struct Hearing: View {
    let target: AskTarget
    let words: String
    let cancelling: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(target.paper == nil ? "问「\(target.title)」" : "问这篇文献")
                .font(.footnote.weight(.semibold))
                .foregroundStyle(.secondary)
                .lineLimit(1)
            Text(verbatim: words.isEmpty ? String(localized: "在听…") : words)
                .font(.body)
                .foregroundStyle(words.isEmpty ? .secondary : .primary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(cancelling ? "松开就不发了" : "松开发送 · 上滑取消")
                .font(.caption)
                .foregroundStyle(cancelling ? .red : .secondary)
        }
        .padding(14)
        .frame(maxWidth: 320, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 18, style: .continuous).fill(.regularMaterial))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).strokeBorder(.separator, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.12), radius: 12, y: 4)
        .accessibilityElement(children: .combine)
    }
}

/// The system's speech recognition, on the phone itself where it can be (`requiresOnDeviceRecognition`), in the
/// language the phone is set to. It hears while the button is held; nothing of it is kept.
@MainActor
@Observable
final class Listener {
    private(set) var listening = false
    private(set) var words = ""
    @ObservationIgnored private var settled = false
    @ObservationIgnored private var engine: AVAudioEngine?
    @ObservationIgnored private var request: SFSpeechAudioBufferRecognitionRequest?
    @ObservationIgnored private var task: SFSpeechRecognitionTask?

    /// Why it cannot listen, and whether 设置 is where that is changed (a permission refused).
    struct Refusal: Equatable {
        var reason: String
        var settings = false
    }

    /// Starts listening; why it cannot when it cannot.
    func start() async -> Refusal? {
        guard !listening else { return nil }
        let speech = await Self.authorize()
        guard speech == .authorized else { return Refusal(reason: String(localized: "要在「设置 › Wisp Study」里允许语音识别，才能按住说话。"), settings: true) }
        guard await AVAudioApplication.requestRecordPermission() else {
            return Refusal(reason: String(localized: "要在「设置 › Wisp Study」里允许使用麦克风，才能按住说话。"), settings: true)
        }
        guard let recognizer = SFSpeechRecognizer(locale: Locale.current) ?? SFSpeechRecognizer(), recognizer.isAvailable else {
            return Refusal(reason: String(localized: "这部手机现在听不了这种语言。"))
        }
        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        if recognizer.supportsOnDeviceRecognition { request.requiresOnDeviceRecognition = true }
        request.addsPunctuation = true
        let engine = AVAudioEngine()
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.record, mode: .measurement, options: .duckOthers)
            try session.setActive(true, options: .notifyOthersOnDeactivation)
            guard Self.feed(engine, to: request) else { return Refusal(reason: String(localized: "麦克风没能打开。")) }
            engine.prepare()
            try engine.start()
        } catch {
            return Refusal(reason: String(localized: "麦克风没能打开。"))
        }
        words = ""
        settled = false
        task = Self.recognize(request, with: recognizer) { [weak self] text, last in
            Task { @MainActor in
                if let text { self?.words = text }
                if last { self?.settled = true }
            }
        }
        self.engine = engine
        self.request = request
        listening = true
        return nil
    }

    /// Stops listening and gives what was heard: the audio is ended and the recognizer is given a moment to
    /// settle its last words, which it often still changes after the finger lifts.
    func stop() async -> String {
        guard listening else { return "" }
        engine?.stop()
        engine?.inputNode.removeTap(onBus: 0)
        request?.endAudio()
        listening = false
        for _ in 0..<10 where !settled { try? await Task.sleep(for: .milliseconds(60)) }
        let said = words.trimmingCharacters(in: .whitespacesAndNewlines)
        finish()
        return said
    }

    func cancel() { finish() }

    // The system calls these closures on queues of its own. Written in this main-actor class they would be taken
    // to run on the main thread, and Swift 6 stops the app when they do not; made here, they are not.

    nonisolated private static func authorize() async -> SFSpeechRecognizerAuthorizationStatus {
        await withCheckedContinuation { done in SFSpeechRecognizer.requestAuthorization { done.resume(returning: $0) } }
    }

    /// Sends the microphone's sound to the request; false when there is no microphone to hear (no channels).
    nonisolated private static func feed(_ engine: AVAudioEngine, to request: SFSpeechAudioBufferRecognitionRequest) -> Bool {
        let input = engine.inputNode
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { return false }
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in request.append(buffer) }
        return true
    }

    nonisolated private static func recognize(
        _ request: SFSpeechAudioBufferRecognitionRequest, with recognizer: SFSpeechRecognizer, heard: @escaping @Sendable (String?, Bool) -> Void
    ) -> SFSpeechRecognitionTask {
        recognizer.recognitionTask(with: request) { result, error in
            heard(result?.bestTranscription.formattedString, result?.isFinal == true || error != nil)
        }
    }

    private func finish() {
        engine?.stop()
        engine?.inputNode.removeTap(onBus: 0)
        request?.endAudio()
        task?.cancel()
        engine = nil
        request = nil
        task = nil
        listening = false
        words = ""
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}
