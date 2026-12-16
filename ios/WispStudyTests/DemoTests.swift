import PDFKit
import XCTest
@testable import WispStudy

/// The demo answers from what the real tools answered (ios/Demo/make.sh) and cites sentences that are really
/// on the pages of its PDF.
final class DemoTests: XCTestCase {
    let fixtures = DemoFixtures.bundled

    func testTheFixturesAreThere() throws {
        XCTAssertGreaterThan(fixtures.calls.count, 20)
        XCTAssertEqual(fixtures.libraries.count, 3)
        let paper = try XCTUnwrap(fixtures.demoPaper, "the demo's paper with its PDF")
        XCTAssertTrue(paper.title.hasPrefix("Cell Identity"))
        XCTAssertNotNil(fixtures.file(paper.file))
        XCTAssertNil(fixtures.file("R-not-there"))
    }

    @MainActor
    func testEveryQuotationIsOnItsPage() throws {
        let paper = try XCTUnwrap(fixtures.demoPaper)
        let document = try XCTUnwrap(PDFDocument(data: XCTUnwrap(fixtures.file(paper.file))))
        XCTAssertEqual(document.pageCount, 4)
        for (key, cite) in DemoScript.cites {
            let page = try XCTUnwrap(document.page(at: cite.page - 1))
            let found = try XCTUnwrap(PDFKitView.find(cite.quote, on: page, in: document), "\(key) is not found on page \(cite.page)")
            XCTAssertEqual(found.pages, [page], key)
            // The whole quotation, not a shortened beginning of it.
            let text = (found.string ?? "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
            XCTAssertEqual(text, cite.quote.split(whereSeparator: \.isWhitespace).joined(separator: " "), key)
        }
    }

    func testTheKnownQuestionsCiteIntoTheDemosPaper() throws {
        let paper = try XCTUnwrap(fixtures.demoPaper)
        let script = DemoScript(fixtures: fixtures)
        for question in DemoScript.suggestions + ["Which cell types does the article find?", "细胞是怎么聚类的？", "How was the quiescent centre found?", "总结一下这篇文章"] {
            let reply = script.reply(to: Question(library: paper.library, paper: paper.paper, conversation: nil, text: question))
            let links = reply.text.matches(of: /\]\((wisp-study:[^)]+)\)/).compactMap { OpenLink(String($0.1)) }
            XCTAssertFalse(links.isEmpty, question)
            XCTAssertFalse(reply.tools.isEmpty, question)
            for link in links {
                XCTAssertEqual(link.library, paper.library)
                XCTAssertEqual(link.paper, paper.paper)
                XCTAssertEqual(link.file, paper.file)
                XCTAssertTrue(DemoScript.cites.values.contains { $0.page == link.page && $0.quote == link.quote }, link.quote)
            }
        }
        let other = script.reply(to: Question(library: paper.library, paper: nil, conversation: nil, text: "今天天气怎么样？"))
        XCTAssertTrue(other.text.contains("演示"))
        XCTAssertTrue(other.tools.isEmpty)
    }

    func testTheAnswerIsStreamedWithoutCuttingALink() {
        let text = "a [Demo 2026 p.3](wisp-study://open?library=L&paper=P&page=3) b"
        let pieces = DemoScript.pieces(text)
        XCTAssertEqual(pieces.joined(), text)
        XCTAssertTrue(pieces.contains("[Demo 2026 p.3](wisp-study://open?library=L&paper=P&page=3)"))
    }

    func testTheDemoPeerAnswersLikeTheComputer() async throws {
        let peer = DemoPeer(pace: 0)
        let hello = try await peer.hello()
        XCTAssertEqual(hello.libraries.array.count, 3)
        let paper = try XCTUnwrap(fixtures.demoPaper)
        let papers = try await peer.call("list_papers", ["library": .string(paper.library), "query": "root tip"]).json
        XCTAssertEqual(papers["papers"].array.map { $0["id"].text }, [paper.paper])
        let record = try await peer.call("get_paper", ["library": .string(paper.library), "paperId": .string(paper.paper)]).json
        XCTAssertEqual(record["title"].text, paper.title)
        let marks = try await peer.call("list_pdf_annotations", ["library": .string(paper.library), "paperId": .string(paper.paper), "limit": 50]).json
        XCTAssertEqual(marks["annotations"].array.count, 4)
        do {
            _ = try await peer.call("get_paper", ["library": .string(paper.library), "paperId": "P-none"])
            XCTFail("a paper that is not there")
        } catch let error as PeerError {
            XCTAssertEqual(error.code, .notFound)
        }

        // A file comes in parts that make the whole, with its hash.
        var whole = Data()
        var hash: String?
        for try await part in peer.file(library: paper.library, paper: paper.paper, file: paper.file, from: 0) {
            XCTAssertEqual(part.from, whole.count)
            whole.append(part.bytes)
            hash = part.sha256
        }
        XCTAssertEqual(whole, fixtures.file(paper.file))
        XCTAssertEqual(hash, sha256Hex(whole))

        // A question asked in the demo is in 历史 afterwards.
        let asking = peer.ask(Question(library: paper.library, paper: paper.paper, conversation: nil, text: "细胞是怎么聚类的？"))
        var events: [AskEvent] = []
        for await event in asking.events { events.append(event) }
        guard case .started(let conversation, _) = events.first, case .done(_, false, let shown) = events.last else { return XCTFail("\(events)") }
        let streamed = events.compactMap { if case .text(let add) = $0 { add } else { nil } }.joined()
        XCTAssertEqual(streamed, shown)
        let history = try await peer.call("list_note_sources", ["library": .string(paper.library), "paperId": .string(paper.paper)]).json
        XCTAssertEqual(history["conversations"][0]["id"].text, conversation)
        let read = try await peer.call("read_conversation", ["library": .string(paper.library), "id": .string(conversation)]).json
        XCTAssertEqual(ConversationView.turns(of: read).first?.answer, shown)
    }

    func testAnOldConversationIsDrawnFromItsShownText() throws {
        let read = try XCTUnwrap(fixtures.calls.first { $0.tool == "read_conversation" }?.answer)
        let turns = ConversationView.turns(of: read)
        XCTAssertEqual(turns.count, read["questions"].int)
        XCTAssertTrue(read["messages"].array.filter { $0["role"].text == "assistant" }.allSatisfy { $0["shown"].string != nil })
    }

    /// A citation that names a page and no file opens the paper's first PDF, and one into a paper with no PDF
    /// is said where it was touched: nothing is put on the stack.
    @MainActor
    func testACitationWithNoFileIsAnsweredBeforeLeavingTheAnswer() async throws {
        let paper = try XCTUnwrap(fixtures.demoPaper)
        let router = Router(peer: DemoPeer(pace: 0))
        await router.openFirstPDF(OpenLink(library: paper.library, paper: paper.paper, page: 2, quote: "x"))
        XCTAssertEqual(router.path, [.pdf(PDFTarget(library: paper.library, paper: paper.paper, file: paper.file, title: paper.title, page: 2, quote: "x"))])
        XCTAssertNil(router.withoutPDF)

        let bare = try XCTUnwrap(fixtures.calls.first { $0.tool == "get_paper" && !$0.answer["files"].array.contains { $0["format"].text == "pdf" } })
        let link = OpenLink(library: bare.args["library"]?.text ?? "", paper: bare.args["paperId"]?.text ?? "", page: 3)
        let empty = Router(peer: DemoPeer(pace: 0))
        await empty.openFirstPDF(link)
        XCTAssertEqual(empty.path, [])
        XCTAssertEqual(empty.withoutPDF, link)
    }

    /// The list put away on a large screen stays away while something is open on the right, and comes back, for the
    /// next paper as well, once nothing is. A row of the list is marked while what it opened is open.
    @MainActor
    func testTheListPutAwayComesBackWithNothingOpen() {
        let router = Router()
        router.panes = .two
        let paper = Route.paper(library: "L-1", paper: "P-1", title: "题目")
        router.path = [.library(id: "L-1", name: "根尖")]
        router.push(paper, fromList: true)
        XCTAssertTrue(router.isOpen(paper))
        router.listHidden = true
        router.path.append(.pdf(PDFTarget(library: "L-1", paper: "P-1", file: "R-1")))
        router.path.removeLast()
        XCTAssertTrue(router.listHidden)
        router.path.removeLast()
        XCTAssertFalse(router.listHidden)
        XCTAssertFalse(router.isOpen(paper))
    }

    /// 再试一次 only where asking again can bring another answer.
    func testOnlyAFailureThatCanPassIsOfferedAgain() {
        XCTAssertTrue(PeerError.away().mayPass)
        XCTAssertTrue(PeerError.offline().mayPass)
        XCTAssertTrue(PeerError(code: .busy, message: "").mayPass)
        XCTAssertFalse(PeerError(code: .notFound, message: "这篇文献没有 PDF。").mayPass)
        XCTAssertFalse(PeerError(code: .refused, message: "").mayPass)
        XCTAssertFalse(PeerError.unpaired().mayPass)
        XCTAssertFalse(PeerError.appTooOld().mayPass)
    }
}
