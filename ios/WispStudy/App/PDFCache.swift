import Foundation

/// The PDFs the phone was shown, kept in Caches under a size cap: what it holds the system may take,
/// and the app fetches again. A file being fetched is kept as `<id>.part` and goes on from its size. Each file's name
/// begins with its computer's scope (`Peer.cacheScope`), so two paired computers keep theirs apart; the files kept for
/// reading offline (留着离线看) are pinned, and the cap takes none of them.
actor PDFCache {
    static let shared = PDFCache()

    /// The most the cache keeps; the files read longest ago go first.
    static let cap = 300 * 1024 * 1024

    let folder: URL

    init(folder: URL? = nil) {
        self.folder = folder ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("pdf", isDirectory: true)
        try? FileManager.default.createDirectory(at: self.folder, withIntermediateDirectories: true)
    }

    func name(_ file: String, scope: String) -> String {
        scope + file.filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
    }

    func cached(_ file: String, scope: String) -> URL? {
        let url = folder.appendingPathComponent(name(file, scope: scope) + ".pdf")
        guard FileManager.default.fileExists(atPath: url.path) else { return nil }
        // Touched, so that it is among the last to go.
        try? FileManager.default.setAttributes([.modificationDate: Date()], ofItemAtPath: url.path)
        return url
    }

    /// Fetches a file from the computer in parts, reporting the bytes held of the total, and checks the
    /// hash of the whole when the computer gave one. A break leaves the part file to go on from.
    func fetch(_ file: String, library: String, paper: String, peer: any Peer, progress: @Sendable @escaping (Int, Int) -> Void) async throws -> URL {
        if let url = cached(file, scope: peer.cacheScope) { return url }
        let base = name(file, scope: peer.cacheScope)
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

    /// Every file, or only those of one computer (`scope`), with their pins.
    func clear(scope: String? = nil) {
        for file in files() where scope.map({ file.url.lastPathComponent.hasPrefix($0) }) ?? true { try? FileManager.default.removeItem(at: file.url) }
        pinned = pinned.filter { name in scope.map { !name.hasPrefix($0) } ?? false }
    }

    /// Takes the files read longest ago until the cache is under its cap; the pinned ones count, and stay.
    func trim(cap: Int = PDFCache.cap) {
        let pins = pinned
        var total = files().reduce(0) { $0 + $1.size }
        var files = self.files().filter { !pins.contains($0.url.deletingPathExtension().lastPathComponent) }.sorted { $0.date > $1.date }
        while total > cap, let oldest = files.popLast() {
            try? FileManager.default.removeItem(at: oldest.url)
            total -= oldest.size
        }
    }

    // MARK: pinned

    /// The names (`name(_:scope:)`) of the files kept for reading offline, in `pinned.txt` beside them.
    var pinned: Set<String> {
        get {
            let text = (try? String(contentsOf: folder.appendingPathComponent("pinned.txt"), encoding: .utf8)) ?? ""
            return Set(text.split(separator: "\n").map(String.init))
        }
        set {
            let file = folder.appendingPathComponent("pinned.txt")
            if newValue.isEmpty { try? FileManager.default.removeItem(at: file); return }
            try? newValue.sorted().joined(separator: "\n").write(to: file, atomically: true, encoding: .utf8)
        }
    }

    func pin(_ file: String, scope: String) { pinned.insert(name(file, scope: scope)) }

    func unpin(_ file: String, scope: String) { pinned.remove(name(file, scope: scope)) }

    func isPinned(_ file: String, scope: String) -> Bool { pinned.contains(name(file, scope: scope)) }

    private func files() -> [(url: URL, size: Int, date: Date)] {
        let keys: [URLResourceKey] = [.fileSizeKey, .contentModificationDateKey]
        let urls = ((try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: keys)) ?? []).filter { $0.pathExtension != "txt" }
        return urls.map { url in
            let values = try? url.resourceValues(forKeys: Set(keys))
            return (url, values?.fileSize ?? 0, values?.contentModificationDate ?? .distantPast)
        }
    }
}
