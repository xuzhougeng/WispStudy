import XCTest
@testable import WispStudy

/// The offline shelf: answers kept per pairing, read back, replaced by fresh ones, cleared; given when the computer
/// cannot answer; the PDFs of two computers kept apart and those kept for offline left by the cap.
final class OfflineShelfTests: XCTestCase {
    var root: URL!

    override func setUp() {
        root = FileManager.default.temporaryDirectory.appendingPathComponent("shelf-" + UUID().uuidString, isDirectory: true)
    }

    override func tearDown() {
        try? FileManager.default.removeItem(at: root)
    }

    func testAnAnswerIsKeptReadBackAndReplacedByAFreshOne() {
        let shelf = OfflineShelf(room: "aaaa1111bbbb2222cccc3333dddd4444", root: root)
        XCTAssertNil(shelf.kept("list_papers", ["library": "L-1"]))
        shelf.keep("list_papers", ["library": "L-1", "limit": 200], ["papers": [["id": "P-1"]]])
        XCTAssertEqual(shelf.kept("list_papers", ["library": "L-1", "limit": 200])?.json["papers"][0]["id"].text, "P-1")
        // Other arguments are another answer.
        XCTAssertNil(shelf.kept("list_papers", ["library": "L-1", "limit": 50]))
        XCTAssertNil(shelf.kept("get_paper", ["library": "L-1", "limit": 200]))
        shelf.keep("list_papers", ["limit": 200, "library": "L-1"], ["papers": [["id": "P-2"]]])
        XCTAssertEqual(shelf.kept("list_papers", ["library": "L-1", "limit": 200])?.json["papers"][0]["id"].text, "P-2", "the keys' order does not matter, the fresh answer replaced the kept one")
        // Pictures are not kept.
        shelf.keep("view_page", ["paperId": "P-1", "page": 2], ["page": 2])
        XCTAssertNil(shelf.kept("view_page", ["paperId": "P-1", "page": 2]))
    }

    func testTwoPairingsKeepTheirOwnAndOneIsForgottenAlone() {
        let home = OfflineShelf(room: "1111111111111111aaaaaaaaaaaaaaaa", root: root)
        let lab = OfflineShelf(room: "2222222222222222bbbbbbbbbbbbbbbb", root: root)
        home.keep("hello", [:], ["name": "家里的 Mac"])
        lab.keep("hello", [:], ["name": "实验室的 PC"])
        XCTAssertEqual(home.kept("hello", [:])?.json["name"].text, "家里的 Mac")
        XCTAssertEqual(lab.kept("hello", [:])?.json["name"].text, "实验室的 PC")
        XCTAssertNotEqual(home.scope, lab.scope)
        home.forget()
        XCTAssertNil(home.kept("hello", [:]))
        XCTAssertEqual(lab.kept("hello", [:])?.json["name"].text, "实验室的 PC")
        XCTAssertGreaterThan(OfflineShelf.size(root: root), 0)
        OfflineShelf.clear(root: root)
        XCTAssertNil(lab.kept("hello", [:]))
        XCTAssertEqual(OfflineShelf.size(root: root), 0)
    }

    func testTheAnswersReadLongestAgoGoFirstAndTheKeptListStays() throws {
        let shelf = OfflineShelf(room: "3333333333333333cccccccccccccccc", root: root)
        var list = KeptList()
        list.libraries = ["L-1"]
        list.write(shelf)
        let big = JSON.string(String(repeating: "x", count: 4000))
        for n in 0..<5 { shelf.keep("get_paper", ["paperId": .number(Double(n))], ["text": big]) }
        shelf.settle()
        // The first two read long ago, and the list older still.
        for n in 0..<2 { try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSince1970: 1_000_000)], ofItemAtPath: fileOf(shelf, ["paperId": .number(Double(n))]).path) }
        try FileManager.default.setAttributes([.modificationDate: Date(timeIntervalSince1970: 1)], ofItemAtPath: KeptList.url(shelf).path)
        OfflineShelf.trim(root: root, cap: OfflineShelf.size(root: root) - 5000)
        XCTAssertNil(shelf.kept("get_paper", ["paperId": 0]))
        XCTAssertNil(shelf.kept("get_paper", ["paperId": 1]))
        XCTAssertNotNil(shelf.kept("get_paper", ["paperId": 2]))
        XCTAssertNotNil(shelf.kept("get_paper", ["paperId": 4]))
        XCTAssertEqual(KeptList.read(shelf).libraries, ["L-1"], "the list of what was kept is never taken by the cap")
    }

    private func fileOf(_ shelf: OfflineShelf, _ args: [String: JSON]) -> URL {
        let key: JSON = ["tool": "get_paper", "args": .object(args)]
        return shelf.folder.appendingPathComponent(sha256Hex(key.data()) + ".json")
    }

    // MARK: answering

    actor Box<T: Sendable> {
        var value: T
        init(_ value: T) { self.value = value }
        func set(_ value: T) { self.value = value }
    }

    func testAFreshAnswerIsKeptAndTheKeptOneGivenWhenTheRequestFailsSo() async throws {
        let shelf = OfflineShelf(room: "4444444444444444dddddddddddddddd", root: root)
        let fresh = try await shelf.answer("get_paper", ["paperId": "P-1"], presence: { .here }) { CallAnswer(json: ["title": "根尖"]) }
        XCTAssertEqual(fresh.json["title"].text, "根尖")
        let served = expectation(forNotification: OfflineShelf.served, object: shelf)
        let kept = try await shelf.answer("get_paper", ["paperId": "P-1"], presence: { .connecting }) { throw PeerError.offline() }
        XCTAssertEqual(kept.json["title"].text, "根尖")
        await fulfillment(of: [served], timeout: 2)
        // What the computer refused is not covered over by the kept answer.
        do {
            _ = try await shelf.answer("get_paper", ["paperId": "P-1"], presence: { .here }) { throw PeerError(code: .notFound, message: "没有") }
            XCTFail()
        } catch let error as PeerError {
            XCTAssertEqual(error.code, .notFound)
        }
        // Nothing kept: the failure is the screen's.
        do {
            _ = try await shelf.answer("get_paper", ["paperId": "P-2"], presence: { .offline }) { throw PeerError.offline() }
            XCTFail()
        } catch let error as PeerError {
            XCTAssertEqual(error.code, .offline)
        }
    }

    func testTheKeptAnswerIsGivenOnceTheComputerIsKnownAwayWithoutWaitingForTheRequest() async throws {
        let shelf = OfflineShelf(room: "5555555555555555eeeeeeeeeeeeeeee", root: root)
        shelf.keep("hello", [:], ["name": "书房的 Mac"])
        let start = ContinuousClock.now
        let answer = try await shelf.answer("hello", [:], presence: { .away }) {
            try await Task.sleep(for: .seconds(40))
            return CallAnswer(json: ["name": "太晚了"])
        }
        XCTAssertEqual(answer.json["name"].text, "书房的 Mac")
        XCTAssertLessThan(ContinuousClock.now - start, .seconds(5))
        // The computer there: its answer waited for, and kept.
        let now = Box(Presence.here)
        let fresh = try await shelf.answer("hello", [:], presence: { await now.value }) {
            try await Task.sleep(for: .milliseconds(300))
            return CallAnswer(json: ["name": "改了名的 Mac"])
        }
        XCTAssertEqual(fresh.json["name"].text, "改了名的 Mac")
        XCTAssertEqual(shelf.kept("hello", [:])?.json["name"].text, "改了名的 Mac")
    }

    func testTheKeptAnswerIsGivenWithoutWaitingForARequestThatDoesNotStop() async throws {
        let shelf = OfflineShelf(room: "6666666666666666ffffffffffffffff", root: root)
        shelf.keep("list_papers", ["library": "L-1", "limit": 200], ["papers": [["id": "P-1"]]])
        let start = ContinuousClock.now
        // A request held where cancelling it does not reach (the link busy elsewhere): the kept answer is given anyway.
        let answer = try await shelf.answer("list_papers", ["library": "L-1", "limit": 200], presence: { .offline }) {
            await Task.detached { try? await Task.sleep(for: .seconds(30)) }.value
            throw PeerError.offline()
        }
        XCTAssertEqual(answer.json["papers"][0]["id"].text, "P-1")
        XCTAssertLessThan(ContinuousClock.now - start, .seconds(5))
    }

    // MARK: through the relay

    func testARelayPeerGivesWhatItLastSawWhenTheRelayIsDown() async throws {
        let secret = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
        let relay = FakeRelay(secret: secret) { frame in
            let id = frame.head["id"]
            switch frame.head["do"].text {
            case "hello": return [Frame(head: ["v": 1, "re": id, "ok": ["name": "书房的 Mac", "libraries": [["id": "L-1", "name": "根尖"]]]])]
            case "call": return [Frame(head: ["v": 1, "re": id, "ok": ["papers": [["id": "P-1", "title": "根尖的细胞"]]]])]
            default: return []
            }
        }
        FakeRelay.current = relay
        defer { FakeRelay.current = nil }
        let pairing = Pairing(relay: URL(string: "https://relay.test/base")!, secret: Base64URL.encode(secret), name: "Mac", pairedAt: Date())
        let peer = try XCTUnwrap(RelayPeer(pairing: pairing, session: FakeRelayProtocol.session(), deviceId: String(repeating: "c", count: 32), deviceName: "Test", watchNetwork: false, offline: root))
        _ = try await peer.hello()
        _ = try await peer.call("list_papers", ["library": "L-1", "limit": 200])
        relay.down = true
        let hello = try await peer.hello()
        XCTAssertEqual(hello.libraries[0]["name"].text, "根尖")
        let papers = try await peer.call("list_papers", ["library": "L-1", "limit": 200]).json
        XCTAssertEqual(papers["papers"][0]["title"].text, "根尖的细胞")
        // Never seen: the screen is told why.
        do { _ = try await peer.call("get_paper", ["library": "L-1", "paperId": "P-1"]); XCTFail() } catch let error as PeerError { XCTAssertEqual(error.code, .offline) }
        // Kept under this pairing's room, and the PDFs and podcasts named by it.
        XCTAssertTrue(FileManager.default.fileExists(atPath: root.appendingPathComponent(relay.keys.room).path))
        XCTAssertEqual(peer.cacheScope, String(relay.keys.room.prefix(12)) + "-")
        await peer.forgetKept()
        XCTAssertFalse(FileManager.default.fileExists(atPath: root.appendingPathComponent(relay.keys.room).path))
    }

    // MARK: the PDFs

    func testTwoComputersPDFsAreApartAndThoseKeptForOfflineStayUnderTheCap() async throws {
        let folder = root.appendingPathComponent("pdf", isDirectory: true)
        let cache = PDFCache(folder: folder)
        for (scope, file) in [("home-", "F-1"), ("lab-", "F-1"), ("home-", "F-2"), ("home-", "F-3")] {
            let name = await cache.name(file, scope: scope)
            try Data(count: 1000).write(to: folder.appendingPathComponent(name + ".pdf"))
        }
        let home = await cache.cached("F-1", scope: "home-")
        let lab = await cache.cached("F-1", scope: "lab-")
        XCTAssertNotNil(home)
        XCTAssertNotNil(lab)
        XCTAssertNotEqual(home, lab)
        let missing = await cache.cached("F-2", scope: "lab-")
        XCTAssertNil(missing)
        await cache.pin("F-2", scope: "home-")
        let pinnedHome = await cache.isPinned("F-2", scope: "home-")
        let pinnedLab = await cache.isPinned("F-2", scope: "lab-")
        XCTAssertTrue(pinnedHome)
        XCTAssertFalse(pinnedLab)
        await cache.trim(cap: 1000)
        let kept = await cache.cached("F-2", scope: "home-")
        XCTAssertNotNil(kept, "pinned: the cap does not take it")
        let size = await cache.size()
        XCTAssertEqual(size, 1000)
        // One computer's files cleared, the other's kept.
        let other = await cache.name("F-9", scope: "lab-")
        try Data(count: 10).write(to: folder.appendingPathComponent(other + ".pdf"))
        await cache.clear(scope: "home-")
        let gone = await cache.cached("F-2", scope: "home-")
        let unpinned = await cache.isPinned("F-2", scope: "home-")
        let stays = await cache.cached("F-9", scope: "lab-")
        XCTAssertNil(gone)
        XCTAssertFalse(unpinned)
        XCTAssertNotNil(stays)
    }
}
