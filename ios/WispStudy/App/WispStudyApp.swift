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
            if phase == .active {
                Task { await model.notices.lookAllowed() }
                // What the share extension wrote meanwhile, sent if the computer is there.
                model.outbox.reload()
                model.deliverOutbox()
            }
        }
        // While the app is not open, the system wakes it now and then: one look at the relay for notices, and what
        // waits in the outbox sent if the computer is there (best effort: what is left goes when the app is opened).
        .backgroundTask(.appRefresh(Notices.refreshTask)) {
            Notices.scheduleRefresh()
            await model.lookForNotices()
            await model.deliverInBackground()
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
    var active = true { didSet { outbox.active = active } }
    /// 待发箱: what waits for the computer, this pairing's (or the demo's).
    let outbox = Outbox()
    /// Something to add that came from outside the add sheet (a file opened in the app, the clipboard's link), for the
    /// shell to open the sheet with.
    var incoming: Incoming?
    /// The 待发箱 to be opened (its notification tapped).
    var showOutbox = false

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
        outbox.useDemo()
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

    /// The computer through its relays; a near relay its `hello` tells of (or forgets), and a far relay it moves the
    /// pairing to, are kept with the pairing.
    private func relayPeer(_ pairing: Pairing) -> RelayPeer? {
        RelayPeer(pairing: pairing, deviceName: UIDevice.current.name, offline: OfflineShelf.root, onNear: { [weak self] near in
            Task { @MainActor in self?.keep(near: near, of: pairing.secret) }
        }, onAnswer: { [weak self] tool, args, answer in
            Task { @MainActor in self?.saw(tool: tool, args: args, answer: answer, of: pairing.secret) }
        }, onRelay: { [weak self] relay in
            Task { @MainActor in self?.keep(relay: relay, of: pairing.secret) }
        })
    }

    /// The papers an answer showed go into the system's search, while this pairing is the one in use.
    private func saw(tool: String, args: [String: JSON], answer: JSON, of secret: String) {
        guard mode == .paired, pairing?.secret == secret else { return }
        let names = Dictionary(hello?.libraries.array.map { ($0["id"].text, $0["name"].text) } ?? [], uniquingKeysWith: { first, _ in first })
        Spotlight.shared.saw(tool: tool, args: args, answer: answer, names: names)
    }

    private func keep(relay: URL, of secret: String) {
        guard var pairing, pairing.secret == secret, pairing.relay != relay else { return }
        pairing.relay = relay
        self.pairing = pairing
        Keychain.pairing = pairing
    }

    private func keep(near: URL?, of secret: String) {
        guard var pairing, pairing.secret == secret, pairing.near != near else { return }
        pairing.near = near
        self.pairing = pairing
        Keychain.pairing = pairing
    }

    func unpair() async {
        forgetOutbox()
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
        if let relay = peer as? RelayPeer {
            outbox.use(OutboxStore(room: relay.shelf.room))
            outbox.due = { [weak self] in self?.deliverOutbox() }
            outbox.told = { done in Self.tell(done) }
            outbox.tookIn = { [weak self] in Task { await self?.sayHello() } }
        }
        presenceTask = Task { [weak self] in
            for await presence in peer.presence() {
                guard let self, self.peer === peer else { return }
                self.presence = presence
                if presence == .unpaired { self.ended() }
                if presence == .here { self.deliverOutbox() }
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
            keepShareState(hello)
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
        forgetOutbox()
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
        outbox.use(nil)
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
    /// outside the app's own answers. A file (「用其他应用打开」 a PDF or a file of references) opens the add sheet with it.
    func open(_ url: URL) {
        if url.isFileURL {
            incoming = Incoming(file: url)
            return
        }
        switch PairingLink.parse(url.absoluteString) {
        case .success(let link): offeredLink = link
        case .failure(.notALink): break
        case .failure(.badRelay): notice = String(localized: "链接里的中转服务器用不了：要用 https，只有同一个网络里的电脑可以用 http。")
        case .failure: notice = String(localized: "这个配对链接不完整，请在电脑上重新生成。")
        }
    }
}

/// Something to add that came from outside the add sheet: a text, or a file (in the app's Inbox, where the system put a
/// copy of what was opened in it).
struct Incoming: Identifiable, Equatable {
    let id = UUID()
    var text: String?
    var file: URL?
}

extension AppModel {
    /// Sends what waits in the outbox, when the computer is there. Any of: the app came to the front, the presence came
    /// back, an item was added or tried again, a failed one's wait is over.
    func deliverOutbox() {
        guard mode == .paired, presence == .here, let peer, outbox.hasDue else { return }
        outbox.deliver(peer: peer)
    }

    /// The background refresh's part: one look at whether the computer is there, and what waits sent if it is.
    func deliverInBackground() async {
        outbox.reload()
        guard mode == .paired, let peer, outbox.hasDue else { return }
        guard await peer.seenNow() == .here else { return }
        await outbox.deliverNow(peer: peer)
    }

    /// The libraries, the pairing and the library last added to, for the share extension.
    fileprivate func keepShareState(_ hello: Hello) {
        guard mode == .paired, let relay = peer as? RelayPeer else { return }
        let libraries = hello.libraries.array.map { ShareState.Library(id: $0["id"].text, name: $0["name"].text) }.filter { !$0.id.isEmpty }
        let before = OutboxStore.readShare()
        let same = before?.room == relay.shelf.room
        let last = same ? before?.last : nil
        OutboxStore.writeShare(ShareState(room: relay.shelf.room, computer: hello.name, libraries: libraries, last: last ?? UserDefaults.standard.string(forKey: "lastLibrary"),
                                          whole: same ? before?.whole : nil, tags: same ? before?.tags : nil))
    }

    var isDemoMode: Bool { mode == .demo }

    /// The libraries an item may be added to, as the computer last said them.
    var shareLibraries: [ShareState.Library] {
        (hello?.libraries.array ?? []).map { ShareState.Library(id: $0["id"].text, name: $0["name"].text) }.filter { !$0.id.isEmpty }
    }

    /// The library added to last, chosen first next time (by the sheet and by the extension).
    var lastAdded: String? {
        get { OutboxStore.readShare()?.last ?? UserDefaults.standard.string(forKey: "lastLibrary") }
        set {
            guard var state = OutboxStore.readShare() else { return }
            state.last = newValue
            OutboxStore.writeShare(state)
        }
    }

    /// 整篇收进来 as last chosen (shared with the extension); off at first.
    var lastWhole: Bool {
        get { OutboxStore.readShare()?.whole ?? false }
        set {
            guard var state = OutboxStore.readShare(), state.whole != newValue else { return }
            state.whole = newValue
            OutboxStore.writeShare(state)
        }
    }

    /// A library's tags as the computer said them, kept for the extension, which cannot ask.
    func keepTags(_ tags: [String], of library: String) {
        guard var state = OutboxStore.readShare(), state.tags?[library] != tags else { return }
        state.tags = (state.tags ?? [:]).merging([library: tags]) { $1 }
        OutboxStore.writeShare(state)
    }

    /// The pairing ended: its outbox can reach no computer any more, and the extension is told there is none.
    fileprivate func forgetOutbox() {
        if let relay = peer as? RelayPeer { OutboxStore(room: relay.shelf.room).forget() }
        OutboxStore.writeShare(nil)
    }

    /// Items done while the app was not in front: one notification for them.
    fileprivate static func tell(_ done: [OutboxItem]) {
        let content = UNMutableNotificationContent()
        if done.count == 1, let item = done.first {
            content.body = item.added?.outcome == .held ? String(localized: "库里已经有这篇：\(item.shownName)") : String(localized: "已加入：\(item.shownName)")
        } else {
            content.body = String(localized: "\(done.count) 项已加到电脑上的文献库")
        }
        content.sound = .default
        content.threadIdentifier = "outbox"
        content.userInfo = ["outbox": true]
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "outbox-" + (done.first?.id ?? ""), content: content, trigger: nil))
    }
}
