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
            case "add":
                switch head["text"].text {
                case "10.1038/s41586-020-2649-2":
                    return [Frame(head: ["v": 1, "re": id, "ok": ["outcome": "added", "paperId": "P-7", "title": "Array programming with NumPy", "pdf": "saved", "doi": "10.1038/s41586-020-2649-2", "library": "L-1"]])]
                case "nothing":
                    return [Frame(head: ["v": 1, "re": id, "error": "没有认出要添加的文献：请输入 DOI、PMID、arXiv 编号，或者文献网页（或 PDF）的链接。", "code": "refused"])]
                default:
                    return [Frame(head: ["v": 1, "re": id, "ok": ["outcome": "not_found", "reason": "Crossref 不认识这个 DOI。"]])]
                }
            case "podcast":
                if head["paper"].text == "P-busy" {
                    return [Frame(head: ["v": 1, "re": id, "error": "电脑上已经在做两期播客了，等一期做好再来。", "code": "busy"])]
                }
                return [
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "started"]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "progress", "turns": 1, "seconds": 1]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "unknown-later"]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "progress", "turns": 2, "seconds": .number(2.5)]]),
                    Frame(head: ["v": 1, "re": id, "event": ["kind": "done", "sound": "R-8", "script": "R-9", "seconds": .number(2.5)]]),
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

    @MainActor
    func testReadingPersistsBeforeAcknowledgingAndSendsOnlyInk() async throws {
        let peer = try peer()
        let file = "wisp_" + String(repeating: "a", count: 48)
        let previous = relay.desk
        relay.desk = { frame in
            let id = frame.head["id"]
            switch frame.head["do"].text {
            case "reading": return [Frame(head: ["v":1, "re":id, "ok":["items":[["id":.string(file),"title":"Paper.pdf"]]]])]
            case "readingFile":
                return previous(Frame(head: ["id":id, "do":"file", "from":frame.head["from"]]))
            case "signature":
                XCTAssertEqual(frame.body, Data([255,0]))
                XCTAssertEqual(frame.head["width"].int, 2)
                return [Frame(head: ["v":1, "re":id, "ok":[:]])]
            default: return [Frame(head: ["v":1, "re":id, "ok":[:]])]
            }
        }
        let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        let list = ReadingList(folder: folder)
        await list.receive(peer)
        await list.receive(peer)
        XCTAssertNil(list.problem)
        XCTAssertEqual(list.items.count, 1)
        let item = try XCTUnwrap(list.items.first)
        XCTAssertEqual(try Data(contentsOf: item.url), Self.file)
        XCTAssertEqual(relay.heads.map { $0["do"].text }, ["reading","readingFile","received","reading","received"])
        try await peer.sendSignature(Ink(width: 2, height: 1, mask: Data([255,0])))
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
        XCTAssertEqual(head["device"]["reading"].bool, true, "or the computer offers it no PDF")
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

    func testAPaperAddedIsReadFromItsOneAnswerAndARefusalIsTheComputersSentence() async throws {
        let peer = try peer()
        let added = try await peer.add(library: "L-1", text: "10.1038/s41586-020-2649-2")
        XCTAssertEqual(added, Added(["outcome": "added", "paperId": "P-7", "title": "Array programming with NumPy", "pdf": "saved"]))
        XCTAssertEqual(added.pdf, .saved)
        XCTAssertTrue(added.inLibrary)
        let head = try XCTUnwrap(relay.heads.last { $0["do"].text == "add" })
        XCTAssertEqual(head["library"].text, "L-1")
        XCTAssertEqual(head["text"].text, "10.1038/s41586-020-2649-2")
        let unknown = try await peer.add(library: "L-1", text: "10.9999/nope")
        XCTAssertEqual(unknown.outcome, .notFound)
        XCTAssertEqual(unknown.reason, "Crossref 不认识这个 DOI。")
        XCTAssertFalse(unknown.inLibrary)
        do {
            _ = try await peer.add(library: "L-1", text: "nothing")
            XCTFail("named nothing")
        } catch let error as PeerError {
            XCTAssertEqual(error.code, .refused)
            XCTAssertTrue(error.message.hasPrefix("没有认出要添加的文献"))
            XCTAssertFalse(error.mayPass)
        }
    }

    func testAPodcastsEventsComeInOrderAndAnErrorEndsThem() async throws {
        let peer = try peer()
        var events: [PodcastEvent] = []
        for await event in peer.makePodcast(library: "L-1", paper: "P-1") { events.append(event) }
        XCTAssertEqual(events, [.started(again: false), .progress(turns: 1, seconds: 1), .progress(turns: 2, seconds: 2.5), .done(sound: "R-8", script: "R-9", seconds: 2.5)])
        let head = try XCTUnwrap(relay.heads.last { $0["do"].text == "podcast" })
        XCTAssertEqual(head["library"].text, "L-1")
        XCTAssertEqual(head["paper"].text, "P-1")
        var busy: [PodcastEvent] = []
        for await event in peer.makePodcast(library: "L-1", paper: "P-busy") { busy.append(event) }
        XCTAssertEqual(busy, [.failed(PeerError(code: .busy, message: "电脑上已经在做两期播客了，等一期做好再来。"))])
    }

    @MainActor
    func testAMakingIsFollowedByTheAppToItsEnd() async throws {
        let makings = PodcastMakings()
        // Kept by the test as the app keeps it: a peer let go of closes its link.
        let peer = try peer()
        makings.start(peer: peer, library: "L-1", paper: "P-1")
        XCTAssertEqual(makings.state(library: "L-1", paper: "P-1"), .starting)
        for _ in 0..<100 where makings.state(library: "L-1", paper: "P-1")?.running == true { try await Task.sleep(for: .milliseconds(100)) }
        XCTAssertEqual(makings.state(library: "L-1", paper: "P-1"), .done(seconds: 2.5))
        // The demo makes none, and says why; a refusal is not offered again.
        makings.start(peer: DemoPeer(pace: 0), library: "L-1", paper: "P-2")
        for _ in 0..<100 where makings.state(library: "L-1", paper: "P-2")?.running == true { try await Task.sleep(for: .milliseconds(20)) }
        guard case .failed(let error) = makings.state(library: "L-1", paper: "P-2") else { return XCTFail("the demo made a podcast") }
        XCTAssertEqual(error.code, .refused)
        XCTAssertFalse(error.mayPass)
        makings.forgetFailure(library: "L-1", paper: "P-2")
        XCTAssertNil(makings.state(library: "L-1", paper: "P-2"))
        makings.forgetFailure(library: "L-1", paper: "P-1")
        XCTAssertEqual(makings.state(library: "L-1", paper: "P-1"), .done(seconds: 2.5), "only a failure is let go of")
        withExtendedLifetime(peer) {}
    }

    func testAPodcastsEventsAreReadAsThePageListsThem() {
        XCTAssertEqual(RelayPeer.podcastEvent(["kind": "started"]), .started(again: false))
        XCTAssertEqual(RelayPeer.podcastEvent(["kind": "started", "again": true]), .started(again: true))
        XCTAssertEqual(RelayPeer.podcastEvent(["kind": "progress", "turns": 3, "seconds": .number(41.5)]), .progress(turns: 3, seconds: 41.5))
        XCTAssertEqual(RelayPeer.podcastEvent(["kind": "done", "sound": "R-1", "script": "R-2", "seconds": 180]), .done(sound: "R-1", script: "R-2", seconds: 180))
        guard case .failed(let error) = RelayPeer.podcastEvent(["kind": "failed", "message": "语音服务没有回应。"]) else { return XCTFail("failed") }
        XCTAssertEqual(error.message, "语音服务没有回应。")
        XCTAssertTrue(error.mayPass, "a making that failed may go through when asked again")
        XCTAssertNil(RelayPeer.podcastEvent(["kind": "later", "x": 1]))
    }

    func testWhatBecameOfAPaperAddedIsReadAndAnUnknownOutcomeIsAFailure() {
        let held = Added(["outcome": "held", "paperId": "P-1", "title": "Roots", "pdf": "none", "pdfReason": "没有找到开放获取的全文。", "library": "L-1"])
        XCTAssertEqual(held.outcome, .held)
        XCTAssertEqual(held.pdf, .absent)
        XCTAssertEqual(held.pdfReason, "没有找到开放获取的全文。")
        XCTAssertTrue(held.inLibrary)
        let trashed = Added(["outcome": "in_trash", "paperId": "P-2", "title": "Leaves", "reason": "这篇文献在回收站里，没有导入。"])
        XCTAssertEqual(trashed.outcome, .inTrash)
        XCTAssertNil(trashed.pdf)
        XCTAssertFalse(trashed.inLibrary)
        XCTAssertEqual(Added(["outcome": "not_recognised", "reason": "没有在这个网址里认出文献"]).outcome, .notRecognised)
        XCTAssertEqual(Added(["outcome": "later", "reason": "?"]).outcome, .failed)
        XCTAssertEqual(Added(["outcome": "added", "paperId": "P-3", "pdf": "had"]).pdf, .had)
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
