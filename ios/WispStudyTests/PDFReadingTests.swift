import PDFKit
import XCTest
@testable import WispStudy

/// The reader's own parts: the page a PDF was left at, its outline, and a search through it.
final class PDFReadingTests: XCTestCase {
    private func defaults() throws -> UserDefaults {
        try XCTUnwrap(UserDefaults(suiteName: "pdf-places-tests-\(UUID().uuidString)"))
    }

    private func demoDocument() throws -> PDFDocument {
        let fixtures = DemoFixtures.bundled
        let paper = try XCTUnwrap(fixtures.demoPaper)
        return try XCTUnwrap(PDFDocument(data: XCTUnwrap(fixtures.file(paper.file))))
    }

    func testThePageIsKeptByLibraryPaperAndFile() throws {
        let places = PDFPlaces(defaults: try defaults())
        XCTAssertNil(places.page(library: "L", paper: "P", file: "F", demo: false))
        places.keep(7, library: "L", paper: "P", file: "F", demo: false)
        places.keep(3, library: "L", paper: "P", file: "G", demo: false)
        places.keep(2, library: "L", paper: "Q", file: "F", demo: false)
        places.keep(9, library: "M", paper: "P", file: "F", demo: false)
        XCTAssertEqual(places.page(library: "L", paper: "P", file: "F", demo: false), 7)
        XCTAssertEqual(places.page(library: "L", paper: "P", file: "G", demo: false), 3)
        XCTAssertEqual(places.page(library: "L", paper: "Q", file: "F", demo: false), 2)
        XCTAssertEqual(places.page(library: "M", paper: "P", file: "F", demo: false), 9)
        // The demo's are its own.
        XCTAssertNil(places.page(library: "L", paper: "P", file: "F", demo: true))
        // Left again further on.
        places.keep(12, library: "L", paper: "P", file: "F", demo: false)
        XCTAssertEqual(places.page(library: "L", paper: "P", file: "F", demo: false), 12)
        // No page, or no file: nothing kept.
        places.keep(0, library: "L", paper: "P", file: "F", demo: false)
        places.keep(4, library: "L", paper: "P", file: "", demo: false)
        XCTAssertEqual(places.page(library: "L", paper: "P", file: "F", demo: false), 12)
        XCTAssertNil(places.page(library: "L", paper: "P", file: "", demo: false))
        // Kept across launches: another reader of the same defaults.
        XCTAssertEqual(PDFPlaces(defaults: places.defaults).page(library: "M", paper: "P", file: "F", demo: false), 9)
    }

    func testThePDFsLeftLongestAgoGoFirst() throws {
        let places = PDFPlaces(defaults: try defaults())
        for i in 0..<PDFPlaces.cap { places.keep(1, library: "L", paper: "P\(i)", file: "F", demo: false) }
        // P0 read again: P1 is now the one left longest ago.
        places.keep(2, library: "L", paper: "P0", file: "F", demo: false)
        places.keep(5, library: "L", paper: "new", file: "F", demo: false)
        XCTAssertEqual(places.page(library: "L", paper: "P0", file: "F", demo: false), 2)
        XCTAssertNil(places.page(library: "L", paper: "P1", file: "F", demo: false))
        XCTAssertEqual(places.page(library: "L", paper: "P2", file: "F", demo: false), 1)
        XCTAssertEqual(places.page(library: "L", paper: "new", file: "F", demo: false), 5)
    }

    func testTheOutlineOfTheDemosPDF() throws {
        let outline = OutlineEntry.read(try demoDocument())
        XCTAssertEqual(outline.map(\.title), ["Abstract", "1 Introduction", "2 Methods", "2.1 Protoplasts and sequencing", "2.2 Normalisation and clustering", "3 Results", "3.1 Nine cell types", "3.2 The quiescent centre", "4 Discussion", "References"])
        XCTAssertEqual(outline.map(\.depth), [0, 0, 0, 1, 1, 0, 1, 1, 0, 0])
        XCTAssertEqual(outline.map(\.page), [0, 0, 1, 1, 1, 2, 2, 3, 3, 3])
        XCTAssertEqual(outline.map(\.id), Array(0..<10))
        XCTAssertEqual(OutlineEntry.current(outline, page: 0), 1)
        XCTAssertEqual(OutlineEntry.current(outline, page: 2), 6)
        XCTAssertEqual(OutlineEntry.current(outline, page: 3), 9)
    }

    func testAnEntryWithNoPageGoesWhereItsFirstChildGoes() throws {
        let document = try demoDocument()
        let root = PDFOutline()
        let part = PDFOutline()
        part.label = "Part  One"
        let chapter = PDFOutline()
        chapter.label = "Chapter"
        chapter.destination = PDFDestination(page: try XCTUnwrap(document.page(at: 2)), at: CGPoint(x: 0, y: 500))
        let nowhere = PDFOutline()
        nowhere.label = "Nowhere"
        part.insertChild(chapter, at: 0)
        root.insertChild(part, at: 0)
        root.insertChild(nowhere, at: 1)
        document.outlineRoot = root
        let outline = OutlineEntry.read(document)
        XCTAssertEqual(outline.map(\.title), ["Part One", "Chapter"])
        XCTAssertEqual(outline.map(\.page), [2, 2])
        XCTAssertEqual(outline.map(\.depth), [0, 1])
        XCTAssertNil(outline[0].destination)
    }

    func testAPDFWithoutAnOutlineHasNone() throws {
        let document = PDFDocument()
        document.insert(try XCTUnwrap(try demoDocument().page(at: 0)?.copy() as? PDFPage), at: 0)
        XCTAssertTrue(OutlineEntry.read(document).isEmpty)
    }

    func testFindsStartOnThePageBeingRead() {
        var finds = Finds(pages: [0, 0, 2, 3, 3], from: 2)
        XCTAssertEqual(finds.index, 2)
        finds.step(1); XCTAssertEqual(finds.index, 3)
        finds.step(1); finds.step(1); XCTAssertEqual(finds.index, 0, "round the end")
        finds.step(-1); XCTAssertEqual(finds.index, 4, "and back round the start")
        XCTAssertEqual(Finds(pages: [0, 1], from: 3).index, 0, "none after the page: the first")
        var none = Finds(pages: [], from: 1)
        XCTAssertNil(none.index)
        none.step(1)
        XCTAssertNil(none.index)
    }

    @MainActor
    func testASearchFindsEveryMatchOfTheDemosPDF() throws {
        let document = try demoDocument()
        let view = PDFView(frame: CGRect(x: 0, y: 0, width: 390, height: 700))
        view.document = document
        let reader = PDFReader()
        reader.attach(view)
        XCTAssertEqual(reader.outline.count, 10)
        // Counted by hand from the pages' text, case aside.
        let expected = (0..<document.pageCount).flatMap { i -> [Int] in
            let text = (document.page(at: i)?.string ?? "").lowercased()
            return Array(repeating: i, count: text.components(separatedBy: "quiescent").count - 1)
        }
        XCTAssertGreaterThan(expected.count, 1)
        reader.query = "Quiescent"
        reader.search()
        XCTAssertEqual(reader.finds.pages, expected)
        XCTAssertEqual(reader.finds.index, 0)
        XCTAssertEqual(view.highlightedSelections?.count, expected.count)
        // Where each is stays known once the view shows them.
        XCTAssertEqual(reader.spots.count, expected.count)
        for spot in reader.spots {
            XCTAssertTrue(spot.bounds.minY.isFinite && spot.bounds.width > 0, "\(spot.bounds)")
            XCTAssertTrue(document.page(at: document.index(for: spot.page))?.string?.lowercased().contains("quiescent") ?? false)
        }
        reader.step(1)
        XCTAssertEqual(reader.finds.index, 1)
        reader.query = "no such words here"
        reader.search()
        XCTAssertNil(reader.finds.index)
        XCTAssertNil(view.highlightedSelections)
        reader.end()
        XCTAssertFalse(reader.searching)
        XCTAssertEqual(view.highlightedSelections ?? [], [])
    }
}
