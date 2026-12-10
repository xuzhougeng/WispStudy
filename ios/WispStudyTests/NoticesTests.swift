import XCTest
@testable import WispStudy

/// What the computer tells by itself (`notice`), from the relay to the shelf.
final class NoticesTests: XCTestCase {
    let secret = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
    var relay: FakeRelay!

    override func setUp() {
        relay = FakeRelay(secret: secret) { frame in
            guard frame.head["do"].text == "hello" else { return [] }
            return [Frame(head: ["v": 1, "re": frame.head["id"], "ok": ["name": "书房的 Mac", "app": "0.33.0", "contract": 1, "libraries": []]])]
        }
        FakeRelay.current = relay
    }

    override func tearDown() {
        FakeRelay.current = nil
    }

    static func note(_ id: String, what: String = "answer", conversation: String = "C-1") -> JSON {
        ["kind": "notice", "id": .string(id), "at": "2026-12-08T09:30:00.000Z", "library": "L-1", "libraryName": "根尖", "what": .string(what), "conversation": .string(conversation), "paper": "", "said": "助手答完了：「根尖」", "error": false]
    }

    func testANoteIsReadAsANoticeAndOneOfAnotherKindIsPassedOver() throws {
        let notice = try XCTUnwrap(Notice(Self.note("N-1")))
        XCTAssertEqual(notice.what, .answer)
        XCTAssertEqual(notice.libraryName, "根尖")
        XCTAssertEqual(notice.conversation, "C-1")
        XCTAssertNil(Notice(Self.note("N-2", what: "later")))
        XCTAssertNil(Notice(["kind": "notice", "library": "L-1", "what": "run"]), "no id")
        XCTAssertNil(Notice(["kind": "unpaired"]))
    }

    func testTheComputersNoticeComesThroughTheRelayAndOneReadBeforeListeningWaits() async throws {
        let pairing = Pairing(relay: URL(string: "https://relay.test/base")!, secret: Base64URL.encode(secret), name: "Mac", pairedAt: Date())
        let peer = try XCTUnwrap(RelayPeer(pairing: pairing, session: FakeRelayProtocol.session(), deviceId: String(repeating: "a", count: 32), deviceName: "Test", watchNetwork: false))
        _ = try await peer.hello()
        relay.deskSays(Frame(head: ["v": 1, "note": Self.note("N-1")]))
        relay.deskSays(Frame(head: ["v": 1, "note": Self.note("N-2", what: "later")]))
        relay.deskSays(Frame(head: ["v": 1, "note": Self.note("N-3", what: "run", conversation: "")]))
        // Read by one look, before anyone listens: kept for the first who does.
        await peer.lookOnce()
        var notices = peer.notices().makeAsyncIterator()
        let first = await notices.next()
        let second = await notices.next()
        XCTAssertEqual(first?.id, "N-1")
        XCTAssertEqual(second?.id, "N-3")
        XCTAssertEqual(second?.what, .run)
        // The link goes on answering.
        let hello = try await peer.hello()
        XCTAssertEqual(hello.name, "书房的 Mac")
    }

    @MainActor
    func testANoticeIsShownOnceAndNotForTheConversationOnScreen() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "notices-\(UUID().uuidString)"))
        let notices = Notices(defaults: defaults, center: nil)
        let one = try XCTUnwrap(Notice(Self.note("N-1")))
        XCTAssertTrue(notices.take(one, active: true))
        XCTAssertFalse(notices.take(one, active: true), "read again from another relay")
        // A newer word of the same conversation takes the place of the one before.
        let again = try XCTUnwrap(Notice(Self.note("N-2")))
        XCTAssertTrue(notices.take(again, active: true))
        XCTAssertEqual(notices.recent.map(\.id), ["N-2"])
        // The conversation on screen says it itself while the app is in front; in the background it is told.
        notices.showing = "C-2"
        XCTAssertFalse(notices.take(try XCTUnwrap(Notice(Self.note("N-3", conversation: "C-2"))), active: true))
        XCTAssertEqual(notices.freshened?.id, "N-3", "the conversation on screen reads itself again")
        XCTAssertTrue(notices.take(try XCTUnwrap(Notice(Self.note("N-4", conversation: "C-2"))), active: false))
        // Kept across a launch, heard ones too.
        let later = Notices(defaults: defaults, center: nil)
        XCTAssertEqual(later.recent.map(\.id), ["N-4", "N-2"])
        XCTAssertFalse(later.take(one, active: false))
        // Opened: off the shelf, and where it leads.
        later.open(later.recent[0])
        XCTAssertEqual(later.recent.map(\.id), ["N-2"])
        XCTAssertEqual(later.toOpen?.id, "N-4")
        XCTAssertEqual(Notices.routes(one), [.library(id: "L-1", name: "根尖"), .conversation(library: "L-1", id: "C-1", paper: nil)])
        XCTAssertEqual(Notices.routes(try XCTUnwrap(Notice(Self.note("N-5", what: "run", conversation: "")))), [.library(id: "L-1", name: "根尖")])
        later.forget()
        XCTAssertTrue(later.recent.isEmpty)
    }

    @MainActor
    func testARunAboutAPaperOpensThePaperAndIsNotShownWhileThePaperIs() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "notices-\(UUID().uuidString)"))
        let notices = Notices(defaults: defaults, center: nil)
        func made(_ id: String) throws -> Notice {
            var note = Self.note(id, what: "run", conversation: "").object
            note["paper"] = "P-1"
            note["said"] = "「根尖」的播客做好了（3 分钟），已存为这篇的附件"
            return try XCTUnwrap(Notice(.object(note)))
        }
        XCTAssertEqual(Notices.routes(try made("N-1")), [.library(id: "L-1", name: "根尖"), .paper(library: "L-1", paper: "P-1", title: "")])
        // On screen, the paper's row says it is done: the paper reads itself again instead.
        notices.showingPaper = ShellView.paper(on: [.library(id: "L-1", name: "根尖"), .paper(library: "L-1", paper: "P-1", title: "Roots")])
        XCTAssertFalse(notices.take(try made("N-2"), active: true))
        XCTAssertEqual(notices.freshened?.id, "N-2")
        XCTAssertTrue(notices.take(try made("N-3"), active: false), "in the background it is told")
        notices.showingPaper = ShellView.paper(on: [.library(id: "L-1", name: "根尖"), .paper(library: "L-1", paper: "P-1", title: "Roots"), .podcasts(library: "L-1", title: "根尖")])
        XCTAssertNil(notices.showingPaper)
        XCTAssertTrue(notices.take(try made("N-4"), active: true))
    }
}
