import XCTest
@testable import WispStudy

/// `RelayPeer` against the relay's wire played by `FakeRelay`, the desk answering in it.
final class RelayPeerTests: XCTestCase {
    /// A secret of each test's own: a peer of an earlier test still polling never meets this one's room.
    let secret = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
    var relay: FakeRelay!

    /// A desk that answers `hello`, `call` (echoing the tool), `file` (a file of 600 KB in parts from `from`)
    /// and `ask` (two events and done).
    static let file = Data((0..<600_000).map { UInt8($0 % 251) })

    override func setUp() {
        relay = FakeRelay(secret: secret) { frame in
            let head = frame.head
            let id = head["id"]
            switch head["do"].text {
            case "hello":
                return [Frame(head: ["v": 1, "re": id, "ok": ["name": "书房的 Mac", "app": "0.33.0", "contract": 1, "libraries": [["id": "L-1", "name": "根尖", "papers": 3]]]])]
            case "call":
                if head["tool"].text == "view_page" {
                    return [Frame(head: ["v": 1, "re": id, "ok": ["page": 2], "image": ["mimeType": "image/png"]], body: Data([0x89, 0x50, 0x4e, 0x47]))]
                }
                if head["tool"].text == "view_figure" {
                    // An answer larger than a part comes in parts, as a file does: the parts' bytes are its frame.
                    let whole = Frame(head: ["v": 1, "re": id, "ok": ["figure": "F-1"], "image": ["mimeType": "image/jpeg"]], body: RelayPeerTests.file).bytes()
                    let sum = sha256Hex(whole)
                    return stride(from: 0, to: whole.count, by: 256 * 1024).map { at in
                        let size = min(256 * 1024, whole.count - at)
                        return Frame(head: ["v": 1, "re": id, "part": ["from": .number(Double(at)), "size": .number(Double(size)), "total": .number(Double(whole.count)), "sha256": .string(sum), "last": .bool(at + size == whole.count)]], body: whole.subdata(in: at..<at + size))
                    }
                }
                if head["tool"].text == "nope" {
                    return [Frame(head: ["v": 1, "re": id, "error": "这个工具不能从手机上用。", "code": "refused"])]
                }
                if head["tool"].text == "future" {
                    return [Frame(head: ["v": 2, "re": id, "ok": [:]])]
                }
                return [Frame(head: ["v": 1, "re": id, "ok": ["tool": head["tool"], "args": head["args"], "extra": "passed over"]])]
            case "file":
                let from = head["from"].int ?? 0
                var frames: [Frame] = []
                var at = from
                let whole = RelayPeerTests.file
                while at < whole.count {
                    let size = min(256 * 1024, whole.count - at)
                    let last = at + size == whole.count
                    var part: JSON = ["from": .number(Double(at)), "size": .number(Double(size)), "total": .number(Double(whole.count)), "last": .bool(last)]
                    if last, case .object(var o) = part { o["sha256"] = .string(sha256Hex(whole)); part = .object(o) }
                    frames.append(Frame(head: ["v": 1, "re": id, "part": part], body: whole.subdata(in: at..<at + size)))
                    at += size
                }
                return frames
            case "ask":
                return [
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "started", "conversation": "C-9", "model": "m"]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "tool", "call": "t1", "name": "get_paper", "title": "读文献记录", "state": "running"]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "unknown-later", "x": 1]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "tool", "call": "t1", "name": "get_paper", "title": "读文献记录", "state": "done"]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "text", "add": "九类"]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "text", "add": "细胞"]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "done", "conversation": "C-9", "stopped": false, "shown": "九类细胞"]]),
                ]
            default:
                return []
            }
        }
        FakeRelay.current = relay
    }

    override func tearDown() {
        FakeRelay.current = nil
    }

    private func peer() throws -> RelayPeer {
        let pairing = Pairing(relay: URL(string: "https://relay.test/base")!, secret: Base64URL.encode(secret), name: "Mac", pairedAt: Date())
        return try XCTUnwrap(RelayPeer(pairing: pairing, session: FakeRelayProtocol.session(), deviceId: String(repeating: "a", count: 32), deviceName: "Test", watchNetwork: false))
    }

    func testHelloOpensTheRoomAndIsAnswered() async throws {
        let peer = try peer()
        let hello = try await peer.hello()
        XCTAssertEqual(hello.name, "书房的 Mac")
        XCTAssertEqual(hello.contract, 1)
        XCTAssertEqual(hello.libraries[0]["name"].text, "根尖")
        XCTAssertTrue(relay.roomExists())
        XCTAssertEqual(relay.requests.first, "PUT /base/v1/rooms/\(relay.keys.room)")
        let head = try XCTUnwrap(relay.heads.first)
        XCTAssertEqual(head["v"].int, 1)
        XCTAssertEqual(head["do"].text, "hello")
        XCTAssertEqual(head["id"].text.count, 32)
        XCTAssertEqual(head["device"]["id"].text, String(repeating: "a", count: 32))
        XCTAssertEqual(head["device"]["name"].text, "Test")
        XCTAssertEqual(head["device"]["platform"].text, "ios")
        XCTAssertFalse(relay.badWait, "every GET waits 25 seconds")
    }

    func testACallIsAnsweredAndUnknownFieldsArePassedOver() async throws {
        let peer = try peer()
        let answer = try await peer.call("list_papers", ["library": "L-1", "query": "root"])
        XCTAssertEqual(answer.json["tool"].text, "list_papers")
        XCTAssertEqual(answer.json["args"]["query"].text, "root")
        let page = try await peer.call("view_page", ["paperId": "P", "page": 2])
        XCTAssertEqual(page.image, Data([0x89, 0x50, 0x4e, 0x47]))
        XCTAssertEqual(page.mimeType, "image/png")
    }

    func testAnAnswerLargerThanAPartIsReadFromItsParts() async throws {
        let peer = try peer()
        let figure = try await peer.call("view_figure", ["figureId": "F-1"])
        XCTAssertEqual(figure.json["figure"].text, "F-1")
        XCTAssertEqual(figure.mimeType, "image/jpeg")
        XCTAssertEqual(figure.image, RelayPeerTests.file)
    }

    func testAnErrorIsTheComputersSentenceAndANewerVersionAsksForAnUpdate() async throws {
        let peer = try peer()
        do { _ = try await peer.call("nope", [:]); XCTFail() } catch let error as PeerError {
            XCTAssertEqual(error.code, .refused)
            XCTAssertEqual(error.message, "这个工具不能从手机上用。")
        }
        do { _ = try await peer.call("future", [:]); XCTFail() } catch let error as PeerError {
            XCTAssertEqual(error.code, .appTooOld)
        }
    }

    func testALostAnswerIsFetchedAgainAndARepeatedFrameIsPassedOver() async throws {
        let peer = try peer()
        relay.loseNextAnswer = true
        let first = try await peer.call("one", [:])
        XCTAssertEqual(first.json["tool"].text, "one")
        relay.repeatNext = true
        let second = try await peer.call("two", [:])
        XCTAssertEqual(second.json["tool"].text, "two")
        // The repeated frame (the answer to "one") was passed over, not handed to "two".
        let third = try await peer.call("three", [:])
        XCTAssertEqual(third.json["tool"].text, "three")
    }

    func testAPostLostOnTheNetworkIsSentAgain() async throws {
        let peer = try peer()
        relay.failPosts = 1
        let answer = try await peer.call("again", [:])
        XCTAssertEqual(answer.json["tool"].text, "again")
    }

    func testABusyRelayIsTriedAgainAfterWhatItSays() async throws {
        let peer = try peer()
        relay.busyNext = 2
        let answer = try await peer.call("busy", [:])
        XCTAssertEqual(answer.json["tool"].text, "busy")
    }

    func testARestartedRelayIsOpenedAgainAndReadFromZero() async throws {
        let peer = try peer()
        _ = try await peer.call("before", [:])
        relay.restart()
        XCTAssertFalse(relay.roomExists())
        let answer = try await peer.call("after", [:])
        XCTAssertEqual(answer.json["tool"].text, "after")
        XCTAssertTrue(relay.roomExists())
        XCTAssertGreaterThanOrEqual(relay.requests.filter { $0.hasPrefix("PUT") }.count, 2)
        // Read from 0 again: the room opened anew in the same second numbers its frames as the old one did, so an
        // `after` kept from before would have acknowledged them unread.
        XCTAssertTrue(relay.requests.contains { $0.hasPrefix("GET") }, "\(relay.requests)")
    }

    /// A relay with a key opens a room only for the computer: a 401 with code `key` is told apart from another token.
    func testTheRelaysKeyIsToldApartFromAnotherToken() async throws {
        let base = URL(string: "https://relay.test/base")!
        let client = RelayClient(base: base, room: relay.keys.room, token: relay.keys.relayToken, session: FakeRelayProtocol.session())
        relay.key = "only-the-desk"
        do { try await client.open(); XCTFail("opened without the key") } catch { XCTAssertEqual(error as? RelayClient.Failure, .keyed) }
        XCTAssertFalse(relay.roomExists())
        // Opened by the computer: a PUT for a room that is there checks only its token.
        relay.deskOpens()
        try await client.open()
        let other = RelayClient(base: base, room: relay.keys.room, token: "another", session: FakeRelayProtocol.session())
        do { try await other.open(); XCTFail("another token") } catch { XCTAssertEqual(error as? RelayClient.Failure, .unauthorized) }
    }

    /// After a keyed relay restarted the phone's PUT is refused until the computer opened the room again: the
    /// computer is shown away, the pairing stands, the phone backs off and goes on by itself.
    func testAKeyedRelayRestartedWaitsForTheComputerToOpenTheRoom() async throws {
        let peer = try peer()
        _ = try await peer.call("before", [:])
        relay.key = "only-the-desk"
        relay.restart()
        let seen = Seen()
        let watching = Task { for await state in peer.presence() { seen.add(state) } }
        defer { watching.cancel() }
        let asking = Task { try await peer.call("after", [:]) }
        let away = await seen.reaches(.away, within: 10)
        XCTAssertTrue(away, "shown away: \(seen.all)")
        XCTAssertFalse(seen.all.contains(.unpaired), "\(seen.all)")
        XCTAssertGreaterThan(relay.refusals, 0)
        try await Task.sleep(for: .seconds(4))
        // In 4 s: the request at 0, 1, 3 s, the poll at 0, 1, 3 s, the presence once; not a PUT after every answer.
        XCTAssertLessThanOrEqual(relay.refusals, 9, "backs off: \(relay.refusals) PUTs refused")
        relay.deskOpens()
        let answer = try await asking.value
        XCTAssertEqual(answer.json["tool"].text, "after")
        let here = await seen.reaches(.here, within: 10)
        XCTAssertTrue(here, "here again: \(seen.all)")
        XCTAssertFalse(seen.all.contains(.unpaired), "\(seen.all)")
        XCTAssertFalse(relay.requests.contains { $0.hasPrefix("DELETE") })
    }

    /// A 401 on PUT without the key's code (another token holds the room, with or without a code of its own) still
    /// ends the pairing, as before.
    func testA401WithoutTheKeysCodeStillEndsThePairing() async throws {
        for body in [Data(), Data("{\"error\":\"别的令牌占着这个房间。\",\"code\":\"token\"}".utf8)] {
            relay.restart()
            relay.key = "only-the-desk"
            relay.otherTokenBody = body
            relay.takenByAnother()
            let peer = try peer()
            do {
                _ = try await peer.call("x", [:])
                XCTFail("answered in a room another token holds")
            } catch let error as PeerError {
                XCTAssertEqual(error.code, .unpaired)
            }
        }
    }

    func testAFileComesInPartsAndGoesOnFromABreak() async throws {
        let peer = try peer()
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let cache = PDFCache(folder: folder)
        // A break after the first part: the part file holds 256 KB.
        let base = folder.appendingPathComponent(await cache.name("R-1", scope: peer.cacheScope) + ".part")
        try Self.file.prefix(256 * 1024).write(to: base)
        let progress = Held()
        let url = try await cache.fetch("R-1", library: "L-1", paper: "P-1", peer: peer) { held, total in
            progress.set(held, total)
        }
        XCTAssertEqual(try Data(contentsOf: url), Self.file)
        XCTAssertEqual(progress.last.held, Self.file.count)
        XCTAssertEqual(progress.last.total, Self.file.count)
        let fileRequest = try XCTUnwrap(relay.heads.last { $0["do"].text == "file" })
        XCTAssertEqual(fileRequest["from"].int, 256 * 1024)
        // Kept: the second time nothing is asked.
        let asked = relay.heads.count
        _ = try await cache.fetch("R-1", library: "L-1", paper: "P-1", peer: peer) { _, _ in }
        XCTAssertEqual(relay.heads.count, asked)
        await cache.clear()
        let empty = await cache.size()
        XCTAssertEqual(empty, 0)
    }

    func testAnAskGivesItsEventsInOrder() async throws {
        let peer = try peer()
        let asking = peer.ask(Question(library: "L-1", paper: nil, conversation: nil, text: "几类？"))
        var events: [AskEvent] = []
        for await event in asking.events { events.append(event) }
        XCTAssertEqual(events, [
            .started(conversation: "C-9", model: "m"),
            .tool(call: "t1", name: "get_paper", title: "读文献记录", state: .running),
            .tool(call: "t1", name: "get_paper", title: "读文献记录", state: .done),
            .text("九类"), .text("细胞"),
            .done(conversation: "C-9", stopped: false, shown: "九类细胞"),
        ])
        let head = try XCTUnwrap(relay.heads.last { $0["do"].text == "ask" })
        XCTAssertEqual(head["id"].text, asking.id)
        XCTAssertEqual(head["paper"], .null)
        XCTAssertEqual(head["conversation"], .null)
        XCTAssertEqual(head["text"].text, "几类？")
    }

    func testStopNamesTheAsk() async throws {
        let peer = try peer()
        await peer.stop(ask: "0123")
        let head = try XCTUnwrap(relay.heads.last)
        XCTAssertEqual(head["do"].text, "stop")
        XCTAssertEqual(head["ask"].text, "0123")
    }

    func testTheComputerEndingThePairingIsHeard() async throws {
        let peer = try peer()
        _ = try await peer.hello()
        var states = peer.presence().makeAsyncIterator()
        relay.deskSays(Frame(head: ["v": 1, "note": ["kind": "unpaired"]]))
        var seen: [Presence] = []
        while let state = await states.next() {
            seen.append(state)
            if state == .unpaired { break }
        }
        XCTAssertEqual(seen.last, .unpaired)
    }

    func testPresenceFollowsWhenTheDeskWasSeen() async throws {
        relay.deskSeen = 2
        let peer = try peer()
        var states = peer.presence().makeAsyncIterator()
        var seen: [Presence] = []
        while let state = await states.next() {
            seen.append(state)
            if state == .here { break }
        }
        XCTAssertEqual(seen.last, .here)
    }

    func testUnpairingTellsTheDeskAndLeavesTheRoomToIt() async throws {
        let peer = try peer()
        _ = try await peer.hello()
        await peer.unpair()
        XCTAssertEqual(relay.heads.last?["note"]["kind"].string, "unpaired")
        XCTAssertNil(relay.heads.last?["id"].string, "a note, not a request")
        XCTAssertFalse(relay.requests.contains { $0.hasPrefix("DELETE") }, "the computer deletes the room once it read the note")
    }
}

/// The presence a peer went through, for waits with a deadline (a wait on the stream alone would hang a failing test).
final class Seen: @unchecked Sendable {
    private let lock = NSLock()
    private var states: [Presence] = []
    func add(_ state: Presence) { lock.withLock { states.append(state) } }
    var all: [Presence] { lock.withLock { states } }
    /// Whether the last presence is `state` within `seconds`.
    func reaches(_ state: Presence, within seconds: Double) async -> Bool {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            if all.last == state { return true }
            try? await Task.sleep(for: .milliseconds(50))
        }
        return all.last == state
    }
}

/// The last progress a fetch reported.
final class Held: @unchecked Sendable {
    private let lock = NSLock()
    private var value = (held: 0, total: 0)
    func set(_ held: Int, _ total: Int) { lock.withLock { value = (held, total) } }
    var last: (held: Int, total: Int) { lock.withLock { value } }
}
