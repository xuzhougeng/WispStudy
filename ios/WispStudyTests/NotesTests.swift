import XCTest
@testable import WispStudy

/// 笔记 on the phone: `list_notes` as the demo makes it, and the marks alone from a computer of a build before it.
final class NotesTests: XCTestCase {
    /// The demo, with `list_notes` refused as a computer of an earlier build refuses a tool it does not know.
    final class Older: Peer, @unchecked Sendable {
        let demo = DemoPeer(pace: 0)
        var isDemo: Bool { false }
        func hello() async throws -> Hello { try await demo.hello() }
        func call(_ tool: String, _ args: [String: JSON]) async throws -> CallAnswer {
            if tool == "list_notes" { throw PeerError(code: .refused, message: "手机上不能用「list_notes」：手机只能查看文献库，不能改动它。") }
            return try await demo.call(tool, args)
        }
        func file(library: String, paper: String, file: String, from: Int) -> AsyncThrowingStream<FilePart, Error> { demo.file(library: library, paper: paper, file: file, from: from) }
        func ask(_ question: Question) -> Asking { demo.ask(question) }
        func stop(ask: String) async {}
        func add(library: String, text: String, id: String, article: ReadArticle?, keeping: Keeping?) async throws -> Added { try await demo.add(library: library, text: text, id: id, article: article, keeping: keeping) }
        func put(_ part: PutPart) async throws -> PutAnswer { try await demo.put(part) }
        func seenNow() async -> Presence { .here }
        func makePodcast(library: String, paper: String) -> AsyncStream<PodcastEvent> { demo.makePodcast(library: library, paper: paper) }
        func presence() -> AsyncStream<Presence> { demo.presence() }
        func unpair() async {}
    }

    @MainActor
    func testTheDemosNotesAreItsPapersNotesAndMarks() async throws {
        let paper = try XCTUnwrap(DemoFixtures.bundled.demoPaper)
        let listed = try await Notebook.load(peer: DemoPeer(pace: 0), libraries: [(id: paper.library, name: "")], paper: nil, query: "")
        XCTAssertFalse(listed.marksOnly)
        XCTAssertEqual(listed.total, listed.notes.count)
        XCTAssertGreaterThan(listed.counts[.notes] ?? 0, 0)
        XCTAssertGreaterThan(listed.counts[.highlights] ?? 0, 0)
        // The latest first, each naming its paper; a mark opens its page, the paper's own notes the paper.
        XCTAssertEqual(listed.notes.map(\.at), listed.notes.map(\.at).sorted(by: >))
        XCTAssertTrue(listed.notes.allSatisfy { !$0.paper.isEmpty && !$0.title.isEmpty })
        for note in listed.notes {
            switch note.route {
            case .pdf(let target): XCTAssertTrue(note.kind != .notes && target.page == note.page && target.quote == note.quote)
            case .paper: XCTAssertEqual(note.kind, .notes)
            default: XCTFail("\(note.route)")
            }
        }
        // Searched, every word is found in the note or its paper's record.
        let found = try await Notebook.load(peer: DemoPeer(pace: 0), libraries: [(id: paper.library, name: "")], paper: paper.paper, query: "8,412 cells")
        XCTAssertEqual(found.notes.count, 1)
        XCTAssertEqual(found.notes.first?.kind, .highlights)
    }

    @MainActor
    func testAnOlderComputerGivesItsMarks() async throws {
        let paper = try XCTUnwrap(DemoFixtures.bundled.demoPaper)
        let listed = try await Notebook.load(peer: Older(), libraries: [(id: paper.library, name: "")], paper: paper.paper, query: "")
        XCTAssertTrue(listed.marksOnly)
        XCTAssertNil(listed.counts[.notes])
        XCTAssertGreaterThan(listed.notes.count, 0)
        XCTAssertTrue(listed.notes.allSatisfy { $0.kind != .notes && $0.page > 0 })
    }

    func testMarksThatSayNothingAreNoNotes() {
        let marks: [JSON] = [
            ["id": "A1", "kind": "box", "note": "", "paperId": "P", "resourceId": "R", "page": 1, "quote": "", "updatedAt": "2"],
            ["id": "A2", "kind": "box", "note": "看这里", "paperId": "P", "resourceId": "R", "page": 1, "quote": "", "updatedAt": "2"],
            ["id": "A3", "kind": "cut", "note": "", "paperId": "P", "resourceId": "R", "page": 1, "quote": "", "updatedAt": "2"],
            ["id": "A4", "kind": "underline", "note": "", "paperId": "P", "resourceId": "R", "page": 2, "quote": "words", "updatedAt": "3"],
        ]
        XCTAssertEqual(Notebook.fromMarks(marks).map { $0["kind"].text }, ["comments", "underlines"])
    }
}
