import CryptoKit
import XCTest
@testable import WispStudy

/// The protocol's test vectors, read where they are in the repository (crates/core/data/remote_vectors.json,
/// a resource of this target in project.yml): the Rust side tests against the same file.
final class VectorTests: XCTestCase {
    private func vectors() throws -> JSON {
        let url = try XCTUnwrap(Bundle(for: Self.self).url(forResource: "remote_vectors", withExtension: "json"), "remote_vectors.json is not in the test bundle")
        return try JSON(data: Data(contentsOf: url))
    }

    func testSaltIsThePages() throws {
        XCTAssertEqual(try vectors()["salt"].text, "wisp-study-remote-v1")
        XCTAssertEqual(RemoteKeys.salt, Data("wisp-study-remote-v1".utf8))
    }

    func testEveryCaseDerivesTheSameRoomTokenAndKeys() throws {
        let cases = try vectors()["cases"].array
        XCTAssertEqual(cases.count, 2)
        for item in cases {
            let secret = try XCTUnwrap(Base64URL.decode(item["secret"].text))
            XCTAssertEqual(hex(secret), item["secretHex"].text)
            let keys = RemoteKeys(secret: secret)
            XCTAssertEqual(keys.room, item["room"].text)
            XCTAssertEqual(keys.relayToken, item["relayToken"].text)
            XCTAssertEqual(hex(keys.toDesk), item["keyToDesk"].text)
            XCTAssertEqual(hex(keys.toPhone), item["keyToPhone"].text)
        }
    }

    func testBothSealedFramesOpenAndParse() throws {
        for item in try vectors()["cases"].array {
            let keys = RemoteKeys(secret: try XCTUnwrap(Base64URL.decode(item["secret"].text)))
            for frame in item["frames"].array {
                let side = try XCTUnwrap(Side(rawValue: frame["to"].text))
                let key = side == .desk ? keys.toDesk : keys.toPhone
                let plain = try Seal.open(unhex(frame["sealed"].text), key: key, room: keys.room, to: side)
                XCTAssertEqual(hex(plain), frame["plain"].text)
                let parsed = try XCTUnwrap(Frame(bytes: plain))
                XCTAssertEqual(parsed.head, try JSON(data: Data(frame["head"].text.utf8)))
                XCTAssertEqual(hex(parsed.body), frame["body"].text)
                XCTAssertEqual(parsed.head["v"].int, 1)
                // The other side's key, or the other side's associated data, does not open it.
                XCTAssertThrowsError(try Seal.open(unhex(frame["sealed"].text), key: side == .desk ? keys.toPhone : keys.toDesk, room: keys.room, to: side))
                XCTAssertThrowsError(try Seal.open(unhex(frame["sealed"].text), key: key, room: keys.room, to: side == .desk ? .phone : .desk))
            }
        }
    }

    func testSealingWithTheGivenNonceGivesTheSameBytes() throws {
        for item in try vectors()["cases"].array {
            let keys = RemoteKeys(secret: try XCTUnwrap(Base64URL.decode(item["secret"].text)))
            for frame in item["frames"].array {
                let side = try XCTUnwrap(Side(rawValue: frame["to"].text))
                let sealed = try Seal.seal(unhex(frame["plain"].text), key: side == .desk ? keys.toDesk : keys.toPhone, room: keys.room, to: side, nonce: unhex(frame["nonce"].text))
                XCTAssertEqual(hex(sealed), frame["sealed"].text)
            }
        }
    }

    func testAFrameIsItsHeadsLengthHeadAndBody() throws {
        let item = try vectors()["cases"][0]["frames"][1]
        let plain = try unhex(item["plain"].text)
        let frame = try XCTUnwrap(Frame(bytes: plain))
        XCTAssertEqual(Frame.bytes(head: Data(item["head"].text.utf8), body: frame.body), plain)
        XCTAssertNil(Frame(bytes: Data([0, 0, 1])))
        XCTAssertNil(Frame(bytes: Data([0, 0, 0, 9, 0x7b, 0x7d])), "a length past the end")
        XCTAssertNil(Frame(bytes: Data([0, 0, 0, 2]) + Data("[]".utf8)), "a head that is no object")
    }
}

func hex(_ data: Data) -> String { data.map { String(format: "%02x", $0) }.joined() }
func hex(_ key: SymmetricKey) -> String { key.withUnsafeBytes { hex(Data($0)) } }

struct BadHex: Error {}
func unhex(_ text: String) throws -> Data {
    var data = Data()
    var index = text.startIndex
    while index < text.endIndex {
        let next = text.index(index, offsetBy: 2)
        guard let byte = UInt8(text[index..<next], radix: 16) else { throw BadHex() }
        data.append(byte)
        index = next
    }
    return data
}
