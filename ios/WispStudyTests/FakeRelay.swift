import CryptoKit
import Foundation
@testable import WispStudy

/// The relay of docs/dev/mobile.md played in memory behind a `URLProtocol`, with a desk answering in it:
/// rooms opened by `PUT` and checked by their token, frames queued by side with a seq from 1, `after`
/// forgetting what was received, 204 when nothing came, 404 for a room it does not know. Faults are
/// switched on by the tests: a lost answer, a frame delivered again, a restart that forgets every room.
final class FakeRelay: @unchecked Sendable {
    nonisolated(unsafe) static var current: FakeRelay?
    /// Relays by host, for a pairing with two (step 5); a host not here goes to `current`.
    nonisolated(unsafe) static var byHost: [String: FakeRelay] = [:]

    struct Room {
        var token: String
        var queues: [String: [(seq: UInt64, bytes: Data)]] = ["desk": [], "phone": []]
        /// As the relay numbers them: the second the room was opened times 2^20, plus 1 (`SEQ_BITS`), never small.
        var next: [String: UInt64] = { let first = (UInt64(Date().timeIntervalSince1970) << 20) + 1; return ["desk": first, "phone": first] }()
        var seen: [String: Date] = [:]
    }

    let keys: RemoteKeys
    private let lock = NSLock()
    private var rooms: [String: Room] = [:]
    /// What the desk answers to a request: the frames it sends back.
    var desk: (Frame) -> [Frame]
    /// Every request the phone made, as "METHOD path".
    private(set) var log: [String] = []
    /// The next `GET` of the phone's frames is answered and then lost on the way (the frames stay unreceived).
    var loseNextAnswer = false
    /// The next `GET` also gives the frames already received (a relay that delivers again).
    var repeatNext = false
    /// How many `POST`s fail on the network before one goes through.
    var failPosts = 0
    /// So many of the next requests are answered 503 with `retryAfter`, as a full relay answers.
    var busyNext = 0
    /// The frames the desk saw, as their heads.
    private(set) var asked: [JSON] = []
    private var delivered: [(seq: UInt64, bytes: Data)] = []
    var deskSeen: Double? = 3
    /// Every request is lost on the network, `GET /` too: a relay gone, or a phone off its network.
    var down = false
    /// `POST`s are taken and then lost before the desk read them: a relay that died with them.
    var swallowPosts = false
    /// Every request is held with no answer until it is cancelled: a relay gone silent (Wi-Fi dropped without a
    /// word), where a request waits for its timeout.
    var hangs = false
    /// The next `POST` reaches the desk, which answers on this relay, and then the relay goes down before the phone
    /// heard back: the answer stays here.
    var dieAfterNextPost = false
    /// The desk behind this relay and another (step 5): it passes a repeated id over and knows which relay a frame
    /// of the phone last came by.
    var shared: FakeDesk?
    /// How many times `GET /` was asked.
    private(set) var probes = 0
    /// The relay's key: a `PUT` that would open a room must carry it in `Wisp-Relay-Key`, or is answered 401 with
    /// code `key` (only the computer holds it; the phone never sends one).
    var key: String?
    /// How many `PUT`s were refused for want of the key.
    private(set) var keyRefusals = 0
    /// The body of a 401 for a room another token holds (the relay's own is empty of a code).
    var otherTokenBody = Data()

    init(secret: Data, desk: @escaping (Frame) -> [Frame]) {
        keys = RemoteKeys(secret: secret)
        self.desk = desk
    }

    func restart() { lock.withLock { rooms = [:] } }

    func roomExists() -> Bool { lock.withLock { rooms[keys.room] != nil } }

    /// The computer opens the room with the key, as it does after the relay restarted.
    func deskOpens() { lock.withLock { if rooms[keys.room] == nil { rooms[keys.room] = Room(token: keys.relayToken) } } }

    /// Another token holds the room.
    func takenByAnother() { lock.withLock { rooms[keys.room] = Room(token: "another") } }

    var requests: [String] { lock.withLock { log } }
    var refusals: Int { lock.withLock { keyRefusals } }
    var heads: [JSON] { lock.withLock { asked } }

    /// Sends a frame from the desk by itself (a note).
    func deskSays(_ frame: Frame) {
        lock.withLock { enqueue(frame, room: keys.room) }
    }

    private func enqueue(_ frame: Frame, room: String) {
        guard var r = rooms[room], let sealed = try? Seal.seal(frame.bytes(), key: keys.toPhone, room: keys.room, to: .phone) else { return }
        let seq = r.next["phone"]!
        r.next["phone"] = seq + 1
        r.queues["phone"]!.append((seq, sealed))
        rooms[room] = r
    }

    /// One request: status, headers, body; nil for a request lost on the network.
    func handle(_ request: URLRequest, body: Data) -> (Int, Data)? {
        let method = request.httpMethod ?? "GET"
        let url = request.url!
        let parts = url.path.split(separator: "/").map(String.init)
        // Only this relay's room is logged: a peer of an earlier test may still be polling its own.
        if parts.contains(keys.room) { lock.withLock { log.append("\(method) /\(parts.joined(separator: "/"))") } }
        if lock.withLock({ down }) { return nil }
        if lock.withLock({ hangs }) { return (0, Data()) }
        if method == "GET" && !parts.contains("rooms") {
            lock.withLock { probes += 1 }
            return (200, Data("{\"relay\":\"wisp-study\",\"version\":1}".utf8))
        }
        guard request.value(forHTTPHeaderField: "Wisp-Relay") == "1" else { return (426, Data("Wisp-Relay 1 only".utf8)) }
        if parts.contains(keys.room), lock.withLock({ () -> Bool in if busyNext > 0 { busyNext -= 1; return true }; return false }) {
            return (503, Data("{\"error\":\"中转服务器正忙，请稍后再试。\",\"retryAfter\":0}".utf8))
        }
        let token = request.value(forHTTPHeaderField: "Authorization")?.replacingOccurrences(of: "Bearer ", with: "") ?? ""
        let roomIndex = parts.firstIndex(of: "rooms").map { $0 + 1 } ?? parts.count
        guard roomIndex < parts.count else { return (404, Data()) }
        let room = parts[roomIndex]
        let side = roomIndex + 1 < parts.count ? parts[roomIndex + 1] : nil

        if method == "PUT" && side == nil {
            return lock.withLock {
                if let existing = rooms[room] {
                    if existing.token != token { return (401, otherTokenBody) }
                } else {
                    if let key, request.value(forHTTPHeaderField: "Wisp-Relay-Key") != key {
                        keyRefusals += 1
                        return (401, Data("{\"error\":\"这个中转服务器只为电脑开房间。\",\"code\":\"key\"}".utf8))
                    }
                    rooms[room] = Room(token: token)
                }
                return (200, Data("{\"room\":\"\(room)\"}".utf8))
            }
        }
        let known: Room? = lock.withLock { rooms[room] }
        guard let r = known else { return (404, Data()) }
        guard r.token == token else { return (401, Data()) }

        switch (method, side) {
        case ("DELETE", nil):
            lock.withLock { rooms[room] = nil }
            return (204, Data())
        case ("GET", nil):
            let desk = lock.withLock { deskSeen }
            return (200, Data("{\"desk\":\(desk.map { String($0) } ?? "null"),\"phone\":0}".utf8))
        case ("POST", "desk"?):
            let fail = lock.withLock { () -> Bool in
                if failPosts > 0 { failPosts -= 1; return true }
                return false
            }
            if fail { return nil }
            if lock.withLock({ swallowPosts }) { return (200, Data("{\"seq\":1}".utf8)) }
            guard let plain = try? Seal.open(body, key: keys.toDesk, room: keys.room, to: .desk), let frame = Frame(bytes: plain) else { return (200, Data("{\"seq\":0}".utf8)) }
            switch shared?.heard(frame, by: self) {
            case .passOver?:
                lock.withLock { asked.append(frame.head) }
                return (200, Data("{\"seq\":1}".utf8))
            case .again(let last)?:
                lock.withLock { asked.append(frame.head); enqueue(last, room: room) }
                return (200, Data("{\"seq\":1}".utf8))
            case .answer?, nil:
                break
            }
            let answers = lock.withLock { () -> [Frame] in
                asked.append(frame.head)
                var r = rooms[room]!
                let seq = r.next["desk"]!
                r.next["desk"] = seq + 1
                rooms[room] = r
                return []
            } + desk(frame)
            lock.withLock { for answer in answers { enqueue(answer, room: room) } }
            if lock.withLock({ () -> Bool in if dieAfterNextPost { dieAfterNextPost = false; down = true; return true }; return false }) { return nil }
            return (200, Data("{\"seq\":1}".utf8))
        case ("GET", "phone"?):
            let query = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
            let after = UInt64(query.first { $0.name == "after" }?.value ?? "0") ?? 0
            XCTAssertEqualWait(query.first { $0.name == "wait" }?.value, "25")
            // Waits a little for a frame, as the relay waits up to `wait` seconds (shortened for the tests).
            for _ in 0..<15 {
                let any = lock.withLock { () -> Bool in
                    guard var r = rooms[room] else { return false }
                    r.queues["phone"]!.removeAll { $0.seq <= after }
                    rooms[room] = r
                    return !r.queues["phone"]!.isEmpty
                }
                if any { break }
                Thread.sleep(forTimeInterval: 0.02)
            }
            return lock.withLock { () -> (Int, Data)? in
                if down { return nil }
                guard let r = rooms[room] else { return (404, Data()) }
                var frames = r.queues["phone"]!
                if repeatNext { repeatNext = false; frames = delivered + frames }
                if frames.isEmpty { return (204, Data()) }
                delivered = r.queues["phone"]!
                var out = Data()
                for (seq, bytes) in frames {
                    withUnsafeBytes(of: seq.bigEndian) { out.append(contentsOf: $0) }
                    withUnsafeBytes(of: UInt32(bytes.count).bigEndian) { out.append(contentsOf: $0) }
                    out.append(bytes)
                }
                if loseNextAnswer { loseNextAnswer = false; return nil }
                return (200, out)
            }
        default:
            return (400, Data())
        }
    }
}

/// The desk polling two relays of one pairing (docs/dev/mobile.md, "Two relays"): a request is answered on the relay
/// it came by; an id seen before is passed over when it comes by the same relay, and answered again when it comes by
/// another (8), but an `ask` is not asked twice; what the desk sends by itself goes to the relay the phone was last
/// heard on.
final class FakeDesk: @unchecked Sendable {
    private let lock = NSLock()
    private var ids: [String: ObjectIdentifier] = [:]
    /// The last frame of an `ask` that ended, by its id: sent again when the ask comes by another relay.
    private var ended: [String: Frame] = [:]
    private(set) weak var last: FakeRelay?

    enum Heard { case answer, passOver, again(Frame) }

    /// A frame of the phone came by `relay`: answered, passed over (an id seen by this relay before, or an `ask`
    /// still running), or an ended ask's last frame sent again.
    func heard(_ frame: Frame, by relay: FakeRelay) -> Heard {
        lock.withLock {
            last = relay
            guard let id = frame.head["id"].string else { return .answer }
            let before = ids[id]
            ids[id] = ObjectIdentifier(relay)
            guard let before else { return .answer }
            if before == ObjectIdentifier(relay) { return .passOver }
            if frame.head["do"].text == "ask" { return ended[id].map { .again($0) } ?? .passOver }
            return .answer
        }
    }

    /// The `ask` of this id ended with this frame (sent on the relay it was on then).
    func end(_ id: String, with frame: Frame) {
        lock.withLock { ended[id] = frame }
    }

    var lastRelay: FakeRelay? { lock.withLock { last } }

    /// A frame sent by the desk itself (an event of an `ask`), on the relay the phone was last heard on.
    func says(_ frame: Frame) {
        lastRelay?.deskSays(frame)
    }
}

/// A check that does not stop the relay's thread.
func XCTAssertEqualWait(_ a: String?, _ b: String) {
    if a != b { FakeRelay.current?.badWait = true }
}

extension FakeRelay {
    nonisolated(unsafe) static var waits = [ObjectIdentifier: Bool]()
    var badWait: Bool {
        get { Self.waits[ObjectIdentifier(self)] ?? false }
        set { Self.waits[ObjectIdentifier(self)] = newValue }
    }
}

final class FakeRelayProtocol: URLProtocol, @unchecked Sendable {
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        let request = self.request
        DispatchQueue.global().async { [self] in
            var body = request.httpBody ?? Data()
            if body.isEmpty, let stream = request.httpBodyStream {
                stream.open()
                var buffer = [UInt8](repeating: 0, count: 64 * 1024)
                while stream.hasBytesAvailable {
                    let n = stream.read(&buffer, maxLength: buffer.count)
                    if n <= 0 { break }
                    body.append(buffer, count: n)
                }
                stream.close()
            }
            guard let relay = request.url?.host().flatMap({ FakeRelay.byHost[$0] }) ?? FakeRelay.current, let (status, data) = relay.handle(request, body: body) else {
                client?.urlProtocol(self, didFailWithError: URLError(.networkConnectionLost))
                return
            }
            // Held: nothing is said until the request is cancelled (or times out).
            if status == 0 { return }
            let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: "HTTP/1.1", headerFields: ["Content-Type": status == 200 && data.first != UInt8(ascii: "{") ? "application/octet-stream" : "application/json"])!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: data)
            client?.urlProtocolDidFinishLoading(self)
        }
    }

    override func stopLoading() {}

    static func session() -> URLSession {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [FakeRelayProtocol.self]
        return URLSession(configuration: configuration)
    }
}
