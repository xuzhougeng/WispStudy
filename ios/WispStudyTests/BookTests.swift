import XCTest
@testable import WispStudy

/// What the EPUB reader keeps outside its page: the pictures read out of the file, the contents, and which file of a
/// paper is read.
final class BookTests: XCTestCase {
    /// A zip made by hand: `a.txt` stored, `img/图.png` deflated, a comment at the end.
    private func zip() throws -> (Data, Data) {
        let picture = Data((0..<5000).map { UInt8($0 % 7) })
        let packed = try (picture as NSData).compressed(using: .zlib) as Data
        var out = Data(), directory = Data()
        func le(_ n: Int, _ count: Int) -> Data { Data((0..<count).map { UInt8(n >> (8 * $0) & 0xFF) }) }
        for (name, method, bytes, whole) in [("a.txt", 0, Data("hello".utf8), 5), ("img/图.png", 8, packed, picture.count)] {
            let name = Data(name.utf8), at = out.count
            // The local header has an extra field the directory does not.
            let sizes = [le(method, 2), le(0, 8), le(bytes.count, 4), le(whole, 4), le(name.count, 2)]
            for piece in [le(0x04034B50, 4), le(20, 2), le(0, 2)] + sizes + [le(3, 2), name, Data([1, 2, 3]), bytes] { out.append(piece) }
            for piece in [le(0x02014B50, 4), le(20, 4), le(0, 2)] + sizes + [le(0, 12), le(at, 4), name] { directory.append(piece) }
        }
        let start = out.count
        for piece in [directory, le(0x06054B50, 4), le(0, 4), le(2, 2), le(2, 2), le(directory.count, 4), le(start, 4), le(4, 2), Data("note".utf8)] { out.append(piece) }
        return (out, picture)
    }

    func testAFileIsReadOutOfTheBook() throws {
        let (bytes, picture) = try zip()
        let book = try XCTUnwrap(EPUBFile(bytes: bytes))
        XCTAssertEqual(book.file("a.txt"), Data("hello".utf8))
        XCTAssertEqual(book.file("img/图.png"), picture)
        XCTAssertNil(book.file("img/none.png"))
        // Given as a slice of something longer it is the same book.
        XCTAssertEqual(EPUBFile(bytes: (Data([9, 9]) + bytes).dropFirst(2))?.file("img/图.png"), picture)
    }

    func testWhatIsNoBookIsSaidToBeNone() throws {
        XCTAssertNil(EPUBFile(bytes: Data()))
        XCTAssertNil(EPUBFile(bytes: Data(repeating: 0x50, count: 400)))
        // Cut short anywhere, it never reads past its end.
        let (bytes, _) = try zip()
        for count in stride(from: 0, to: bytes.count, by: 3) { _ = EPUBFile(bytes: bytes.prefix(count))?.file("img/图.png") }
        // A directory that says more than the file holds.
        var broken = bytes
        broken[broken.count - 10] = 0xFF
        _ = EPUBFile(bytes: broken)?.file("a.txt")
    }

    func testTheContentsSayTheirPages() {
        let book: JSON = ["pages": [0, 5, 9], "contents": [["depth": 0, "title": "One", "piece": 0], ["depth": 1, "title": "1.1", "piece": 6], ["depth": 0, "title": "Two", "piece": 9]]]
        let headings = BookHeading.read(book)
        XCTAssertEqual(headings.map(\.page), [1, 2, 3])
        XCTAssertEqual(headings.map(\.depth), [0, 1, 0])
        XCTAssertEqual(BookHeading.current(headings, piece: 8), 1)
        XCTAssertEqual(BookHeading.current(headings, piece: 0), 0)
    }

    func testThePapersMainTextIsReadAsAtTheDesk() {
        func record(_ files: (String, String, String)...) -> JSON {
            ["files": .array(files.map { ["id": .string($0.0), "kind": .string($0.1), "format": .string($0.2)] })]
        }
        XCTAssertEqual(mainFile(record(("a", "supplement", "pdf"), ("b", "fulltext", "epub"), ("c", "fulltext", "pdf")))?["id"].text, "b")
        XCTAssertEqual(mainFile(record(("a", "other", "epub"), ("b", "supplement", "pdf")))?["id"].text, "b")
        XCTAssertEqual(mainFile(record(("a", "other", "docx"), ("b", "other", "epub")))?["id"].text, "b")
        XCTAssertNil(mainFile(record(("a", "fulltext", "txt"))))
    }
}
