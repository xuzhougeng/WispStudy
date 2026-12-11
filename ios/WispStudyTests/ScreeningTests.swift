import XCTest
@testable import WispStudy

/// 筛选 on the phone: the demo's queue decided and taken back, and a decision that does not arrive coming back.
final class ScreeningTests: XCTestCase {
    /// The demo, with every `screen` refused as a computer that cannot be reached would leave it.
    final class Unreached: Peer, @unchecked Sendable {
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
        func screen(library: String, paper: String, status: String, write: Int?) async throws -> Screened { throw PeerError.away() }
    }

    /// The demo's library halfway through its screening.
    private var library: String {
        get throws { try XCTUnwrap(DemoFixtures.bundled.libraries.first { $0["name"].text == "根的单细胞图谱" })["id"].text }
    }

    /// Waits until what is sent has been answered.
    @MainActor
    private func settled(_ screening: Screening) async {
        for _ in 0..<200 where screening.sending { try? await Task.sleep(for: .milliseconds(10)) }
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
        for _ in 0..<400 where !screening.ended {
            if screening.current != nil {
                for _ in 0..<3 where screening.current != nil { screening.decide("uncertain") }
            } else {
                try? await Task.sleep(for: .milliseconds(5))
            }
        }
        await settled(screening)
        let ids = screening.decided.map { $0.paper["id"].text }
        XCTAssertTrue(screening.ended)
        XCTAssertEqual(ids.count, 40)
        XCTAssertEqual(Set(ids).count, 40)
        XCTAssertEqual(screening.total, 0)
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
        let screening = Screening(library: try library, peer: Unreached())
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
