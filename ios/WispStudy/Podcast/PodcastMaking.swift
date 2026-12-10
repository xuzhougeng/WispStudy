import Foundation

/// 生成播客: the podcasts this phone asked the computer to make, by library and paper, each with the task that reads its
/// events. The app keeps them, not a screen: leaving the paper (or a large screen's panes changing) leaves the making
/// going, and coming back to the paper shows how far it got. Nothing stops it on the computer. docs/dev/mobile.md,
/// "播客 on the phone".
@MainActor
@Observable
final class PodcastMakings {
    enum State: Equatable {
        /// Asked for; no turn spoken yet.
        case starting
        /// So many turns written and spoken, the sound so far this long.
        case making(turns: Int, seconds: Double)
        /// Kept as the paper's attachments on the computer: its podcasts are to be read again.
        case done(seconds: Double)
        /// Why not, as the computer or the link said it.
        case failed(PeerError)

        var running: Bool {
            switch self {
            case .starting, .making: true
            case .done, .failed: false
            }
        }
    }

    private(set) var states: [String: State] = [:]
    @ObservationIgnored private var tasks: [String: Task<Void, Never>] = [:]

    static func key(library: String, paper: String) -> String { library + "/" + paper }

    func state(library: String, paper: String) -> State? {
        states[Self.key(library: library, paper: paper)]
    }

    /// Asks the computer to make the paper's podcast. One being made already is left as it is.
    func start(peer: any Peer, library: String, paper: String) {
        let key = Self.key(library: library, paper: paper)
        if states[key]?.running == true { return }
        tasks[key]?.cancel()
        states[key] = .starting
        let events = peer.makePodcast(library: library, paper: paper)
        tasks[key] = Task { [weak self] in
            var ended = false
            for await event in events {
                guard let self else { return }
                switch event {
                case .started: break
                case .progress(let turns, let seconds): self.states[key] = .making(turns: turns, seconds: seconds)
                case .done(_, _, let seconds): self.states[key] = .done(seconds: seconds); ended = true
                case .failed(let error): self.states[key] = .failed(error); ended = true
                }
            }
            guard let self, !Task.isCancelled else { return }
            // The events ended with neither: the link gave up without a word.
            if !ended { self.states[key] = .failed(PeerError.away()) }
            self.tasks[key] = nil
        }
    }

    /// A failure said once is let go of when the paper is left: coming back, 生成播客 is offered again.
    func forgetFailure(library: String, paper: String) {
        let key = Self.key(library: library, paper: paper)
        if case .failed = states[key] { states[key] = nil }
    }

    /// The pairing ended or the demo was left: nothing more is read of any making.
    func stopAll() {
        for (_, task) in tasks { task.cancel() }
        tasks = [:]
        states = [:]
    }
}
