import Foundation
import Network
import UIKit

/// The computer through the relay: requests sealed for the desk and `POST`ed, answers fetched by a
/// long poll (`wait=25`, `after` acknowledging what came), opened and handed to whoever asked.
/// docs/dev/mobile.md, "The relay's wire" and "What passes: frames". A pairing may have two relays, the far one
/// and the computer's own on the local network (step 5): `Link` uses one at a time and chooses between them.
final class RelayPeer: Peer, @unchecked Sendable {
    let isDemo = false
    let pairing: Pairing
    let keys: RemoteKeys
    /// What this computer answered, kept on the phone for when it cannot be reached.
    let shelf: OfflineShelf
    private let link: Link
    private var foreground: NSObjectProtocol?
    /// Hears each answer to a `call` (the papers it showed go into the system's search, `Spotlight`).
    private let onAnswer: (@Sendable (String, [String: JSON], JSON) -> Void)?

    /// How long a `call` or a `hello` waits for its answer before the computer counts as away.
    static let answerWait: Duration = .seconds(40)
    /// How long an `ask` or a file may be silent between two of its frames.
    static let streamWait: Duration = .seconds(180)

    /// `watchNetwork` false (the tests) leaves the system's network and the app's coming to the front unwatched;
    /// `localNetwork` then says whether the phone is on Wi-Fi or Ethernet. `onNear` hears the near relay a `hello`
    /// told of (nil: forgotten), to be kept with the pairing; `onRelay` the far relay a `hello` moved the pairing to, to
    /// be kept as the pairing's relay. `onAnswer` hears each tool, its arguments and what it answered.
    /// `offline` is where the shelves of kept answers are (`OfflineShelf.root` for the app); nil, a folder of its own in
    /// the temporary directory (the tests).
    init?(pairing: Pairing, session: URLSession? = nil, deviceId: String = Keychain.deviceId, deviceName: String? = nil, watchNetwork: Bool = true, localNetwork: Bool = true, offline: URL? = nil, onNear: (@Sendable (URL?) -> Void)? = nil, onAnswer: (@Sendable (String, [String: JSON], JSON) -> Void)? = nil, onRelay: (@Sendable (URL) -> Void)? = nil) {
        guard let secret = pairing.secretBytes, secret.count == 32 else { return nil }
        guard RelayAddress.usable(pairing.relay) else { return nil }
        self.pairing = pairing
        self.onAnswer = onAnswer
        self.keys = RemoteKeys(secret: secret)
        self.shelf = OfflineShelf(room: keys.room, root: offline ?? FileManager.default.temporaryDirectory.appendingPathComponent("offline-" + UUID().uuidString, isDirectory: true))
        let session = session ?? {
            let configuration = URLSessionConfiguration.ephemeral
            configuration.timeoutIntervalForRequest = 45
            configuration.waitsForConnectivity = false
            configuration.httpMaximumConnectionsPerHost = 4
            return URLSession(configuration: configuration)
        }()
        let app = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0"
        let near = pairing.near.flatMap { RelayAddress.usable($0) && $0 != pairing.relay ? $0 : nil }
        let link = Link(far: pairing.relay, near: near, keys: keys, session: session, device: ["id": .string(deviceId), "name": .string(deviceName ?? "iPhone"), "app": .string(app), "platform": "ios", "reading": true], watchNetwork: watchNetwork, localNetwork: localNetwork, onNear: onNear, onRelay: onRelay)
        self.link = link
        if watchNetwork {
            foreground = NotificationCenter.default.addObserver(forName: UIApplication.willEnterForegroundNotification, object: nil, queue: nil) { _ in
                Task { await link.cameToFront() }
            }
        }
    }

    deinit {
        if let foreground { NotificationCenter.default.removeObserver(foreground) }
        let link = self.link
        Task { await link.close() }
    }

    func hello() async throws -> Hello {
        let link = self.link
        return Hello(try await shelf.answer("hello", [:], presence: { await link.state }) { try await link.hello() }.json)
    }

    func call(_ tool: String, _ args: [String: JSON]) async throws -> CallAnswer {
        let link = self.link
        let answer = try await shelf.answer(tool, args, presence: { await link.state }) { try await link.request(["do": "call", "tool": .string(tool), "args": .object(args)]) }
        onAnswer?(tool, args, answer.json)
        return answer
    }

    var readingHints: AsyncStream<Void> { link.reading.stream }
    func checkReading() { link.reading.continuation.yield(()) }

    func waitingPDFs() async throws -> [JSON] { try await link.request(["do": "reading"]).json["items"].array }
    func received(_ id: String) async throws { _ = try await link.request(["do": "received", "file": .string(id)]) }

    func sendSignature(_ ink: Ink) async throws {
        let head: JSON = ["do": "signature", "width": .number(Double(ink.width)), "height": .number(Double(ink.height))]
        let frame = try await Link.whole(Link.answer(of: link.stream(head, body: ink.mask, silence: RelayPeer.answerWait)))
        if let error = Link.error(of: frame) { throw error }
    }

    /// The signature kept on the computer.
    func takeSignature() async throws -> Ink {
        let frame = try await Link.whole(Link.answer(of: link.stream(["do": "takeSignature"], silence: RelayPeer.answerWait)))
        if let error = Link.error(of: frame) { throw error }
        let ink = Ink(width: frame.head["ok"]["width"].int ?? 0, height: frame.head["ok"]["height"].int ?? 0, mask: frame.body)
        guard ink.valid else { throw PeerError.broken() }
        return ink
    }

    func file(library: String, paper: String, file: String, from: Int) -> AsyncThrowingStream<FilePart, Error> {
        parts(["do": "file", "library": .string(library), "paper": .string(paper), "file": .string(file), "from": .number(Double(from))])
    }

    func readingFile(_ id: String, from: Int) -> AsyncThrowingStream<FilePart, Error> {
        parts(["do": "readingFile", "file": .string(id), "from": .number(Double(from))])
    }

    private func parts(_ head: JSON) -> AsyncThrowingStream<FilePart, Error> {
        let link = self.link
        return AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    let frames = try await link.stream(head)
                    for try await frame in frames {
                        if let error = Link.error(of: frame) { throw error }
                        let part = frame.head["part"]
                        guard let at = part["from"].int, let total = part["total"].int else { throw PeerError.broken() }
                        let last = part["last"].bool ?? false
                        continuation.yield(FilePart(from: at, size: part["size"].int ?? frame.body.count, total: total, sha256: part["sha256"].string, last: last, bytes: frame.body))
                        if last { break }
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func ask(_ question: Question) -> Asking {
        let id = randomHex()
        let link = self.link
        let (events, continuation) = AsyncStream<AskEvent>.makeStream()
        let task = Task {
            do {
                let (head, body) = question.wire
                let frames = try await link.stream(head, body: body, id: id, untilEnd: true)
                for try await frame in frames {
                    if let error = Link.error(of: frame) { continuation.yield(.failed(error.message)); break }
                    guard let event = Self.event(frame.head["event"]) else { continue }
                    continuation.yield(event)
                    if case .done = event { break }
                    if case .failed = event { break }
                }
            } catch let error as PeerError {
                continuation.yield(.failed(error.message))
            } catch is CancellationError {
            } catch {
                continuation.yield(.failed(PeerError.away().message))
            }
            continuation.finish()
        }
        continuation.onTermination = { _ in task.cancel() }
        return Asking(id: id, events: events)
    }

    /// An event of an `ask` as the page lists them; nil for a kind this app does not know (passed over).
    static func event(_ event: JSON) -> AskEvent? {
        switch event["kind"].text {
        case "started": return .started(conversation: event["conversation"].text, model: event["model"].text)
        case "text": return .text(event["add"].text)
        case "tool": return .tool(call: event["call"].text, name: event["name"].text, title: event["title"].text, state: ToolState(rawValue: event["state"].text) ?? .running)
        case "done": return .done(conversation: event["conversation"].text, stopped: event["stopped"].bool ?? false, shown: event["shown"].text)
        case "failed": return .failed(event["message"].text)
        default: return nil
        }
    }

    func stop(ask: String) async {
        _ = try? await link.send(["do": "stop", "ask": .string(ask)], id: randomHex())
    }

    /// One answer, waited for as a stream's frame is (the lookups and the PDF may take two minutes), and kept to be
    /// sent again on another relay until it came, as an `ask` is.
    func add(library: String, text: String, id: String, article: ReadArticle?, keeping: Keeping?) async throws -> Added {
        var fields: [String: JSON] = ["do": "add", "library": .string(library), "text": .string(text)]
        if let article { fields["article"] = Self.json(article) }
        if let keeping {
            if keeping.whole { fields["whole"] = .bool(true) }
            if !keeping.tag.isEmpty { fields["tag"] = .string(keeping.tag) }
        }
        let head = JSON.object(fields)
        let frames = try await link.stream(head, id: id, untilEnd: true)
        let frame = try await Link.whole(Link.answer(of: frames))
        if let error = Link.error(of: frame) { throw error }
        return Added(frame.head["ok"])
    }

    /// An article as `add` carries it: `title`, `site`, `date`, `text`, `links`.
    static func json(_ article: ReadArticle) -> JSON {
        ["title": .string(article.title), "site": .string(article.site), "date": .string(article.date), "text": .string(article.text), "links": .array(article.links.map { .string($0) })]
    }

    /// A part but the last is answered as a `call` is; the last waits as an `add` does (the computer reads the file, looks
    /// its record up, maybe a PDF), kept to be sent again on another relay until it came.
    func put(_ part: PutPart) async throws -> PutAnswer {
        var head: [String: JSON] = ["do": "put", "upload": .string(part.upload), "library": .string(part.library), "name": .string(part.name),
                          "part": ["from": .number(Double(part.from)), "size": .number(Double(part.bytes.count)), "total": .number(Double(part.total)), "sha256": .string(part.sha256), "last": .bool(part.last)]]
        if let page = part.page {
            head["page"] = ["url": .string(page)]
            if !part.tag.isEmpty { head["tag"] = .string(part.tag) }
        }
        let frame: Frame
        if part.last {
            frame = try await Link.whole(Link.answer(of: link.stream(.object(head), body: part.bytes, untilEnd: true)))
        } else {
            frame = try await Link.whole(Link.answer(of: link.stream(.object(head), body: part.bytes, silence: RelayPeer.answerWait)))
        }
        if let error = Link.error(of: frame) { throw error }
        return try Self.putAnswer(frame.head["ok"])
    }

    /// Decisions of 筛选: one answer, as a `call`'s; the computer keeps it by its id, so the same sent again (on another
    /// relay, or by `Screening` after no answer came) is not written twice. One decision goes as `paper` and `status`,
    /// which every computer reads; several as `decisions`. Not through the offline shelf: a decision is never answered
    /// from what was kept.
    func screen(library: String, decisions: [Choice], write: Int?, id: String) async throws -> Screened {
        var head: [String: JSON] = ["do": "screen", "library": .string(library)]
        if decisions.count == 1, let one = decisions.first {
            head["paper"] = .string(one.paper)
            head["status"] = .string(one.status)
        } else {
            head["decisions"] = .array(decisions.map { ["paper": .string($0.paper), "status": .string($0.status)] })
        }
        if let write { head["write"] = .number(Double(write)) }
        return Screened(try await link.request(.object(head), id: id).json)
    }

    func unscreen(library: String, write: Int) async throws -> Screened {
        Screened(try await link.request(["do": "unscreen", "library": .string(library), "write": .number(Double(write))]).json)
    }

    /// A `put`'s `ok`: a row with an `outcome` is what became of the file; else the bytes held.
    static func putAnswer(_ ok: JSON) throws -> PutAnswer {
        if !ok["outcome"].isNull { return .taken(Added(ok)) }
        guard let have = ok["have"].int, have >= 0 else { throw PeerError.broken() }
        return .have(have)
    }

    func seenNow() async -> Presence {
        await link.seenNow()
    }

    func makePodcast(library: String, paper: String) -> AsyncStream<PodcastEvent> {
        let link = self.link
        let (events, continuation) = AsyncStream<PodcastEvent>.makeStream()
        let task = Task {
            do {
                let frames = try await link.stream(["do": "podcast", "library": .string(library), "paper": .string(paper)], untilEnd: true)
                for try await frame in frames {
                    if let error = Link.error(of: frame) { continuation.yield(.failed(error)); break }
                    guard let event = Self.podcastEvent(frame.head["event"]) else { continue }
                    continuation.yield(event)
                    if case .done = event { break }
                    if case .failed = event { break }
                }
            } catch let error as PeerError {
                continuation.yield(.failed(error))
            } catch is CancellationError {
            } catch {
                continuation.yield(.failed(PeerError.away()))
            }
            continuation.finish()
        }
        continuation.onTermination = { _ in task.cancel() }
        return events
    }

    /// An event of a `podcast`; nil for a kind this app does not know (passed over). A making that failed on the
    /// computer (the model, the speech service) may go through when asked again.
    static func podcastEvent(_ event: JSON) -> PodcastEvent? {
        switch event["kind"].text {
        case "started": return .started(again: event["again"].bool ?? false)
        case "progress": return .progress(turns: event["turns"].int ?? 0, seconds: event["seconds"].double ?? 0)
        case "done": return .done(sound: event["sound"].text, script: event["script"].text, seconds: event["seconds"].double ?? 0)
        case "failed": return .failed(PeerError(code: .failed, message: event["message"].text.isEmpty ? String(localized: "电脑上没能生成播客。") : event["message"].text))
        default: return nil
        }
    }

    func presence() -> AsyncStream<Presence> {
        let link = self.link
        return AsyncStream { continuation in
            let task = Task { await link.watch(continuation) }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func unpair() async {
        await link.unpair()
        await forgetKept()
    }

    func reach() -> AsyncStream<Reach> {
        let link = self.link
        return AsyncStream { continuation in
            let task = Task { await link.watchReach(continuation) }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func notices() -> AsyncStream<Notice> {
        let link = self.link
        return AsyncStream { continuation in
            let task = Task { await link.watchNotices(continuation) }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func lookOnce() async {
        await link.lookOnce()
    }

    /// Tells the link the kind of network changed, as the system's path would (the tests).
    func network(local: Bool) async {
        await link.network(local: local, satisfied: true)
    }
}

extension RelayPeer {
    /// The state of one pairing on its relays: what was received from each (`after`), which one is used, the
    /// requests not yet answered, who waits for which answer, whether the computer is there. One poll at a time,
    /// on the relay in use, started by the first request.
    actor Link {
        enum Way: Sendable { case far, near }

        /// One relay of the pairing: the same room, token and keys on each; seqs and `after` its own.
        struct Route {
            let client: RelayClient
            var after: UInt64 = 0
            var opened = false
        }

        let keys: RemoteKeys
        nonisolated let device: JSON
        private let session: URLSession
        private var far: Route
        private var near: Route?
        /// The relay in use; chosen by the first request (`chosen`), again when the network changes, the app comes
        /// to the front, two tries in a row failed or a near relay was learnt.
        private(set) var way: Way = .far
        private var chosen = false
        private var choice: Task<Void, Never>?
        private var local: Bool
        private var failures = 0
        private var waiting: [String: AsyncThrowingStream<Frame, Error>.Continuation] = [:]
        /// Requests sent and not yet answered, sealed, in the order sent: sent again with their ids on the relay
        /// chosen next (the computer answers a request sent again by another relay, rule 8). An `ask` stays until it
        /// ends (`untilEnd`): sent again, it brings its last frame when it ended while the phone was moving.
        private var pending: [(id: String, sealed: Data, untilEnd: Bool)] = []
        /// Requests in `send`'s loop now: it tries them on the relay chosen itself.
        private var sending: Set<String> = []
        /// The post each request of `send`'s loop has on its way, and the relay it goes to: those on a relay left
        /// behind are cancelled by a change, to be sent again at once on the one in use (a relay gone silent would
        /// hold them to their timeouts).
        private var posting: [String: (way: Way, task: Task<Void, Error>)] = [:]
        private var poll: Task<Void, Never>?
        /// Which poll is the present one: a poll of the relay left behind ends at its next turn.
        private var round = 0
        private var watchers: [UUID: AsyncStream<Presence>.Continuation] = [:]
        private var reachWatchers: [UUID: AsyncStream<Reach>.Continuation] = [:]
        private var noticeWatchers: [UUID: AsyncStream<Notice>.Continuation] = [:]
        /// Notices read before anyone listened, given to the first who does.
        private var unheard: [Notice] = []
        nonisolated let reading = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
        /// Answers that came for an id nobody waited for any more, the last few ids' (`register`).
        private var late: [String: [Frame]] = [:]
        private var lateOrder: [String] = []
        private var watchTask: Task<Void, Never>?
        private(set) var state: Presence = .connecting
        private let backoff = Backoff()
        private var monitor: NWPathMonitor?
        private let watchNetwork: Bool
        private let onNear: (@Sendable (URL?) -> Void)?
        private let onRelay: (@Sendable (URL) -> Void)?
        /// The relay in use refused to open the room for want of its key (`RelayClient.Failure.keyed`): the poll waits
        /// in the backoff, and whatever opens the room first (a request, the presence loop) ends that wait.
        private var refusedKey = false
        /// Frames that did not open or did not parse: dropped and counted, never answered.
        private(set) var dropped = 0
        private var closed = false

        init(far: URL, near: URL?, keys: RemoteKeys, session: URLSession, device: JSON, watchNetwork: Bool, localNetwork: Bool, onNear: (@Sendable (URL?) -> Void)?, onRelay: (@Sendable (URL) -> Void)? = nil) {
            self.keys = keys
            self.session = session
            self.far = Route(client: RelayClient(base: far, room: keys.room, token: keys.relayToken, session: session))
            self.near = near.map { Route(client: RelayClient(base: $0, room: keys.room, token: keys.relayToken, session: session)) }
            self.device = device
            self.watchNetwork = watchNetwork
            self.local = localNetwork
            self.onNear = onNear
            self.onRelay = onRelay
        }

        func close() {
            closed = true
            poll?.cancel()
            watchTask?.cancel()
            monitor?.cancel()
            for (_, waiter) in waiting { waiter.finish(throwing: CancellationError()) }
            waiting = [:]
            pending = []
        }

        // MARK: the relays

        private func route(_ way: Way) -> Route { way == .near ? near ?? far : far }

        private func update(_ way: Way, _ change: (inout Route) -> Void) {
            if way == .near, near != nil { change(&near!) } else if way == .far { change(&far) }
        }

        /// The relay a request goes to now.
        private var client: RelayClient { route(way).client }

        private func openRoom(_ way: Way) async throws {
            guard !route(way).opened else { return }
            try await route(way).client.open()
            update(way) { $0.opened = true }
            if refusedKey {
                refusedKey = false
                await backoff.wake()
            }
        }

        /// How the computer is reached: directly when the relay in use is the near one, only on the local network when
        /// the computer's own is the pairing's only relay (no relay elsewhere was learnt), else through the far one.
        var reach: Reach {
            if RelayAddress.isLocal(far.client.base.host(percentEncoded: false) ?? "") { return .localOnly }
            return way == .near ? .direct : .relayed
        }

        /// Chooses the relay (docs/dev/mobile.md, step 5): the near one when the phone is on Wi-Fi or Ethernet and
        /// `GET /` there answers within 1.5 s, otherwise the far one. A choice under way is waited for, then made again.
        /// `anew`: the far relay is another one now, so choosing it again is a move as well.
        func choose(anew: Bool = false) async {
            // A choice made is cleared by whoever comes back to it first. Cleared only by the one who started it, a
            // waiter that came back before it awaited the finished choice again and again, which never gives the
            // actor up: the link stood still, every request and the presence with it, until the app was opened again.
            while let running = choice {
                await running.value
                if choice == running { choice = nil }
            }
            guard !closed else { return }
            let task = Task { await self.decide(anew: anew) }
            choice = task
            await task.value
            if choice == task { choice = nil }
        }

        /// Chooses once, for the first request; later ones wait for that choice.
        private func chooseFirst() async {
            if chosen { return }
            if let choice { await choice.value; if chosen { return } }
            await choose()
        }

        private func decide(anew: Bool = false) async {
            var want = Way.far
            if let near, local, await near.client.answers() { want = .near }
            if closed || (chosen && want == way && !(anew && want == .far)) { return }
            let first = !chosen
            chosen = true
            await move(to: want, first: first)
        }

        /// Uses another relay: its room opened again, `hello` said there (so the computer sends what it sends by
        /// itself there too), the requests not yet answered sent again with their ids, the poll moved.
        private func move(to want: Way, first: Bool) async {
            way = want
            failures = 0
            for (_, post) in posting where post.way != want { post.task.cancel() }
            for (_, watcher) in reachWatchers { watcher.yield(reach) }
            round += 1
            poll?.cancel()
            poll = nil
            if first { startPolling(); return }
            update(want) { $0.opened = false }
            startPolling()
            // Taken now: a request in `send`'s loop is sent again by that loop, and one that leaves it while this
            // waits below was sent there already.
            let again = pending.filter { !sending.contains($0.id) }
            let id = randomHex()
            let frames = register(id)
            if let sealed = try? seal(["do": "hello", "device": device], id: id) {
                Task { [weak self] in
                    guard let frame = try? await Self.whole(Self.answer(of: Self.watched(frames, silence: RelayPeer.answerWait))), Self.error(of: frame) == nil else { return }
                    await self?.learn(Hello(frame.head["ok"]))
                }
                await postOnce(sealed, id: id)
            }
            for request in again where pending.contains(where: { $0.id == request.id }) {
                await postOnce(request.sealed, id: request.id)
            }
        }

        /// One post on the relay in use, once: what is sent again after a change. A failure here is the poll's to see.
        private func postOnce(_ sealed: Data, id: String) async {
            let way = self.way
            do {
                try await openRoom(way)
                try await route(way).client.post(to: .desk, sealed)
            } catch RelayClient.Failure.gone {
                update(way) { $0.opened = false; $0.after = 0 }
                try? await openRoom(way)
                _ = try? await route(way).client.post(to: .desk, sealed)
            } catch {}
        }

        /// A try that did not reach the relay in use. The second in a row has the relay chosen again; true when
        /// another is used now.
        private func failed() async -> Bool {
            failures += 1
            guard failures >= 2, near != nil else { return false }
            let before = way
            await choose()
            return way != before
        }

        /// What a `hello` said of the relays: the far one first (it may be the old far one's place the near one is
        /// learnt into), then the near one.
        func learn(_ hello: Hello) async {
            await learn(relay: hello.relay)
            await learn(hello.near)
        }

        /// A `hello` named the far relay the computer goes through now: one this pairing does not use yet takes the
        /// far one's place (a pairing made on the local network alone, or through an earlier relay), is kept with the
        /// pairing, and is moved to when the far relay is the one in use. The computer answers the pairing there
        /// already; it keeps the pairing there once it hears the phone by it. nil, or the one in use: nothing changes.
        func learn(relay url: URL?) async {
            guard let url, url != far.client.base, url != near?.client.base else { return }
            far = Route(client: RelayClient(base: url, room: keys.room, token: keys.relayToken, session: session))
            onRelay?(url)
            for (_, watcher) in reachWatchers { watcher.yield(reach) }
            if chosen { Task { await self.choose(anew: true) } }
        }

        /// A `hello` said the near relay is there, or gone, or nothing of it.
        func learn(_ said: NearSaid) async {
            switch said {
            case .unsaid:
                return
            case .none:
                guard near != nil else { return }
                near = nil
                onNear?(nil)
                if way == .near { Task { await self.choose() } }
            case .at(let url):
                guard url != far.client.base, url != near?.client.base else { return }
                near = Route(client: RelayClient(base: url, room: keys.room, token: keys.relayToken, session: session))
                onNear?(url)
                if chosen { Task { await self.choose() } }
            }
        }

        /// The network changed (`NWPathMonitor`, or the tests): Wi-Fi or Ethernet or not; a network that is there
        /// again ends the backoff's wait.
        func network(local: Bool, satisfied: Bool) async {
            self.local = local
            if satisfied { await backoff.wake() }
            if chosen { await choose() }
        }

        func cameToFront() async {
            if chosen { await choose() }
        }

        // MARK: requests

        /// `hello`; what it says of the relays is taken.
        func hello() async throws -> CallAnswer {
            let answer = try await request(["do": "hello", "device": device])
            await learn(Hello(answer.json))
            return answer
        }

        /// Sends a request and waits for the one frame that answers it.
        func request(_ body: JSON, id: String = randomHex()) async throws -> CallAnswer {
            let frames = try await stream(body, id: id, silence: RelayPeer.answerWait)
            let frame = try await Self.whole(Self.answer(of: frames))
            if let error = Self.error(of: frame) { throw error }
            let ok = frame.head["ok"]
            if !frame.head["image"].isNull {
                return CallAnswer(json: ok, image: frame.body, mimeType: frame.head["image"]["mimeType"].string)
            }
            return CallAnswer(json: ok)
        }

        /// Sends a request and gives the frames that answer it, as they come; ends with an error when the
        /// computer is silent for `streamWait`.
        func stream(_ request: JSON, body: Data = Data(), id: String = randomHex(), silence: Duration = RelayPeer.streamWait, untilEnd: Bool = false) async throws -> AsyncThrowingStream<Frame, Error> {
            let frames = register(id)
            startPolling()
            do {
                try await send(request, body: body, id: id, keep: true, untilEnd: untilEnd)
            } catch {
                forget(id)
                throw error
            }
            return Self.watched(frames, silence: silence)
        }

        private func register(_ id: String) -> AsyncThrowingStream<Frame, Error> {
            let (frames, continuation) = AsyncThrowingStream<Frame, Error>.makeStream()
            waiting[id] = continuation
            // An answer that came after its asker stopped waiting: given to the request sent again with that id (an
            // outbox item, which the computer passes over when the same relay brings its id again).
            if let late = late.removeValue(forKey: id) { for frame in late { continuation.yield(frame) } }
            continuation.onTermination = { [weak self] _ in
                Task { await self?.forget(id) }
            }
            return frames
        }

        private func forget(_ id: String) {
            waiting[id] = nil
            pending.removeAll { $0.id == id }
        }

        private func seal(_ request: JSON, body: Data = Data(), id: String) throws -> Data {
            var head = request.object
            head["v"] = .number(Double(Frame.version))
            head["id"] = .string(id)
            return try Seal.seal(Frame(head: .object(head), body: body).bytes(), key: keys.toDesk, room: keys.room, to: .desk)
        }

        /// Seals a request for the desk and posts it on the relay in use; a room the relay forgot is opened again
        /// first. `keep`: kept until answered, to be sent again on another relay.
        func send(_ request: JSON, body: Data = Data(), id: String, keep: Bool = false, untilEnd: Bool = false) async throws {
            let sealed = try seal(request, body: body, id: id)
            if keep { pending.append((id, sealed, untilEnd)) }
            sending.insert(id)
            defer { sending.remove(id) }
            await chooseFirst()
            var tries = 0
            // A relay that waits for the computer to open the room (401, code `key`) is asked again after 1, 2, 4,
            // 8, 15 s, as long as an answer is waited for, and then the computer is away: not a failure of the network.
            var keyWait = 1.0, keyWaited = 0.0
            while true {
                let way = self.way
                do {
                    let post = Task {
                        try await self.openRoom(way)
                        try await self.route(way).client.post(to: .desk, sealed)
                    }
                    posting[id] = (way, post)
                    defer { posting[id] = nil }
                    try await withTaskCancellationHandler { try await post.value } onCancel: { post.cancel() }
                    failures = 0
                    return
                } catch where self.way != way && !Task.isCancelled {
                    // The phone moved while this post was on its way (and the post was cancelled): sent again at
                    // once on the relay in use now, not counted as a failure.
                    continue
                } catch RelayClient.Failure.gone {
                    update(way) { $0.opened = false; $0.after = 0 }
                } catch RelayClient.Failure.busy(let seconds) {
                    try await Task.sleep(for: .seconds(min(seconds, 30)))
                } catch RelayClient.Failure.keyed {
                    set(.away)
                    refusedKey = true
                    if keyWaited >= Double(RelayPeer.answerWait.components.seconds) { throw PeerError.away() }
                    try await Task.sleep(for: .seconds(keyWait))
                    keyWaited += keyWait
                    keyWait = min(keyWait * 2, 15)
                    continue
                } catch RelayClient.Failure.unauthorized {
                    set(.unpaired)
                    throw PeerError.unpaired()
                } catch RelayClient.Failure.otherVersion {
                    throw PeerError.appTooOld()
                } catch RelayClient.Failure.network {
                    set(.offline)
                    if await failed() { tries = 0; continue }
                    if tries >= 2 { throw offline }
                    try await Task.sleep(for: .seconds(1 << tries))
                } catch let failure as RelayClient.Failure {
                    _ = failure
                    throw PeerError(code: .failed, message: String(localized: "中转服务器没有收下这个请求。"))
                }
                tries += 1
                if tries > 4 { throw offline }
            }
        }

        /// What a request that reached no relay says: when the pairing knows no relay but the computer's own, how to
        /// let the phone reach it, and how to reach it from elsewhere.
        private var offline: PeerError {
            reach == .localOnly ? .offlineNear() : .offline()
        }

        // MARK: the poll

        /// Polls the relay in use; before the first choice, makes it (the choice starts the poll).
        private func startPolling() {
            guard poll == nil, !closed else { return }
            guard chosen else {
                Task { await self.chooseFirst() }
                return
            }
            if watchNetwork, monitor == nil {
                let monitor = NWPathMonitor()
                monitor.pathUpdateHandler = { [weak self] path in
                    let local = path.usesInterfaceType(.wifi) || path.usesInterfaceType(.wiredEthernet)
                    let satisfied = path.status == .satisfied
                    Task { await self?.network(local: local, satisfied: satisfied) }
                }
                monitor.start(queue: DispatchQueue(label: "com.wisp.study.path"))
                self.monitor = monitor
            }
            let round = self.round
            poll = Task { await self.pollLoop(round) }
        }

        private func pollLoop(_ round: Int) async {
            while !Task.isCancelled && !closed && round == self.round {
                let way = self.way
                do {
                    try await openRoom(way)
                    let frames = try await route(way).client.receive(for: .phone, after: route(way).after)
                    failures = 0
                    await backoff.reset()
                    if state == .offline || state == .connecting { set(.away) }
                    for (seq, sealed) in frames { take(seq: seq, sealed: sealed, from: way) }
                } catch is CancellationError {
                    return
                } catch RelayClient.Failure.gone {
                    // The relay was restarted or the room was deleted: opened again, received from 0.
                    update(way) { $0.opened = false; $0.after = 0 }
                } catch RelayClient.Failure.keyed {
                    // The relay was restarted and opens the room only for the computer: it is not there yet. Waited
                    // for as for a computer away, never read as the pairing ended.
                    set(.away)
                    refusedKey = true
                    await backoff.wait()
                } catch RelayClient.Failure.unauthorized {
                    set(.unpaired)
                    failAll(PeerError.unpaired())
                    return
                } catch RelayClient.Failure.otherVersion {
                    failAll(PeerError.appTooOld())
                    await backoff.wait()
                } catch RelayClient.Failure.busy(let seconds) {
                    try? await Task.sleep(for: .seconds(min(seconds, 60)))
                } catch {
                    if round != self.round { return }
                    set(.offline)
                    if await failed() { return }
                    await backoff.wait()
                }
                if waiting.isEmpty && watchers.isEmpty && reachWatchers.isEmpty {
                    if round == self.round { poll = nil }
                    return
                }
            }
        }

        /// One frame from a relay: a repeated one (its seq already received there) is passed over; one that does
        /// not open is dropped and counted; an answer goes to whoever waits for its `re`.
        func take(seq: UInt64, sealed: Data, from way: Way = .far) {
            guard seq > route(way).after else { return }
            update(way) { $0.after = seq }
            guard let plain = try? Seal.open(sealed, key: keys.toPhone, room: keys.room, to: .phone), let frame = Frame(bytes: plain) else {
                dropped += 1
                return
            }
            set(.here)
            if let re = frame.head["re"].string { pending.removeAll { $0.id == re && !$0.untilEnd } }
            if (frame.head["v"].int ?? 1) > Frame.version {
                if let re = frame.head["re"].string { waiting[re]?.finish(throwing: PeerError.appTooOld()) }
                return
            }
            if frame.head["note"]["kind"].string == "reading" { reading.continuation.yield(()); return }
            if frame.head["note"]["kind"].string == "notice" {
                guard let notice = Notice(frame.head["note"]) else { return }
                if noticeWatchers.isEmpty { unheard.append(notice) }
                for (_, watcher) in noticeWatchers { watcher.yield(notice) }
                return
            }
            if frame.head["note"]["kind"].string == "unpaired" {
                // The side that reads the note deletes the room (the computer left it for this), on each relay.
                set(.unpaired)
                failAll(PeerError.unpaired())
                let clients = [far.client] + (near.map { [$0.client] } ?? [])
                Task { for client in clients { try? await client.delete() } }
                return
            }
            guard let re = frame.head["re"].string else { return }
            guard let waiter = waiting[re] else {
                // Only an answer of one frame (`ok` or `error`): never the rest of a file or of an `ask` left.
                guard frame.head["part"].isNull, frame.head["event"].isNull, late[re] == nil else { return }
                lateOrder.append(re)
                late[re] = [frame]
                if lateOrder.count > 16 { late[lateOrder.removeFirst()] = nil }
                return
            }
            waiter.yield(frame)
        }

        private func failAll(_ error: Error) {
            for (_, waiter) in waiting { waiter.finish(throwing: error) }
            waiting = [:]
            pending = []
        }

        // MARK: presence and reach

        func watch(_ continuation: AsyncStream<Presence>.Continuation) async {
            let id = UUID()
            watchers[id] = continuation
            continuation.yield(state)
            startPolling()
            if watchTask == nil {
                watchTask = Task { await self.lookLoop() }
            }
            // Kept until the watcher goes.
            while !Task.isCancelled { try? await Task.sleep(for: .seconds(3600)) }
            watchers[id] = nil
        }

        /// The notices as they come, those read before first.
        func watchNotices(_ continuation: AsyncStream<Notice>.Continuation) async {
            let id = UUID()
            noticeWatchers[id] = continuation
            for notice in unheard { continuation.yield(notice) }
            unheard = []
            while !Task.isCancelled { try? await Task.sleep(for: .seconds(3600)) }
            noticeWatchers[id] = nil
        }

        /// One look at the relay in use, waiting for nothing: what came is taken as the poll takes it. Beside a poll
        /// that may be on its way, the seqs keep a frame from being taken twice.
        func lookOnce() async {
            guard !closed else { return }
            await chooseFirst()
            let way = self.way
            do {
                try await openRoom(way)
                let frames = try await route(way).client.receive(for: .phone, after: route(way).after, wait: 0)
                for (seq, sealed) in frames { take(seq: seq, sealed: sealed, from: way) }
            } catch {}
        }

        /// One look at when the computer was last seen on the relay in use, the presence set by it.
        func seenNow() async -> Presence {
            guard !closed else { return state }
            await chooseFirst()
            let way = self.way
            do {
                try await openRoom(way)
                let seen = try await route(way).client.seen()
                if state != .unpaired { set((seen.desk ?? .infinity) < 60 ? .here : .away) }
            } catch RelayClient.Failure.keyed {
                set(.away)
                refusedKey = true
            } catch RelayClient.Failure.unauthorized {
                set(.unpaired)
            } catch {
                set(.offline)
            }
            return state
        }

        /// How the computer is reached, from the first choice on; the relay is chosen when nothing asked yet.
        func watchReach(_ continuation: AsyncStream<Reach>.Continuation) async {
            let id = UUID()
            reachWatchers[id] = continuation
            if chosen { continuation.yield(reach) } else { Task { await self.chooseFirst() } }
            while !Task.isCancelled { try? await Task.sleep(for: .seconds(3600)) }
            reachWatchers[id] = nil
        }

        /// Asks the relay in use when the computer was last seen, every 15 seconds while someone watches.
        private func lookLoop() async {
            await chooseFirst()
            while !Task.isCancelled && !closed && !watchers.isEmpty {
                let way = self.way
                do {
                    try await openRoom(way)
                    let seen = try await route(way).client.seen()
                    // The desk polls with wait=25: seen within a minute means it is there.
                    if state != .unpaired { set((seen.desk ?? .infinity) < 60 ? .here : .away) }
                } catch RelayClient.Failure.gone {
                    update(way) { $0.opened = false }
                } catch RelayClient.Failure.keyed {
                    set(.away)
                    refusedKey = true
                } catch RelayClient.Failure.unauthorized {
                    set(.unpaired)
                } catch is CancellationError {
                    break
                } catch {
                    set(.offline)
                }
                try? await Task.sleep(for: .seconds(15))
            }
            watchTask = nil
        }

        private func set(_ presence: Presence) {
            guard presence != state, state != .unpaired else { return }
            let was = state
            state = presence
            // The relay reached again: a poll waiting in the backoff (up to a minute) goes on at once, so that what
            // the computer answers (待发箱's items among it) comes now.
            if was == .offline, presence == .here || presence == .away { Task { await backoff.wake() } }
            for (_, watcher) in watchers { watcher.yield(presence) }
        }

        // MARK: unpairing

        /// Unpairing from the phone: the computer is told by a sealed note, and deletes the room once it read it
        /// (`remote_phone`'s way on the desk's side). The room is left for it: deleted here, a computer away would
        /// open it again on its return and never learn. Said once, on the relay in use, as well as it can be; the
        /// secret is forgotten anyway.
        func unpair() async {
            let note = Frame(head: ["v": .number(Double(Frame.version)), "note": ["kind": "unpaired"]]).bytes()
            if let sealed = try? Seal.seal(note, key: keys.toDesk, room: keys.room, to: .desk) {
                try? await openRoom(way)
                _ = try? await client.post(to: .desk, sealed)
            }
            close()
        }

        // MARK: helpers

        /// The frames of one answer: one frame, or the parts of an answer too large for one (`part`, as a file's).
        nonisolated static func answer(of frames: AsyncThrowingStream<Frame, Error>) async throws -> [Frame] {
            var parts: [Frame] = []
            for try await frame in frames {
                if frame.head["part"].isNull { return [frame] }
                parts.append(frame)
                if frame.head["part"]["last"].bool == true { return parts }
            }
            throw PeerError.away()
        }

        /// The answer an answer's frames hold: the one frame, or the frame the parts' bytes make together, in
        /// order and checked against the hash every part carries.
        nonisolated static func whole(_ frames: [Frame]) throws -> Frame {
            guard let first = frames.first else { throw PeerError.broken() }
            guard !first.head["part"].isNull else { return first }
            var bytes = Data()
            for part in frames {
                guard part.head["part"]["from"].int == bytes.count else { throw PeerError.broken() }
                bytes.append(part.body)
            }
            if let total = first.head["part"]["total"].int, total != bytes.count { throw PeerError.broken() }
            if let sum = first.head["part"]["sha256"].string, sum != sha256Hex(bytes) { throw PeerError.broken() }
            guard let frame = Frame(bytes: bytes) else { throw PeerError.broken() }
            return frame
        }

        nonisolated static func error(of frame: Frame) -> PeerError? {
            guard let message = frame.head["error"].string else { return nil }
            let code = PeerError.Code(rawValue: frame.head["code"].text) ?? .failed
            if code == .tooNew { return PeerError.appTooOld() }
            return PeerError(code: code, message: message)
        }

        /// The frames, ended with `away` when none comes for `silence`.
        nonisolated static func watched(_ frames: AsyncThrowingStream<Frame, Error>, silence: Duration) -> AsyncThrowingStream<Frame, Error> {
            AsyncThrowingStream { continuation in
                let clock = Clock()
                let reader = Task {
                    do {
                        for try await frame in frames { await clock.tick(); continuation.yield(frame) }
                        continuation.finish()
                    } catch { continuation.finish(throwing: error) }
                }
                let watchdog = Task {
                    while !Task.isCancelled {
                        try? await Task.sleep(for: .seconds(1))
                        if await clock.since() > silence { continuation.finish(throwing: PeerError.away()); reader.cancel(); return }
                    }
                }
                continuation.onTermination = { _ in reader.cancel(); watchdog.cancel() }
            }
        }
    }

    /// When the last frame came.
    actor Clock {
        private var last = ContinuousClock.now
        func tick() { last = .now }
        func since() -> Duration { .now - last }
    }
}

/// Waits between tries when the relay cannot be reached: 1 s doubling to 60 s; a network that comes back ends the wait.
actor Backoff {
    private var seconds: Double = 1
    private var continuation: CheckedContinuation<Void, Never>?
    private var timer: Task<Void, Never>?

    func reset() { seconds = 1 }

    func wait() async {
        let wait = seconds
        seconds = min(seconds * 2, 60)
        await withCheckedContinuation { continuation in
            self.continuation = continuation
            timer = Task { [weak self] in
                try? await Task.sleep(for: .seconds(wait))
                await self?.wake()
            }
        }
    }

    /// Ends the present wait at once.
    func wake() {
        timer?.cancel()
        continuation?.resume()
        continuation = nil
    }
}
