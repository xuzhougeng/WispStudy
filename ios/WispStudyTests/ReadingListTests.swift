import XCTest
import PDFKit
@testable import WispStudy

@MainActor
final class ReadingListTests: XCTestCase {
    func testCropAndKeepOnlyInk() throws {
        let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: folder) }
        let page = UIGraphicsImageRenderer(size: CGSize(width: 320, height: 180))
        let blank = page.image { renderer in
            UIColor.white.setFill()
            renderer.fill(CGRect(x: 0, y: 0, width: 320, height: 180))
        }
        XCTAssertNil(Ink.extract(blank))
        let ink = try XCTUnwrap(Ink.extract(page.image { renderer in
            blank.draw(at: .zero)
            UIColor.black.setFill()
            renderer.fill(CGRect(x: 30, y: 60, width: 100, height: 4))
            renderer.fill(CGRect(x: 30, y: 60, width: 4, height: 30))
        }))
        XCTAssertEqual(ink.width, 200, accuracy: 3)
        XCTAssertEqual(ink.height, 60, accuracy: 3)
        XCTAssertGreaterThan(ink.mask[100 + ink.width * 4], 200)
        XCTAssertEqual(ink.mask[100 + ink.width * 40], 0)
        let list = ReadingList(folder: folder)
        try list.save(ink)
        XCTAssertEqual(ReadingList(folder: folder).ink, ink)
        try list.save(nil)
        XCTAssertNil(ReadingList(folder: folder).ink)
    }

    func testTheSharedPictureIsInkOnNothing() throws {
        let data = try XCTUnwrap(Ink(width: 2, height: 1, mask: Data([255, 0])).image.pngData())
        let picture = try XCTUnwrap(UIImage(data: data)?.cgImage)
        XCTAssertEqual([picture.width, picture.height], [2, 1])
        var rgba = [UInt8](repeating: 9, count: 8)
        let canvas = try XCTUnwrap(CGContext(data: &rgba, width: 2, height: 1, bitsPerComponent: 8, bytesPerRow: 8, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        canvas.clear(CGRect(x: 0, y: 0, width: 2, height: 1))
        canvas.draw(picture, in: CGRect(x: 0, y: 0, width: 2, height: 1))
        XCTAssertEqual(rgba, [0, 0, 0, 255, 0, 0, 0, 0])
    }

    func testAPDFSharedToTheAppIsTakenInOnceAndRemoved() throws {
        let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
        let list = ReadingList(folder: folder)
        defer { try? FileManager.default.removeItem(at: folder) }
        let source = folder.appending(path: "source")
        try UIGraphicsPDFRenderer(bounds: CGRect(x: 0, y: 0, width: 200, height: 300)).pdfData { $0.beginPage() }.write(to: source)
        let inbox = folder.appending(path: "shared")
        try OutboxStore.keepForReading(source, name: "Paper.pdf", folder: inbox)
        list.takeShared(from: inbox)
        list.takeShared(from: inbox)
        XCTAssertEqual(list.items.map(\.title), ["Paper.pdf"])
        XCTAssertEqual(ReadingList(folder: folder).items.count, 1)
        list.remove(try XCTUnwrap(list.items.first))
        XCTAssertTrue(list.items.isEmpty)
    }
}
