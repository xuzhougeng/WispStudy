import CoreSpotlight
import SwiftUI
import UserNotifications

@main
struct WispStudyApp: App {
    @State private var model: AppModel
    @Environment(\.scenePhase) private var phase
    /// Kept for as long as the app runs: the notification center holds its delegate weakly.
    private static let delegate = NoticeDelegate()

    init() {
        let model = AppModel()
        _model = State(initialValue: model)
        Self.delegate.model = model
        UNUserNotificationCenter.current().delegate = Self.delegate
    }

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                .onOpenURL { model.open($0) }
                .onContinueUserActivity(CSSearchableItemActionType) { model.searched = Spotlight.opened($0) }
                .tint(Palette.accent)
        }
        .onChange(of: phase) { _, phase in
            model.active = phase == .active
            if phase == .background, model.mode == .paired { Notices.scheduleRefresh() }
            if phase == .active { Task { await model.notices.lookAllowed() } }
        }
        // While the app is not open, the system wakes it now and then: one look at the relay for notices.
        .backgroundTask(.appRefresh(Notices.refreshTask)) {
            Notices.scheduleRefresh()
            await model.lookForNotices()
        }
    }
}

/// What the app is showing: the welcome screen, the demo, or a paired computer.
@MainActor
@Observable
final class AppModel {
    enum Mode: Equatable {
        case welcome
        case demo
        case paired
    }

    private(set) var mode: Mode = .welcome
    private(set) var peer: (any Peer)?
    private(set) var pairing: Pairing?
    /// The computer's name and libraries, from its `hello`: said once per connection (a launch, a pairing),
    /// and again only when the person asks (the shelf pulled, 再试一次). What it said last stays while the
    /// computer or the relay is away.
    private(set) var greeting: Load<Hello> = .loading
    var hello: Hello? { greeting.value }
    /// What a question may carry to this computer besides its words: the demo's bounds, the computer's own, or nil
    /// for a computer of an earlier build (or one not heard from yet), to which nothing but words is sent.
    var takes: Takes? { mode == .demo ? .demo : hello?.takes }
    private var greetingTask: Task<Void, Never>?
    var presence: Presence = .connecting
    /// How the computer is reached now (设置): nil until the relay is chosen, and for the demo.
    private(set) var reach: Reach?
    /// A pairing link opened from outside (a QR code read by the Camera app, a tapped link) waiting for a yes.
    var offeredLink: PairingLink?
    /// A sentence the welcome screen shows once: why a link was not taken, or that the pairing ended.
    var notice: String?
    /// A paper found in the system's search (Spotlight) and tapped, for the shelf to open.
    var searched: OpenLink?
    private var presenceTask: Task<Void, Never>?
    private var reachTask: Task<Void, Never>?
    private var noticesTask: Task<Void, Never>?
    /// What the computer told of by itself, and what of it to open.
    let notices = Notices()
    /// The podcast playing, which plays on whatever screen is open.
    let player = PodcastPlayer()
    /// The podcasts asked of the computer from here (生成播客), followed whatever screen is open.
    let makings = PodcastMakings()
    /// What waits at a paper's question box, put there from its PDF (引用给助手, 框一块问).
    let quoting = Quoting()
    /// The app is in front (the scene active).
    var active = true

    init() {
        let arguments = ProcessInfo.processInfo.arguments
        if arguments.contains("-demo") {
            startDemo(pace: arguments.contains("-fast") ? 0.15 : 1)
        } else if let pairing = Keychain.pairing, let peer = relayPeer(pairing) {
            self.pairing = pairing
            start(peer, mode: .paired)
        }
    }

    func startDemo(pace: Double = 1) {
        start(DemoPeer(pace: pace), mode: .demo)
    }

    func leaveDemo() {
        stop()
        mode = .welcome
    }

    /// Pairs with the computer of a link: keeps the secret in the Keychain and says `hello`.
    func pair(_ link: PairingLink) {
        let pairing = Pairing(relay: link.relay, secret: Base64URL.encode(link.secret), name: link.name, pairedAt: Date(), near: link.near)
        guard let peer = relayPeer(pairing) else { return }
        stop()
        Keychain.pairing = pairing
        self.pairing = pairing
        start(peer, mode: .paired)
    }

    /// The computer through its relays; a near relay its `hello` tells of (or forgets) is kept with the pairing.
    private func relayPeer(_ pairing: Pairing) -> RelayPeer? {
        RelayPeer(pairing: pairing, deviceName: UIDevice.current.name, offline: OfflineShelf.root, onNear: { [weak self] near in
            Task { @MainActor in self?.keep(near: near, of: pairing.secret) }
        }, onAnswer: { [weak self] tool, args, answer in
            Task { @MainActor in self?.saw(tool: tool, args: args, answer: answer, of: pairing.secret) }
        })
    }

    /// The papers an answer showed go into the system's search, while this pairing is the one in use.
    private func saw(tool: String, args: [String: JSON], answer: JSON, of secret: String) {
        guard mode == .paired, pairing?.secret == secret else { return }
        let names = Dictionary(hello?.libraries.array.map { ($0["id"].text, $0["name"].text) } ?? [], uniquingKeysWith: { first, _ in first })
        Spotlight.shared.saw(tool: tool, args: args, answer: answer, names: names)
    }

    private func keep(near: URL?, of secret: String) {
        guard var pairing, pairing.secret == secret, pairing.near != near else { return }
        pairing.near = near
        self.pairing = pairing
        Keychain.pairing = pairing
    }

    func unpair() async {
        await peer?.unpair()
        notices.forget()
        Spotlight.shared.forget()
        Keychain.pairing = nil
        pairing = nil
        stop()
        mode = .welcome
    }

    private func start(_ peer: any Peer, mode: Mode) {
        self.peer = peer
        self.mode = mode
        greeting = .loading
        presence = .connecting
        presenceTask = Task { [weak self] in
            for await presence in peer.presence() {
                guard let self, self.peer === peer else { return }
                self.presence = presence
                if presence == .unpaired { self.ended() }
            }
        }
        reach = nil
        reachTask = Task { [weak self] in
            for await reach in peer.reach() {
                guard let self, self.peer === peer else { return }
                self.reach = reach
            }
        }
        noticesTask = Task { [weak self] in
            for await notice in peer.notices() {
                guard let self, self.peer === peer else { return }
                self.notices.take(notice, active: self.active)
            }
        }
        Task { await self.sayHello() }
    }

    /// Asks the computer for its name and libraries. A `hello` already on its way is waited for, not sent again.
    func sayHello() async {
        if let greetingTask { return await greetingTask.value }
        guard let peer else { return }
        let task = Task { await self.greet(peer) }
        greetingTask = task
        await task.value
        greetingTask = nil
    }

    private func greet(_ peer: any Peer) async {
        let fresh = await Load.of { try await peer.hello() }
        guard self.peer === peer else { return }
        switch fresh {
        case .loaded(let hello):
            greeting = .loaded(hello)
            if mode == .paired, var pairing, !hello.name.isEmpty, pairing.name != hello.name {
                pairing.name = hello.name
                self.pairing = pairing
                Keychain.pairing = pairing
            }
        case .failed(let error) where error.code == .unpaired:
            ended()
        case .failed(let error):
            if greeting.value == nil || !(error.code == .away || error.code == .offline) { greeting = .failed(error) }
        case .loading: break
        }
    }

    /// The computer ended the pairing: the secret is forgotten and the welcome screen says so.
    private func ended() {
        if let relay = peer as? RelayPeer { Task { await relay.forgetKept() } }
        notices.forget()
        Spotlight.shared.forget()
        Keychain.pairing = nil
        pairing = nil
        stop()
        mode = .welcome
        notice = String(localized: "电脑上取消了配对。要再连上，请在电脑上重新配对。")
    }

    private func stop() {
        player.stop()
        makings.stopAll()
        quoting.forget()
        presenceTask?.cancel()
        presenceTask = nil
        reachTask?.cancel()
        reachTask = nil
        noticesTask?.cancel()
        noticesTask = nil
        reach = nil
        peer = nil
        greetingTask?.cancel()
        greetingTask = nil
        greeting = .loading
    }

    /// The background refresh: one look at the relay, and a moment for what it found to be taken.
    func lookForNotices() async {
        guard mode == .paired, let peer else { return }
        await peer.lookOnce()
        try? await Task.sleep(for: .milliseconds(500))
    }

    /// A `wisp-study://` address opened from outside: a pairing link is offered, an open link is ignored
    /// outside the app's own answers.
    func open(_ url: URL) {
        switch PairingLink.parse(url.absoluteString) {
        case .success(let link): offeredLink = link
        case .failure(.notALink): break
        case .failure(.badRelay): notice = String(localized: "链接里的中转服务器用不了：要用 https，只有同一个网络里的电脑可以用 http。")
        case .failure: notice = String(localized: "这个配对链接不完整，请在电脑上重新生成。")
        }
    }
}
