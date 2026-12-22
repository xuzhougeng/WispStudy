import Foundation

/// The pictures of an EPUB kept on the phone, read out of the file as the page asks for them. An EPUB is a zip; the
/// text comes from the computer (`read_book`), so this reads no more than a file by its name.
struct EPUBFile: Sendable {
    private struct Entry: Sendable {
        let method: Int
        let size: Int
        let at: Int
    }

    /// The most a picture may be once unpacked: a file that says more is not one to open on a phone.
    static let most = 64 << 20

    private let bytes: Data
    private let entries: [String: Entry]

    init?(url: URL) {
        guard let bytes = try? Data(contentsOf: url, options: .mappedIfSafe) else { return nil }
        self.init(bytes: bytes)
    }

    init?(bytes: Data) {
        // From 0, whatever slice it was given as.
        let bytes = bytes.startIndex == 0 ? bytes : Data(bytes)
        func number(_ at: Int, _ count: Int) -> Int? {
            guard at >= 0, at + count <= bytes.count else { return nil }
            return (0..<count).reduce(0) { $0 | Int(bytes[at + $1]) << (8 * $1) }
        }
        // The end record: the last 22 bytes, or before a comment of up to 64 KB.
        let from = max(bytes.count - 22 - 0xFFFF, 0)
        guard bytes.count >= 22, let end = stride(from: bytes.count - 22, through: from, by: -1).first(where: { number($0, 4) == 0x0605_4B50 }),
              let count = number(end + 10, 2), var at = number(end + 16, 4) else { return nil }
        var entries: [String: Entry] = [:]
        for _ in 0..<count {
            guard number(at, 4) == 0x0201_4B50, let method = number(at + 10, 2), let size = number(at + 20, 4), let whole = number(at + 24, 4),
                  let name = number(at + 28, 2), let extra = number(at + 30, 2), let comment = number(at + 32, 2), let local = number(at + 42, 4),
                  at + 46 + name <= bytes.count else { break }
            if whole <= Self.most { entries[String(decoding: bytes[(at + 46)..<(at + 46 + name)], as: UTF8.self)] = Entry(method: method, size: size, at: local) }
            at += 46 + name + extra + comment
        }
        guard !entries.isEmpty else { return nil }
        self.bytes = bytes
        self.entries = entries
    }

    /// The bytes of the file named `name` in the book; nil when it is not there or cannot be read.
    func file(_ name: String) -> Data? {
        guard let entry = entries[name], entry.at + 30 <= bytes.count, bytes[entry.at] == 0x50, bytes[entry.at + 1] == 0x4B else { return nil }
        // The local header's own lengths: its extra field may differ from the directory's.
        let start = entry.at + 30 + Int(bytes[entry.at + 26]) + Int(bytes[entry.at + 27]) << 8 + Int(bytes[entry.at + 28]) + Int(bytes[entry.at + 29]) << 8
        guard start + entry.size <= bytes.count else { return nil }
        let packed = bytes.subdata(in: start..<(start + entry.size))
        switch entry.method {
        case 0: return packed
        // Foundation's zlib is the bare deflate a zip holds.
        case 8: return try? (packed as NSData).decompressed(using: .zlib) as Data
        default: return nil
        }
    }

    /// What a picture is served as, by its name.
    static func type(_ name: String) -> String {
        switch (name as NSString).pathExtension.lowercased() {
        case "jpg", "jpeg": "image/jpeg"
        case "png": "image/png"
        case "gif": "image/gif"
        case "webp": "image/webp"
        case "svg": "image/svg+xml"
        case "bmp": "image/bmp"
        case "tif", "tiff": "image/tiff"
        default: "application/octet-stream"
        }
    }
}
