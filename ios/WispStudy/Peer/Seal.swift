import CryptoKit
import Foundation

/// What a pairing's secret gives, by HKDF-SHA256 with the salt `wisp-study-remote-v1`
/// (docs/dev/mobile.md, "Pairing and keys").
struct RemoteKeys: Sendable {
    static let salt = Data("wisp-study-remote-v1".utf8)

    /// The room's id on the relay: 32 lowercase hex digits.
    let room: String
    /// The bearer token both sides show the relay: base64url without padding.
    let relayToken: String
    /// The key of frames the phone sends.
    let toDesk: SymmetricKey
    /// The key of frames the computer sends.
    let toPhone: SymmetricKey

    init(secret: Data) {
        let ikm = SymmetricKey(data: secret)
        func derive(_ info: String, _ count: Int) -> Data {
            HKDF<SHA256>.deriveKey(inputKeyMaterial: ikm, salt: Self.salt, info: Data(info.utf8), outputByteCount: count).withUnsafeBytes { Data($0) }
        }
        room = derive("room", 16).map { String(format: "%02x", $0) }.joined()
        relayToken = Base64URL.encode(derive("relay-token", 32))
        toDesk = SymmetricKey(data: derive("to-desk", 32))
        toPhone = SymmetricKey(data: derive("to-phone", 32))
    }
}

enum Side: String, Sendable {
    case desk, phone
}

/// ChaCha20-Poly1305 of a frame: 12 bytes of nonce, the ciphertext, 16 bytes of tag; the associated
/// data is `<room>:<to>` in ASCII.
enum Seal {
    static func seal(_ plain: Data, key: SymmetricKey, room: String, to side: Side, nonce: Data? = nil) throws -> Data {
        let nonce = try nonce.map { try ChaChaPoly.Nonce(data: $0) } ?? ChaChaPoly.Nonce()
        return try ChaChaPoly.seal(plain, using: key, nonce: nonce, authenticating: Data("\(room):\(side.rawValue)".utf8)).combined
    }

    static func open(_ sealed: Data, key: SymmetricKey, room: String, to side: Side) throws -> Data {
        try ChaChaPoly.open(ChaChaPoly.SealedBox(combined: sealed), using: key, authenticating: Data("\(room):\(side.rawValue)".utf8))
    }
}

/// An opened frame: a `u32` (big-endian) length of its head, the head (UTF-8 JSON), then a body of raw bytes.
struct Frame: Sendable {
    var head: JSON
    var body: Data = Data()

    /// The newest `v` this app reads.
    static let version = 1

    func bytes() -> Data { Self.bytes(head: head.data(), body: body) }

    static func bytes(head: Data, body: Data) -> Data {
        var out = Data(capacity: 4 + head.count + body.count)
        withUnsafeBytes(of: UInt32(head.count).bigEndian) { out.append(contentsOf: $0) }
        out.append(head)
        out.append(body)
        return out
    }

    /// Nil for bytes that are not a frame: too short, a length past the end, a head that is not a JSON object.
    init?(bytes: Data) {
        guard bytes.count >= 4 else { return nil }
        let start = bytes.startIndex
        let length = bytes[start..<start + 4].reduce(0) { $0 << 8 | Int($1) }
        guard length <= bytes.count - 4, let head = try? JSON(data: bytes[start + 4..<start + 4 + length]), case .object = head else { return nil }
        self.head = head
        self.body = Data(bytes[(start + 4 + length)...])
    }

    init(head: JSON, body: Data = Data()) {
        self.head = head
        self.body = body
    }
}

/// The frames of a relay's answer to a `GET`: for each, a `u64` seq and a `u32` length (both big-endian), then the bytes.
/// Nil when the bytes end inside a frame.
func relayFrames(_ data: Data) -> [(seq: UInt64, bytes: Data)]? {
    var out: [(UInt64, Data)] = []
    var at = data.startIndex
    while at < data.endIndex {
        guard data.endIndex - at >= 12 else { return nil }
        let seq = data[at..<at + 8].reduce(UInt64(0)) { $0 << 8 | UInt64($1) }
        let length = data[at + 8..<at + 12].reduce(0) { $0 << 8 | Int($1) }
        at += 12
        guard data.endIndex - at >= length else { return nil }
        out.append((seq, Data(data[at..<at + length])))
        at += length
    }
    return out
}

func sha256Hex(_ data: Data) -> String {
    SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
}
