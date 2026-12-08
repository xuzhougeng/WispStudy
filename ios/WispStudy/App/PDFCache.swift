import Foundation

/// The PDFs the phone was shown, kept in Caches under a size cap: what it holds the system may take,
/// and the app fetches again. A file being fetched is kept as `<id>.part` and goes on from its size.
actor PDFCache {
    static let shared = PDFCache()

    /// The most the cache keeps; the files read longest ago go first.
    static let cap = 300 * 1024 * 1024

    let folder: URL

    init(folder: URL? = nil) {
        self.folder = folder ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("pdf", isDirectory: true)
        try? FileManager.default.createDirectory(at: self.folder, withIntermediateDirectories: true)
    }

    private func name(_ file: String, demo: Bool) -> String {
        (demo ? "demo-" : "") + file.filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
    }

    func cached(_ file: String, demo: Bool) -> URL? {
        let url = folder.appendingPathComponent(name(file, demo: demo) + ".pdf")
        guard FileManager.default.fileExists(atPath: url.path) else { return nil }
        // Touched, so that it is among the last to go.
        try? FileManager.default.setAttributes([.modificationDate: Date()], ofItemAtPath: url.path)
        return url
    }

    /// Fetches a file from the computer in parts, reporting the bytes held of the total, and checks the
    /// hash of the whole when the computer gave one. A break leaves the part file to go on from.
    func fetch(_ file: String, library: String, paper: String, peer: any Peer, progress: @Sendable @escaping (Int, Int) -> Void) async throws -> URL {
        if let url = cached(file, demo: peer.isDemo) { return url }
        let base = name(file, demo: peer.isDemo)
        let part = folder.appendingPathComponent(base + ".part")
        let done = folder.appendingPathComponent(base + ".pdf")
        if !FileManager.default.fileExists(atPath: part.path) { FileManager.default.createFile(atPath: part.path, contents: nil) }
        let handle = try FileHandle(forUpdating: part)
        defer { try? handle.close() }
        var held = Int(try handle.seekToEnd())
        var hash: String?
        for try await piece in peer.file(library: library, paper: paper, file: file, from: held) {
            if piece.from != held {
                // The computer started elsewhere (the file changed there): the part is begun again.
                guard piece.from == 0 else { throw PeerError.broken() }
                try handle.truncate(atOffset: 0)
                held = 0
            }
            try handle.write(contentsOf: piece.bytes)
            held += piece.bytes.count
            if let sha = piece.sha256 { hash = sha }
            progress(held, piece.total)
            if piece.last { break }
        }
        try handle.synchronize()
        try handle.close()
        if let hash {
            let data = try Data(contentsOf: part, options: .mappedIfSafe)
            guard sha256Hex(data) == hash.lowercased() else {
                try? FileManager.default.removeItem(at: part)
                throw PeerError.broken()
            }
        }
        try? FileManager.default.removeItem(at: done)
        try FileManager.default.moveItem(at: part, to: done)
        trim()
        return done
    }

    /// The bytes the cache holds.
    func size() -> Int {
        files().reduce(0) { $0 + $1.size }
    }

    func clear() {
        for file in files() { try? FileManager.default.removeItem(at: file.url) }
    }

    /// Takes the files read longest ago until the cache is under its cap.
    func trim(cap: Int = PDFCache.cap) {
        var files = self.files().sorted { $0.date > $1.date }
        var total = files.reduce(0) { $0 + $1.size }
        while total > cap, let oldest = files.popLast() {
            try? FileManager.default.removeItem(at: oldest.url)
            total -= oldest.size
        }
    }

    private func files() -> [(url: URL, size: Int, date: Date)] {
        let keys: [URLResourceKey] = [.fileSizeKey, .contentModificationDateKey]
        let urls = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: keys)) ?? []
        return urls.map { url in
            let values = try? url.resourceValues(forKeys: Set(keys))
            return (url, values?.fileSize ?? 0, values?.contentModificationDate ?? .distantPast)
        }
    }
}
