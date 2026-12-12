import XCTest
@testable import WispStudy

/// 筛选 on the phone: the demo's queue decided and taken back, and a decision that does not arrive coming back. On a
/// slow network: the next page asked for while decisions are on their way, decisions made meanwhile sent together, one
/// without an answer sent again under its id, and one not yet sent taken back on the phone alone.
final class ScreeningTests: XCTestCase {
    /// The demo, with every `screen` refused as a computer that cannot be reached would leave it.
    class Unreached: Peer, @unchecked Sendable {
        let demo = DemoPeer(pace: 0)
        var isDemo: Bool { false }
        func hello() async throws -> Hello { try await demo.hello() }
        func call(_ tool: String, _ args: [String: JSON]) async throws -> CallAnswer { try await demo.call(tool, args) }
        func file(library: String, paper: String, file: String, from: Int) -> AsyncThrowingStream<FilePart, Error> { demo.file(library: library, paper: paper, file: file, from: from) }
        func ask(_ question: Question) -> Asking { demo.ask(question) }
        func stop(ask: String) async {}
        func add(library: String, text: String, id: String, article: ReadArticle?, keeping: Keeping?) async throws -> Added { try await demo.add(library: library, text: text, id: id, article: article, keeping: keeping) }
        func put(_ part: PutPart) async throws -> PutAnswer { try await demo.put(part) }
        func seenNow() async -> Presence { .away }
        func makePodcast(library: String, paper: String) -> AsyncStream<PodcastEvent> { demo.makePodcast(library: library, paper: paper) }
        func presence() -> AsyncStream<Presence> { demo.presence() }
        func unpair() async {}
        func screen(library: String, decisions: [Choice], write: Int?, id: String) async throws -> Screened { throw PeerError.away() }
        func unscreen(library: String, write: Int) async throws -> Screened { try await demo.unscreen(library: library, write: write) }
    }

    /// The demo on a slow network: each `screen` is noted with its id and decisions, waits while `shut`, and the first
    /// `lost` of them get no answer. Every `screening_queue` asked is noted.
    final class Weak: Unreached, @unchecked Sendable {
        var lost = 0
        var shut = false
        var screens: [(id: String, decisions: [Choice])] = []
        var pages: [[String: JSON]] = []
        override func call(_ tool: String, _ args: [String: JSON]) async throws -> CallAnswer {
            if tool == "screening_queue" { pages.append(args) }
            return try await demo.call(tool, args)
        }
        override func screen(library: String, decisions: [Choice], write: Int?, id: String) async throws -> Screened {
            screens.append((id, decisions))
            while shut { try? await Task.sleep(for: .milliseconds(5)) }
            if lost > 0 { lost -= 1; throw PeerError.away() }
            order.append("screen")
            return try await demo.screen(library: library, decisions: decisions, write: write, id: id)
        }
        /// While set, an `unscreen` waits; what reaches the computer is noted in order.
        var undoShut = false
        var order: [String] = []
        override func unscreen(library: String, write: Int) async throws -> Screened {
            while undoShut { try? await Task.sleep(for: .milliseconds(5)) }
            order.append("unscreen")
            return try await demo.unscreen(library: library, write: write)
        }
    }

    /// The demo as a computer of the build before `skip` and `decisions`: neither read, neither said.
    final class Earlier: Unreached, @unchecked Sendable {
        override func call(_ tool: String, _ args: [String: JSON]) async throws -> CallAnswer {
            if args["skip"] != nil { throw PeerError(code: .failed, message: "screening_queue 没有参数 skip。") }
            let answer = try await demo.call(tool, args)
            guard tool == "screening_queue" else { return answer }
            var json = answer.json.object
            json["skipped"] = nil
            return CallAnswer(json: .object(json))
        }
        override func screen(library: String, decisions: [Choice], write: Int?, id: String) async throws -> Screened {
            XCTAssertEqual(decisions.count, 1, "an earlier build is sent one at a time")
            var screened = try await demo.screen(library: library, decisions: decisions, write: write, id: id)
            screened.most = 1
            return screened
        }
    }

    /// The demo's library halfway through its screening.
    private var library: String {
        get throws { try XCTUnwrap(DemoFixtures.bundled.libraries.first { $0["name"].text == "根的单细胞图谱" })["id"].text }
    }

    /// Waits until what is sent has been answered.
    @MainActor
    private func settled(_ screening: Screening) async {
        for _ in 0..<300 where screening.sending { try? await Task.sleep(for: .milliseconds(10)) }
        try? await Task.sleep(for: .milliseconds(30))
    }

    /// Every paper of the queue decided, quickly, several at a time: each comes once, and then the end.
    @MainActor
    private func decideThrough(_ screening: Screening) async {
        for _ in 0..<400 where !screening.ended {
            if screening.current != nil {
                for _ in 0..<3 where screening.current != nil { screening.decide("uncertain") }
            } else {
                try? await Task.sleep(for: .milliseconds(5))
            }
        }
        await settled(screening)
        let ids = screening.decided.map(\.id)
        XCTAssertTrue(screening.ended)
        XCTAssertEqual(ids.count, 40)
        XCTAssertEqual(Set(ids).count, 40)
        XCTAssertEqual(screening.total, 0)
    }

    @MainActor
    func testTheQueueIsDecidedAndTakenBack() async throws {
        let screening = Screening(library: try library, peer: DemoPeer(pace: 0))
        await screening.start()
        XCTAssertEqual(screening.total, 40)
        XCTAssertEqual(screening.queue.count, 20, "a page")
        let first = try XCTUnwrap(screening.current)
        XCTAssertEqual(first["group"].text, "included", "the suggested ones first")
        XCTAssertEqual(first["suggestion"]["verdict"].text, "included")
        screening.decide("included")
        screening.decide("irrelevant")
        await settled(screening)
        XCTAssertEqual(screening.total, 38)
        XCTAssertEqual(screening.decided.map(\.status), ["included", "irrelevant"])
        XCTAssertNotEqual(screening.current?["id"], first["id"])
        // The last one back on top; then the one before it, which is the first.
        await screening.undo()
        await screening.undo()
        XCTAssertEqual(screening.current?["id"], first["id"])
        XCTAssertEqual(screening.total, 40)
        XCTAssertTrue(screening.decided.isEmpty)
        // The queue's pages come in as it is decided, quickly, several at a time: every paper comes, and once.
        await decideThrough(screening)
    }

    @MainActor
    func testAnEarlierComputerIsPagedAsBefore() async throws {
        let screening = Screening(library: try library, peer: Earlier())
        await screening.start()
        await decideThrough(screening)
    }

    @MainActor
    func testTheNextPageComesWhileDecisionsAreOnTheirWay() async throws {
        let slow = Weak()
        slow.shut = true
        let screening = Screening(library: try library, peer: slow)
        await screening.start()
        for _ in 0..<12 { screening.decide("irrelevant") }
        try? await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(screening.unsent, 12, "nothing has arrived")
        XCTAssertGreaterThan(screening.queue.count, 8, "the next page came all the same")
        XCTAssertEqual(slow.pages.last?["skip"]?.array.count, 20, "what the phone holds and decided is skipped")
        let held = screening.queue.map { $0["id"].text } + screening.decided.map(\.id)
        XCTAssertEqual(held.count, Set(held).count)
        slow.shut = false
        await decideThrough(screening)
    }

    @MainActor
    func testDecisionsMadeMeanwhileGoTogether() async throws {
        let slow = Weak()
        slow.shut = true
        let screening = Screening(library: try library, peer: slow)
        await screening.start()
        screening.decide("included")
        try? await Task.sleep(for: .milliseconds(20))
        for _ in 0..<4 { screening.decide("irrelevant") }
        slow.shut = false
        await settled(screening)
        XCTAssertEqual(slow.screens.map(\.decisions.count), [1, 4], "the first alone, the four behind it in one")
        XCTAssertEqual(slow.screens.flatMap(\.decisions).map(\.status), ["included", "irrelevant", "irrelevant", "irrelevant", "irrelevant"])
        XCTAssertEqual(screening.unsent, 0)
        XCTAssertEqual(screening.total, 35)
    }

    @MainActor
    func testADecisionWithoutAnAnswerIsSentAgainUnderItsId() async throws {
        let slow = Weak()
        slow.lost = 2
        let screening = Screening(library: try library, peer: slow, retry: .milliseconds(40)...(.milliseconds(80)))
        await screening.start()
        let first = try XCTUnwrap(screening.current)
        screening.decide("included")
        try? await Task.sleep(for: .milliseconds(15))
        XCTAssertEqual(screening.retrying?.code, .away)
        XCTAssertNil(screening.failure, "it does not come back")
        XCTAssertNotEqual(screening.current?["id"], first["id"])
        await settled(screening)
        XCTAssertEqual(slow.screens.count, 3)
        XCTAssertEqual(Set(slow.screens.map(\.id)).count, 1, "one id for every try")
        XCTAssertNil(screening.retrying)
        XCTAssertEqual(screening.decided.map(\.id), [first["id"].text])
        XCTAssertEqual(screening.total, 39)
    }

    @MainActor
    func testADecisionMadeWhileOneIsTakenBackWaitsForIt() async throws {
        let slow = Weak()
        let screening = Screening(library: try library, peer: slow)
        await screening.start()
        let first = try XCTUnwrap(screening.current)
        screening.decide("included")
        await settled(screening)
        slow.undoShut = true
        let undoing = Task { await screening.undo() }
        try? await Task.sleep(for: .milliseconds(20))
        screening.decide("included")
        try? await Task.sleep(for: .milliseconds(40))
        XCTAssertEqual(slow.order, ["screen"], "nothing is sent while 撤销 is on its way")
        slow.undoShut = false
        await undoing.value
        await settled(screening)
        XCTAssertEqual(slow.order, ["screen", "unscreen", "screen"])
        XCTAssertEqual(screening.current?["id"], first["id"], "the one taken back is the one meant")
        XCTAssertEqual(screening.decided.count, 1)
    }

    @MainActor
    func testAVisitWithDecisionsOnTheirWayIsTakenUpAgain() async throws {
        let slow = Weak()
        slow.shut = true
        let first = Screening.of(library: try library, peer: slow)
        await first.start()
        for _ in 0..<3 { first.decide("irrelevant") }
        XCTAssertTrue(first.sending)
        // Left and come back while they are on their way: the same, and its first page read again without them.
        let again = Screening.of(library: try library, peer: slow)
        XCTAssertTrue(again === first)
        await again.start()
        XCTAssertEqual(again.total, 37, "the computer still counts them; the phone does not")
        let held = Set(again.queue.map { $0["id"].text })
        XCTAssertTrue(again.decided.allSatisfy { !held.contains($0.id) })
        XCTAssertEqual(again.counts.values.reduce(0, +), again.total)
        slow.shut = false
        await settled(again)
        // Nothing on its way: the next visit is a new one.
        XCTAssertFalse(Screening.of(library: try library, peer: slow) === first)
    }

    /// A list with no paper in it says which it is: papers waiting in 筛选, all judged and none included, or an empty library.
    func testAnEmptyListSaysWhy() {
        XCTAssertEqual(EmptyLibrary.of(inbox: 24, waiting: 24, passed: 0, sending: false), .waiting)
        XCTAssertEqual(EmptyLibrary.of(inbox: 24, waiting: nil, passed: 0, sending: false), .waiting, "the list says so before the queue is counted")
        XCTAssertEqual(EmptyLibrary.of(inbox: 24, waiting: 0, passed: 0, sending: false), .waiting, "a computer that cannot count its queue")
        XCTAssertEqual(EmptyLibrary.of(inbox: 1, waiting: 0, passed: 23, sending: true), .waiting, "the last decision is on its way")
        XCTAssertEqual(EmptyLibrary.of(inbox: 4, waiting: 0, passed: 24, sending: false), .passed(24))
        XCTAssertEqual(EmptyLibrary.of(inbox: 0, waiting: 0, passed: 24, sending: false), .passed(24), "all 排除")
        XCTAssertEqual(EmptyLibrary.of(inbox: 0, waiting: nil, passed: 0, sending: false), .counting)
        XCTAssertEqual(EmptyLibrary.of(inbox: 0, waiting: 0, passed: 0, sending: false), .nothing)
    }

    /// The library's list follows the visit to its 筛选, down to the last paper.
    @MainActor
    func testTheListFollowsTheVisit() async throws {
        let (library, peer) = (try library, DemoPeer(pace: 0))
        XCTAssertNil(Screening.visit(library: library, peer: peer))
        let screening = Screening.of(library: library, peer: peer)
        XCTAssertNil(Screening.visit(library: library, peer: peer), "nothing to say before its queue is read")
        await screening.start()
        XCTAssertTrue(Screening.visit(library: library, peer: peer) === screening)
        XCTAssertNil(Screening.visit(library: library, peer: DemoPeer(pace: 0)), "another computer's")
        await decideThrough(screening)
        XCTAssertEqual(Screening.visit(library: library, peer: peer)?.total, 0)
        XCTAssertEqual(Screening.visit(library: library, peer: peer)?.sending, false)
    }

    @MainActor
    func testADecisionNotYetSentIsTakenBackHere() async throws {
        let slow = Weak()
        slow.shut = true
        let screening = Screening(library: try library, peer: slow)
        await screening.start()
        screening.decide("included")
        try? await Task.sleep(for: .milliseconds(20))
        let second = try XCTUnwrap(screening.current)
        screening.decide("irrelevant")
        XCTAssertTrue(screening.canUndo)
        await screening.undo()
        XCTAssertEqual(screening.current?["id"], second["id"])
        XCTAssertEqual(screening.decided.count, 1)
        XCTAssertFalse(screening.canUndo, "the first is on its way: 撤销 waits for it")
        slow.shut = false
        await settled(screening)
        XCTAssertEqual(slow.screens.map(\.decisions.count), [1], "the one taken back was never sent")
        XCTAssertTrue(screening.canUndo)
    }

    @MainActor
    func testAPartIsShownAlone() async throws {
        let screening = Screening(library: try library, peer: DemoPeer(pace: 0))
        await screening.start()
        await screening.show(group: "none")
        XCTAssertEqual(screening.queue.count, screening.counts["none"])
        XCTAssertTrue(screening.queue.allSatisfy { $0["suggestion"].isNull })
    }

    @MainActor
    func testADecisionThatDoesNotArriveComesBack() async throws {
        // No patience: the first try without an answer is the last.
        let screening = Screening(library: try library, peer: Unreached(), patience: .zero)
        await screening.start()
        let first = try XCTUnwrap(screening.current)
        screening.decide("included")
        screening.decide("irrelevant")
        await settled(screening)
        XCTAssertEqual(screening.current?["id"], first["id"], "back where it was, in the order decided")
        XCTAssertTrue(screening.decided.isEmpty)
        XCTAssertEqual(screening.total, 40)
        XCTAssertEqual(screening.failure, PeerError.away().message)
    }

    func testAnOlderPeerCannotScreen() async throws {
        let older = NotesTests.Older()
        do {
            _ = try await older.screen(library: "L", paper: "P", status: "included", write: nil)
            XCTFail("an earlier build's peer has no screen")
        } catch let error as PeerError {
            XCTAssertEqual(error.code, .refused)
        }
    }
}
