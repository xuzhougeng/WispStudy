import PDFKit
import XCTest
@testable import WispStudy

/// The reader's layout against `crates/core/data/layout_sample.json`: what the computer answers `read_layout` for a
/// paper of two columns under a title, a figure across both on its second page, and a list of six references.
final class PDFLayoutTests: XCTestCase {
    private func sample() throws -> (JSON, PDFLayout) {
        let url = try XCTUnwrap(Bundle(for: Self.self).url(forResource: "layout_sample", withExtension: "json"), "layout_sample.json is not in the test bundle")
        let json = try JSON(data: Data(contentsOf: url))
        return (json, try XCTUnwrap(PDFLayout(json)))
    }

    private func box(_ json: JSON) throws -> CGRect {
        let v = json.array.compactMap(\.double)
        XCTAssertEqual(v.count, 4)
        return CGRect(x: v[0], y: v[1], width: v[2] - v[0], height: v[3] - v[1])
    }

    func testTheColumnsAreReadInOrderThroughAPage() throws {
        let (_, layout) = try sample()
        XCTAssertTrue(layout.follows)
        XCTAssertEqual(layout.columns, 2)
        let first = layout.reading.filter { $0.page == 0 }
        XCTAssertEqual(first.map(\.kind), [.across, .column, .column])
        // The left column, then the right: side by side, from the same height.
        XCTAssertLessThanOrEqual(first[1].box.maxX, first[2].box.minX + 10)
        XCTAssertEqual(first[1].box.minY, first[2].box.minY, accuracy: 1)
        let second = layout.reading.filter { $0.page == 1 }
        XCTAssertEqual(second.map(\.kind), [.column, .column, .figure, .column, .column])
        // Above the figure, the figure whole, under it.
        XCTAssertLessThanOrEqual(second[1].box.maxY, second[2].box.minY + 10)
        XCTAssertLessThanOrEqual(second[2].box.maxY, second[3].box.minY + 10)
        XCTAssertGreaterThan(second[2].box.width, second[0].box.width * 1.8)
        // Page after page.
        XCTAssertEqual(layout.reading.map(\.page), layout.reading.map(\.page).sorted())
    }

    func testADoubleTapIsOnThePieceItHits() throws {
        let (_, layout) = try sample()
        let left = layout.reading[1].box, right = layout.reading[2].box
        XCTAssertEqual(layout.piece(at: CGPoint(x: left.minX + 20, y: left.minY + 100), page: 0), 1)
        XCTAssertEqual(layout.piece(at: CGPoint(x: right.maxX - 20, y: right.maxY - 5), page: 0), 2)
        // In the margin: the nearest of the page.
        XCTAssertEqual(layout.piece(at: CGPoint(x: right.maxX + 30, y: right.minY + 50), page: 0), 2)
        XCTAssertNil(layout.piece(at: CGPoint(x: 10, y: 10), page: 9))
    }

    func testATapOnANumberIsItsReference() throws {
        let (json, layout) = try sample()
        let cite = try XCTUnwrap(json["cites"].array.first { $0["numbers"].array.compactMap(\.int) == [2, 3] })
        let page = try XCTUnwrap(cite["page"].int) - 1
        let three = try box(XCTUnwrap(cite["written"].array.first { $0["number"].int == 3 })["box"])
        let hit = layout.tap(at: CGPoint(x: three.midX, y: three.midY), page: page, slop: 6)
        XCTAssertEqual(hit, .cited(number: 3, reference: layout.reference(3)))
        XCTAssertEqual(layout.reference(3)?.text, "Named, A. B. Salt at the tip of the root. Plant J. 31, 10-23 (2011).")
        // A finger beside it reaches it; further off, nothing.
        XCTAssertNotNil(layout.tap(at: CGPoint(x: three.maxX + 4, y: three.minY), page: page, slop: 6))
        XCTAssertNil(layout.tap(at: CGPoint(x: three.maxX + 40, y: three.minY - 40), page: page, slop: 6))
        // The second entry is a paper of the library, the first is not.
        XCTAssertEqual(layout.reference(2)?.paperID, "p2")
        XCTAssertNil(layout.reference(1)?.paperID)
        XCTAssertNil(layout.reference(99))
    }

    func testATapOnAFiguresNameIsTheFigure() throws {
        let (json, layout) = try sample()
        let mention = json["mentions"][0]
        let rect = try box(mention["boxes"][0])
        let hit = layout.tap(at: CGPoint(x: rect.minX + 2, y: rect.midY), page: try XCTUnwrap(mention["page"].int) - 1, slop: 6)
        guard case .figure(let figure) = hit else { return XCTFail("\(String(describing: hit))") }
        XCTAssertEqual(figure.key, "figure 1")
        XCTAssertEqual(figure.label, "Fig. 1")
        XCTAssertEqual(figure.page, 1)
        // It is shown in the piece across the columns, and kept in its colours on a dark page.
        XCTAssertEqual(layout.piece(of: figure).map { layout.reading[$0].kind }, .figure)
        XCTAssertFalse(layout.naturals(page: 1).isEmpty)
        XCTAssertTrue(layout.naturals(page: 0).isEmpty)
        // The caption under the picture is text, dark like the rest.
        XCTAssertTrue(layout.naturals(page: 1).allSatisfy { $0.maxY <= 380 })
    }

    func testAnOlderComputersAnswerIsNoLayout() throws {
        XCTAssertNil(PDFLayout([:]))
        let bare = try XCTUnwrap(PDFLayout(["pages": [["size": [612, 792], "columns": 1, "pieces": [["kind": "column", "box": [50, 50, 550, 700]]]]]]))
        XCTAssertFalse(bare.follows)
        XCTAssertNil(bare.tap(at: CGPoint(x: 100, y: 100), page: 0, slop: 10))
    }

    /// A tinted page draws a dark ground where the page is white, and keeps a picture's white where the layout says one is.
    @MainActor
    func testADarkPageKeepsItsPictures() throws {
        let document = try XCTUnwrap(PDFDocument(data: XCTUnwrap(DemoFixtures.bundled.demoPaper.flatMap { DemoFixtures.bundled.file($0.file) })))
        let tinted = try XCTUnwrap(PDFDocument.tinted(data: XCTUnwrap(document.dataRepresentation())))
        let page = try XCTUnwrap(tinted.page(at: 0) as? TintedPage)
        page.tint = .dark
        page.naturals = [CGRect(x: 0, y: 0, width: 40, height: 40)]
        let image = PieceDrawing.image(of: page, box: CGRect(x: 0, y: 0, width: 100, height: 100), width: 100, scale: 1)
        let cg = try XCTUnwrap(image.cgImage)
        func grey(_ x: Int, _ y: Int) -> CGFloat {
            var pixel = [UInt8](repeating: 0, count: 4)
            let context = CGContext(data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            context.draw(cg, in: CGRect(x: -x, y: -(cg.height - 1 - y), width: cg.width, height: cg.height))
            return CGFloat(pixel[0]) / 255
        }
        // The page's top left corner is margin: white kept within the picture, dark outside it.
        XCTAssertGreaterThan(grey(5, 5), 0.9)
        XCTAssertLessThan(grey(80, 80), 0.25)
        page.tint = .sepia
        let sepia = try XCTUnwrap(PieceDrawing.image(of: page, box: CGRect(x: 0, y: 0, width: 100, height: 100), width: 100, scale: 1).cgImage)
        XCTAssertEqual(sepia.width, 100)
    }
}
