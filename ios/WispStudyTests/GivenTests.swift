import XCTest
@testable import WispStudy

/// What a question carries besides its words (引用给助手, 框一块问) and the translation a reader shows (对照译文).
final class GivenTests: XCTestCase {
    static let passage = Passage(text: "the quiescent centre divides rarely", page: 3, last: 4, file: "F-2")
    /// A PNG's signature and header of a 640×480 picture, as a cut would begin.
    static let png = Data([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 2, 0x80, 0, 0, 1, 0xe0, 8, 2, 0, 0, 0])
    static let jpeg = Data([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3])

    func testAQuoteAndAPictureGoInTheAskAsTheComputerReadsThem() throws {
        let question = Question(library: "L-1", paper: "P-1", conversation: nil, text: "这块图说明什么？",
                                quotes: [Self.passage, Passage(text: "one page", page: 5, last: 5)],
                                pictures: [Cut(mimeType: "image/png", data: Self.png, page: 2), Cut(mimeType: "image/jpeg", data: Self.jpeg, page: 6)])
        let (head, body) = question.wire
        XCTAssertEqual(head["do"].text, "ask")
        XCTAssertEqual(head["paper"].text, "P-1")
        let quotes = head["quotes"].array
        XCTAssertEqual(quotes.count, 2)
        XCTAssertEqual(quotes[0]["text"].text, "the quiescent centre divides rarely")
        XCTAssertEqual(quotes[0]["page"].int, 3)
        XCTAssertEqual(quotes[0]["last"].int, 4)
        XCTAssertEqual(quotes[0]["file"].text, "F-2")
        XCTAssertEqual(quotes[1]["last"], .null, "a passage on one page says no last page")
        XCTAssertEqual(quotes[1]["file"], .null, "the paper's own PDF is named by no file")
        let pictures = head["pictures"].array
        XCTAssertEqual(pictures.map { $0["mimeType"].text }, ["image/png", "image/jpeg"])
        XCTAssertEqual(pictures.map { $0["size"].int }, [Self.png.count, Self.jpeg.count])
        XCTAssertEqual(body, Self.png + Self.jpeg, "the pictures are the body, one after another, in the order listed")

        let plain = Question(library: "L-1", paper: nil, conversation: nil, text: "几类？").wire
        XCTAssertEqual(plain.head["quotes"], .null, "a question with nothing given says nothing of it")
        XCTAssertEqual(plain.head["pictures"], .null)
        XCTAssertTrue(plain.body.isEmpty)
    }

    func testTheAskGoesThroughTheRelayWithItsPicturesAsTheBody() async throws {
        let secret = Data((0..<32).map { _ in UInt8.random(in: 0...255) })
        let heard = Box<(head: JSON, body: Data)?>(nil)
        let relay = FakeRelay(secret: secret) { frame in
            guard frame.head["do"].text == "ask" else { return [] }
            heard.value = (frame.head, frame.body)
            return [Frame(head: ["v": 1, "re": frame.head["id"], "event": ["kind": "done", "conversation": "C-1", "stopped": false, "shown": "看到了"]])]
        }
        FakeRelay.current = relay
        defer { FakeRelay.current = nil }
        let pairing = Pairing(relay: URL(string: "https://relay.test/base")!, secret: Base64URL.encode(secret), name: "Mac", pairedAt: Date())
        let peer = try XCTUnwrap(RelayPeer(pairing: pairing, session: FakeRelayProtocol.session(), deviceId: String(repeating: "b", count: 32), deviceName: "Test", watchNetwork: false))
        let asking = peer.ask(Question(library: "L-1", paper: "P-1", conversation: nil, text: "", quotes: [Self.passage], pictures: [Cut(mimeType: "image/png", data: Self.png, page: 2)]))
        var events: [AskEvent] = []
        for await event in asking.events { events.append(event) }
        XCTAssertEqual(events, [.done(conversation: "C-1", stopped: false, shown: "看到了")])
        let (head, body) = try XCTUnwrap(heard.value)
        XCTAssertEqual(head["quotes"].array.first?["page"].int, 3)
        XCTAssertEqual(head["pictures"].array.first?["size"].int, Self.png.count)
        XCTAssertEqual(body, Self.png)
    }

    func testWhatTheComputerTakesIsReadFromHelloAndAnOlderOneTakesNothing() {
        let hello = Hello(["name": "Mac", "contract": 1, "takes": ["quotes": 6, "quoteChars": 4000, "pictures": 4, "pictureBytes": 393_216, "pictureTypes": ["image/jpeg", "image/png"]]])
        XCTAssertEqual(hello.takes, Takes(quotes: 6, quoteChars: 4000, pictures: 4, pictureBytes: 384 << 10))
        XCTAssertNil(Hello(["name": "Mac", "contract": 1]).takes, "a computer of an earlier build says nothing of it, and is sent none")

        let takes = Takes.demo
        XCTAssertNil(takes.refusal(passages: [Self.passage], cuts: [Cut(mimeType: "image/png", data: Self.png, page: 1)]))
        XCTAssertNotNil(takes.refusal(passages: Array(repeating: Self.passage, count: 7), cuts: []))
        XCTAssertNotNil(takes.refusal(passages: [Passage(text: String(repeating: "字", count: 4001), page: 1, last: 1)], cuts: []))
        XCTAssertNotNil(takes.refusal(passages: [], cuts: Array(repeating: Cut(mimeType: "image/png", data: Self.png, page: 1), count: 5)))
        XCTAssertNotNil(takes.refusal(passages: [], cuts: [Cut(mimeType: "image/jpeg", data: Data(count: 400 << 10), page: 1)]))
    }

    @MainActor
    func testTheBoxHoldsWhatAQuestionTakesAndEmptiesWhenSent() {
        let quoting = Quoting()
        let takes = Takes(quotes: 2, quoteChars: 50, pictures: 1, pictureBytes: 100)
        XCTAssertNil(quoting.add(.passage(Self.passage), library: "L", paper: "P", takes: takes))
        XCTAssertNil(quoting.add(.passage(Self.passage), library: "L", paper: "P", takes: takes), "the same passage twice is one chip")
        XCTAssertEqual(quoting.chips(library: "L", paper: "P").count, 1)
        XCTAssertNil(quoting.add(.passage(Passage(text: "two", page: 1, last: 1)), library: "L", paper: "P", takes: takes))
        XCTAssertNotNil(quoting.add(.passage(Passage(text: "three", page: 1, last: 1)), library: "L", paper: "P", takes: takes))
        XCTAssertNotNil(quoting.add(.passage(Passage(text: String(repeating: "x", count: 51), page: 1, last: 1)), library: "L", paper: "Q", takes: takes))
        XCTAssertNil(quoting.add(.cut(Cut(mimeType: "image/png", data: Self.png, page: 2)), library: "L", paper: "P", takes: takes))
        XCTAssertNotNil(quoting.add(.cut(Cut(mimeType: "image/jpeg", data: Self.jpeg, page: 2)), library: "L", paper: "P", takes: takes))
        XCTAssertTrue(quoting.chips(library: "L", paper: "Q").isEmpty, "each paper has a box of its own")

        let taken = quoting.take(library: "L", paper: "P")
        XCTAssertEqual(taken.passages.count, 2)
        XCTAssertEqual(taken.cuts.count, 1)
        XCTAssertTrue(quoting.chips(library: "L", paper: "P").isEmpty)
        XCTAssertNil(quoting.add(.passage(Passage(text: "later", page: 9, last: 9)), library: "L", paper: "P", takes: takes))
        XCTAssertNil(quoting.add(.passage(Passage(text: "last", page: 9, last: 9)), library: "L", paper: "P", takes: takes))
        quoting.remove(quoting.chips(library: "L", paper: "P")[0].id, library: "L", paper: "P")
        XCTAssertEqual(quoting.chips(library: "L", paper: "P").passages.map(\.text), ["last"])
    }

    func testATranslationIsReadParagraphByParagraphInPlaceAndNoneIsNone() {
        let answer: JSON = ["paperId": "P-1", "fileId": "F-1", "paragraphs": 3, "translated": 2, "passages": [
            ["page": 1, "rect": [72, 90, 540, 130], "size": .number(9.5), "heading": false, "text": "静止中心很少分裂。"],
            ["page": 2, "rect": [72, 60, 300, 80], "size": 14, "heading": true, "text": "结果"],
            ["page": 2, "rect": [300, 60, 72, 80], "text": "a box turned inside out is passed over"],
            ["page": 0, "rect": [1, 1, 2, 2], "text": "no page"],
        ]]
        let found = PDFTranslation(answer)
        XCTAssertEqual(found.paragraphs, 3)
        XCTAssertEqual(found.translated, 2)
        XCTAssertEqual(found.passages.count, 2)
        XCTAssertEqual(found.on(page: 1).first?.rect, CGRect(x: 72, y: 90, width: 468, height: 40))
        XCTAssertEqual(found.on(page: 1).first?.size, 9.5)
        XCTAssertEqual(found.on(page: 2).map(\.heading), [true])
        XCTAssertTrue(found.on(page: 3).isEmpty)

        let none = PDFTranslation(["paperId": "P-1", "fileId": "F-1", "paragraphs": 12, "translated": 0, "passages": []])
        XCTAssertEqual(none.translated, 0, "nothing translated on the computer: the reader says so and offers nothing")
        XCTAssertTrue(none.passages.isEmpty)
    }

    /// A question that quoted the PDF, read back from 历史: its passages apart from its words, as when it was asked; from
    /// a computer of an earlier build, which sends neither, the text as it was kept.
    func testAQuestionReadBackFromHistoryHasItsPassagesApart() {
        let quoted: JSON = ["messages": [
            ["role": "user", "text": "[P7 p.2–3 \"paired application\"]\n这里说的配对是什么意思？", "quotes": [["text": "paired application", "page": 2, "last": 3]], "words": "这里说的配对是什么意思？"],
            ["role": "assistant", "text": "答", "shown": "答"],
        ]]
        let turns = ConversationView.turns(of: quoted)
        XCTAssertEqual(turns.map(\.question), ["这里说的配对是什么意思？"])
        XCTAssertEqual(turns[0].passages, [Passage(text: "paired application", page: 2, last: 3)])
        XCTAssertEqual(turns[0].answer, "答")
        let older: JSON = ["messages": [["role": "user", "text": "[P7 p.2 \"x\"]\n问"]]]
        XCTAssertEqual(ConversationView.turns(of: older).map(\.question), ["[P7 p.2 \"x\"]\n问"])
        XCTAssertTrue(ConversationView.turns(of: older)[0].passages.isEmpty)
    }
}
