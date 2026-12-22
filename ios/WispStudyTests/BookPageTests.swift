import WebKit
import XCTest
@testable import WispStudy

/// The page a book is drawn in (`Web/book.html`), in a real web view: served under the app's own scheme, opened where
/// it was left or at a sentence cited, its pictures read out of the file once it is there.
@MainActor
final class BookPageTests: XCTestCase {
    private var window: UIWindow?

    private func book() -> JSON {
        var pieces: [JSON] = [["kind": "heading", "level": 1, "text": [["One"]]], ["kind": "picture", "file": "img/图 1.svg", "alt": "A drawing", "width": 30, "height": 20]]
        for n in 0..<60 { pieces.append(["kind": "text", "text": [[.string("Paragraph \(n) says that ")], ["roots", "b"], [.string(" sense gravity in the columella number \(n) within minutes, and so on for a line or two more.")]]]) }
        pieces.append(["kind": "math", "tex": "\\frac{a}{b}", "said": "a/b"])
        return ["title": "Book", "pages": [0, 20, 40], "contents": [], "pieces": .array(pieces)]
    }

    /// The page in a window, and what it says until it says `kind`.
    private func open(_ page: BookPage, at place: BookPlace? = nil, page number: Int = 0, quote: String = "") async -> [JSON] {
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 700))
        let controller = UIViewController()
        window.rootViewController = controller
        window.isHidden = false
        self.window = window
        page.view.frame = controller.view.bounds
        controller.view.addSubview(page.view)
        var said: [JSON] = []
        let opened = expectation(description: "open")
        page.heard = { message in
            said.append(message)
            if message["kind"].text == "open" || message["kind"].text == "failed" { opened.fulfill() }
        }
        page.open(book().data(), at: place, page: number, quote: quote)
        await fulfillment(of: [opened], timeout: 20)
        return said
    }

    private func run(_ page: BookPage, _ script: String) async throws -> String {
        try await page.view.evaluateJavaScript("String(\(script))") as? String ?? ""
    }

    func testABookOpensWhereItWasLeftAndDrawsItsPicture() async throws {
        let page = BookPage()
        let said = await open(page, at: BookPlace(piece: 30, through: 0.5))
        let place = try XCTUnwrap(said.last { $0["kind"].text == "place" })
        XCTAssertEqual([place["piece"].int, place["page"].int, place["pages"].int], [30, 2, 3])
        let formulas = try await run(page, "document.querySelectorAll('.katex').length")
        XCTAssertEqual(formulas, "1")
        // Asked for before the file is there, the picture waits for it.
        page.go(0)
        try await Task.sleep(for: .milliseconds(300))
        let unloaded = try await run(page, "document.querySelector('img').naturalWidth")
        XCTAssertEqual(unloaded, "0")
        page.pictures(EPUBFile(bytes: Self.zip("img/图 1.svg", Data("<svg xmlns='http://www.w3.org/2000/svg' width='30' height='20'><rect width='30' height='20'/></svg>".utf8))))
        var width = "0"
        for _ in 0..<40 where width == "0" {
            try await Task.sleep(for: .milliseconds(100))
            width = try await run(page, "document.querySelector('img').naturalWidth")
        }
        XCTAssertEqual(width, "30")
        page.close()
    }

    func testACitedSentenceIsFoundNearItsPageAndASelectionSaysItsPages() async throws {
        let page = BookPage()
        // Said to be on page 1, it is on page 3; the signs and spaces are not the book's.
        let said = await open(page, page: 1, quote: "paragraph 45 says that roots  sense gravity—in the columella")
        XCTAssertEqual(said.first { $0["kind"].text == "cited" }?["found"].bool, true)
        XCTAssertEqual(said.last { $0["kind"].text == "place" }?["page"].int, 3)
        let marked = try await run(page, "CSS.highlights ? [...CSS.highlights.get('cited')][0].toString() : document.querySelector('.cited').textContent")
        XCTAssertTrue(marked.hasPrefix("Paragraph 45 says that roots sense gravity in the columella"), marked)
        _ = try await run(page, "(() => { const s = document.querySelectorAll('section'), r = document.createRange(); r.setStartBefore(s[0].lastChild); r.setEndAfter(s[1].firstChild); getSelection().removeAllRanges(); getSelection().addRange(r); return 1 })()")
        let picked = await page.selected()
        XCTAssertEqual(picked?.page, 1)
        XCTAssertEqual(picked?.last, 2)
        XCTAssertEqual(picked?.text.hasPrefix("Paragraph 17 says"), true)
        // Quoted, it is selected no more.
        let again = await page.selected()
        XCTAssertNil(again)
        page.close()
    }

    func testTheLineReadStaysAtTheTopWhenTheWidthOrTheSizeChanges() async throws {
        let page = BookPage()
        _ = await open(page, at: BookPlace(piece: 25, through: 0))
        func top() async throws -> Int? {
            Int(try await run(page, "[...document.querySelectorAll('section > *')].findIndex(e => e.getBoundingClientRect().bottom > 14)"))
        }
        // For a frame the page's script still says 0 of a scroll the view has made; the page passes that by too.
        try await Task.sleep(for: .milliseconds(200))
        let begun = try await top()
        XCTAssertEqual(begun, 25)
        page.show(look: "sepia", size: 1.5)
        try await Task.sleep(for: .milliseconds(300))
        let larger = try await top()
        XCTAssertEqual(larger, 25)
        page.view.frame.size.width = 250
        try await Task.sleep(for: .milliseconds(700))
        let narrower = try await top()
        XCTAssertEqual(narrower, 25)
        page.close()
    }

    /// A zip of one file, stored.
    private static func zip(_ name: String, _ bytes: Data) -> Data {
        func le(_ n: Int, _ count: Int) -> Data { Data((0..<count).map { UInt8(n >> (8 * $0) & 0xFF) }) }
        let name = Data(name.utf8)
        let sizes = [le(bytes.count, 4), le(bytes.count, 4), le(name.count, 2)]
        var out = Data()
        for piece in [le(0x04034B50, 4), le(0, 14)] + sizes + [le(0, 2), name, bytes] { out.append(piece) }
        let start = out.count
        for piece in [le(0x02014B50, 4), le(0, 16)] + sizes + [le(0, 12), le(0, 4), name] { out.append(piece) }
        let size = out.count - start
        for piece in [le(0x06054B50, 4), le(0, 4), le(1, 2), le(1, 2), le(size, 4), le(start, 4), le(0, 2)] { out.append(piece) }
        return out
    }
}
