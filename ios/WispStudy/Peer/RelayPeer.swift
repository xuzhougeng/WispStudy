import Foundation
import Network
import UIKit

/// The computer through the relay: requests sealed for the desk and `POST`ed, answers fetched by a
/// long poll (`wait=25`, `after` acknowledging what came), opened and handed to whoever asked.
/// docs/dev/mobile.md, "The relay's wire" and "What passes: frames".
final class RelayPeer: Peer, @unchecked Sendable {
    let isDemo = false
    let pairing: Pairing
    let keys: RemoteKeys
    private let link: Link

    /// How long a `call` or a `hello` waits for its answer before the computer counts as away.
    static let answerWait: Duration = .seconds(40)
    /// How long an `ask` or a file may be silent between two of its frames.
    static let streamWait: Duration = .seconds(180)

    init?(pairing: Pairing, session: URLSession? = nil, deviceId: String = Keychain.deviceId, deviceName: String? = nil, watchNetwork: Bool = true) {
        guard let secret = pairing.secretBytes, secret.count == 32 else { return nil }
        self.pairing = pairing
        self.keys = RemoteKeys(secret: secret)
        let session = session ?? {
            let configuration = URLSessionConfiguration.ephemeral
            configuration.timeoutIntervalForRequest = 45
            configuration.waitsForConnectivity = false
            configuration.httpMaximumConnectionsPerHost = 4
            return URLSession(configuration: configuration)
        }()
        let client = RelayClient(base: pairing.relay, room: keys.room, token: keys.relayToken, session: session)
        let app = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "0"
        link = Link(client: client, keys: keys, device: ["id": .string(deviceId), "name": .string(deviceName ?? "iPhone"), "app": .string(app), "platform": "ios"], watchNetwork: watchNetwork)
    }

    deinit {
        let link = self.link
        Task { await link.close() }
    }

    func hello() async throws -> Hello {
        let answer = try await link.request(["do": "hello", "device": link.device])
        return Hello(answer.json)
    }

    func call(_ tool: String, _ args: [String: JSON]) async throws -> CallAnswer {
        try await link.request(["do": "call", "tool": .string(tool), "args": .object(args)])
    }

    func file(library: String, paper: String, file: String, from: Int) -> AsyncThrowingStream<FilePart, Error> {
        let link = self.link
        return AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    let frames = try await link.stream(["do": "file", "library": .string(library), "paper": .string(paper), "file": .string(file), "from": .number(Double(from))])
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
                let frames = try await link.stream(["do": "ask", "library": .string(question.library), "paper": question.paper.json, "conversation": question.conversation.json, "text": .string(question.text)], id: id)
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

    func presence() -> AsyncStream<Presence> {
        let link = self.link
        return AsyncStream { continuation in
            let task = Task { await link.watch(continuation) }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func unpair() async {
        await link.unpair()
    }
}

extension RelayPeer {
    /// The state of one pairing on the relay: what was received (`after`), who waits for which answer,
    /// whether the computer is there. One poll at a time, started by the first request.
    actor Link {
        let client: RelayClient
        let keys: RemoteKeys
        nonisolated let device: JSON
        private var after: UInt64 = 0
        private var waiting: [String: AsyncThrowingStream<Frame, Error>.Continuation] = [:]
        private var poll: Task<Void, Never>?
        private var watchers: [UUID: AsyncStream<Presence>.Continuation] = [:]
        private var watchTask: Task<Void, Never>?
        private(set) var state: Presence = .connecting
        private var opened = false
        private let backoff = Backoff()
        private var monitor: NWPathMonitor?
        private let watchNetwork: Bool
        /// Frames that did not open or did not parse: dropped and counted, never answered.
        private(set) var dropped = 0
        private var closed = false

        init(client: RelayClient, keys: RemoteKeys, device: JSON, watchNetwork: Bool) {
            self.client = client
            self.keys = keys
            self.device = device
            self.watchNetwork = watchNetwork
        }

        func close() {
            closed = true
            poll?.cancel()
            watchTask?.cancel()
            monitor?.cancel()
            for (_, waiter) in waiting { waiter.finish(throwing: CancellationError()) }
            waiting = [:]
        }

        // MARK: requests

        /// Sends a request and waits for the one frame that answers it.
        func request(_ body: JSON) async throws -> CallAnswer {
            let id = randomHex()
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
        func stream(_ body: JSON, id: String = randomHex(), silence: Duration = RelayPeer.streamWait) async throws -> AsyncThrowingStream<Frame, Error> {
            let (frames, continuation) = AsyncThrowingStream<Frame, Error>.makeStream()
            waiting[id] = continuation
            continuation.onTermination = { [weak self] _ in
                Task { await self?.forget(id) }
            }
            startPolling()
            do {
                try await send(body, id: id)
            } catch {
                forget(id)
                throw error
            }
            return Self.watched(frames, silence: silence)
        }

        private func forget(_ id: String) { waiting[id] = nil }

        /// Seals a request for the desk and posts it; a room the relay forgot is opened again first.
        func send(_ body: JSON, id: String) async throws {
            var head = body.object
            head["v"] = .number(Double(Frame.version))
            head["id"] = .string(id)
            let plain = Frame(head: .object(head)).bytes()
            let sealed = try Seal.seal(plain, key: keys.toDesk, room: keys.room, to: .desk)
            var tries = 0
            while true {
                do {
                    if !opened { try await openRoom() }
                    try await client.post(to: .desk, sealed)
                    return
                } catch RelayClient.Failure.gone {
                    opened = false
                    after = 0
                } catch RelayClient.Failure.busy(let seconds) {
                    try await Task.sleep(for: .seconds(min(seconds, 30)))
                } catch RelayClient.Failure.unauthorized {
                    set(.unpaired)
                    throw PeerError.unpaired()
                } catch RelayClient.Failure.otherVersion {
                    throw PeerError.appTooOld()
                } catch RelayClient.Failure.network {
                    set(.offline)
                    if tries >= 2 { throw PeerError.offline() }
                    try await Task.sleep(for: .seconds(1 << tries))
                } catch let failure as RelayClient.Failure {
                    _ = failure
                    throw PeerError(code: .failed, message: String(localized: "中转服务器没有收下这个请求。"))
                }
                tries += 1
                if tries > 4 { throw PeerError.offline() }
            }
        }

        private func openRoom() async throws {
            try await client.open()
            opened = true
        }

        // MARK: the poll

        private func startPolling() {
            guard poll == nil, !closed else { return }
            if watchNetwork, monitor == nil {
                let monitor = NWPathMonitor()
                monitor.pathUpdateHandler = { [weak self] path in
                    guard path.status == .satisfied else { return }
                    Task { await self?.networkChanged() }
                }
                monitor.start(queue: DispatchQueue(label: "com.wisp.study.path"))
                self.monitor = monitor
            }
            poll = Task { await self.pollLoop() }
        }

        /// A network that came back (or changed) ends the backoff's wait: the poll goes on at once.
        func networkChanged() async {
            await backoff.wake()
        }

        private func pollLoop() async {
            while !Task.isCancelled && !closed {
                do {
                    if !opened { try await openRoom() }
                    let frames = try await client.receive(for: .phone, after: after)
                    await backoff.reset()
                    if state == .offline || state == .connecting { set(.away) }
                    for (seq, sealed) in frames { take(seq: seq, sealed: sealed) }
                } catch is CancellationError {
                    return
                } catch RelayClient.Failure.gone {
                    // The relay was restarted or the room was deleted: opened again, received from 0.
                    opened = false
                    after = 0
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
                    set(.offline)
                    await backoff.wait()
                }
                if waiting.isEmpty && watchers.isEmpty {
                    poll = nil
                    return
                }
            }
        }

        /// One frame from the relay: a repeated one (its seq already received) is passed over; one that does
        /// not open is dropped and counted; an answer goes to whoever waits for its `re`.
        func take(seq: UInt64, sealed: Data) {
            guard seq > after else { return }
            after = seq
            guard let plain = try? Seal.open(sealed, key: keys.toPhone, room: keys.room, to: .phone), let frame = Frame(bytes: plain) else {
                dropped += 1
                return
            }
            set(.here)
            if (frame.head["v"].int ?? 1) > Frame.version {
                if let re = frame.head["re"].string { waiting[re]?.finish(throwing: PeerError.appTooOld()) }
                return
            }
            if frame.head["note"]["kind"].string == "unpaired" {
                // The side that reads the note deletes the room (the computer left it for this).
                set(.unpaired)
                failAll(PeerError.unpaired())
                let client = self.client
                Task { try? await client.delete() }
                return
            }
            guard let re = frame.head["re"].string, let waiter = waiting[re] else { return }
            waiter.yield(frame)
        }

        private func failAll(_ error: Error) {
            for (_, waiter) in waiting { waiter.finish(throwing: error) }
            waiting = [:]
        }

        // MARK: presence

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

        /// Asks the relay when the computer was last seen, every 15 seconds while someone watches.
        private func lookLoop() async {
            while !Task.isCancelled && !closed && !watchers.isEmpty {
                do {
                    if !opened { try await openRoom() }
                    let seen = try await client.seen()
                    // The desk polls with wait=25: seen within a minute means it is there.
                    if state != .unpaired { set((seen.desk ?? .infinity) < 60 ? .here : .away) }
                } catch RelayClient.Failure.gone {
                    opened = false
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
            state = presence
            for (_, watcher) in watchers { watcher.yield(presence) }
        }

        // MARK: unpairing

        /// Unpairing from the phone: the computer is told by a sealed note, and deletes the room once it read it
        /// (`remote_phone`'s way on the desk's side). The room is left for it: deleted here, a computer away would
        /// open it again on its return and never learn. Said once, as well as it can be; the secret is forgotten anyway.
        func unpair() async {
            let note = Frame(head: ["v": .number(Double(Frame.version)), "note": ["kind": "unpaired"]]).bytes()
            if let sealed = try? Seal.seal(note, key: keys.toDesk, room: keys.room, to: .desk) {
                if !opened { try? await openRoom() }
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
