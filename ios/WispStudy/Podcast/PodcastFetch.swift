import Foundation

/// A file written from its start while it is read: the sound of a podcast as its parts arrive, in order. What is
/// held is a beginning of the file (`held` bytes) and, fetched apart and kept in memory, its last bytes (`tail`):
/// AVFoundation reads a WAV's end before it plays it. A read where neither is gives nothing, one that runs past
/// either gives what there is and no more.
final class GrowingFile: @unchecked Sendable {
    let url: URL
    private let lock = NSLock()
    private var writer: FileHandle?
    private var reader: FileHandle?
    private var _held = 0
    private var _total: Int?
    private var _tail: (from: Int, bytes: Data)?

    /// The file at `url`, made when it is not there; what it holds already is kept (a fetch broken off goes on).
    init(url: URL) throws {
        self.url = url
        if !FileManager.default.fileExists(atPath: url.path) { FileManager.default.createFile(atPath: url.path, contents: nil) }
        let writer = try FileHandle(forUpdating: url)
        _held = Int(try writer.seekToEnd())
        self.writer = writer
        reader = try FileHandle(forReadingFrom: url)
    }

    deinit {
        try? writer?.close()
        try? reader?.close()
    }

    var held: Int { lock.withLock { _held } }

    /// The whole file's size, once the first part said it.
    var total: Int? {
        get { lock.withLock { _total } }
        set { lock.withLock { _total = newValue } }
    }

    var whole: Bool { lock.withLock { _total.map { _held >= $0 } ?? false } }

    /// `data` written at `at`, which is where the file ends; at 0 the file is begun again (the computer's file changed).
    func append(_ data: Data, at: Int) throws {
        try lock.withLock {
            guard let writer else { throw PeerError.broken() }
            if at != _held {
                guard at == 0 else { throw PeerError.broken() }
                try writer.truncate(atOffset: 0)
                _held = 0
                _tail = nil
            }
            try writer.write(contentsOf: data)
            _held += data.count
        }
    }

    /// Emptied, to be fetched again from its start.
    func reset() throws {
        try lock.withLock {
            try writer?.truncate(atOffset: 0)
            _held = 0
            _tail = nil
        }
    }

    /// The file's last bytes from `from`, fetched before the beginning reaches them.
    func setTail(_ bytes: Data, from: Int) {
        lock.withLock { _tail = (from, bytes) }
    }

    var hasTail: Bool { lock.withLock { _tail != nil } }

    /// Where the bytes there from `offset` on end: at the beginning's end, or the tail's; nil when none are there.
    func end(from offset: Int) -> Int? {
        lock.withLock {
            if offset < _held { return _held }
            if let tail = _tail, offset >= tail.from, offset < tail.from + tail.bytes.count { return tail.from + tail.bytes.count }
            return nil
        }
    }

    /// The bytes of `range` that are held: fewer when the range runs past them, nil when none of it is there.
    func read(_ range: Range<Int>) -> Data? {
        lock.withLock {
            if range.lowerBound >= _held, let tail = _tail, range.lowerBound >= tail.from, range.lowerBound < tail.from + tail.bytes.count {
                let upper = min(range.upperBound, tail.from + tail.bytes.count)
                let start = tail.bytes.startIndex + range.lowerBound - tail.from
                return tail.bytes.subdata(in: start..<start + upper - range.lowerBound)
            }
            let upper = min(range.upperBound, _held)
            guard range.lowerBound < upper, let reader else { return nil }
            do {
                try reader.seek(toOffset: UInt64(range.lowerBound))
                return try reader.read(upToCount: upper - range.lowerBound)
            } catch {
                return nil
            }
        }
    }

    /// Written through to the disk, the writing handle let go of.
    func close() throws {
        try lock.withLock {
            try writer?.synchronize()
            try writer?.close()
            writer = nil
        }
    }
}

/// The podcasts the phone heard whole, kept in Caches under a size cap, the ones played longest ago going first; a
/// sound being fetched is `<id>.part` beside them and goes on from its size. 设置's cache line counts and clears it with
/// the PDFs. Names begin with the computer's scope (`Peer.cacheScope`), and the sounds kept for listening offline
/// (留着离线看) are pinned, as the PDFs are.
actor PodcastCache {
    static let shared = PodcastCache()

    static let cap = 500 * 1024 * 1024

    nonisolated let folder: URL

    init(folder: URL? = nil) {
        self.folder = folder ?? FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("podcast", isDirectory: true)
        try? FileManager.default.createDirectory(at: self.folder, withIntermediateDirectories: true)
    }

    nonisolated func name(_ file: String, scope: String) -> String {
        scope + file.filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
    }

    nonisolated func whole(_ file: String, scope: String) -> URL { folder.appendingPathComponent(name(file, scope: scope) + ".wav") }
    nonisolated func part(_ file: String, scope: String) -> URL { folder.appendingPathComponent(name(file, scope: scope) + ".part") }

    /// The sound kept whole, touched so that it is among the last to go; nil when it is not kept.
    nonisolated func cached(_ file: String, scope: String) -> URL? {
        let url = whole(file, scope: scope)
        guard FileManager.default.fileExists(atPath: url.path) else { return nil }
        try? FileManager.default.setAttributes([.modificationDate: Date()], ofItemAtPath: url.path)
        return url
    }

    func size() -> Int {
        files().reduce(0) { $0 + $1.size }
    }

    /// Everything but the files of `keep` (the sound playing, which is still read), or only those of one computer
    /// (`scope`), with their pins.
    func clear(keeping keep: Set<URL> = [], scope: String? = nil) {
        for file in files() where !keep.contains(file.url.standardizedFileURL) && (scope.map { file.url.lastPathComponent.hasPrefix($0) } ?? true) { try? FileManager.default.removeItem(at: file.url) }
        pinned = pinned.filter { name in scope.map { !name.hasPrefix($0) } ?? false }
    }

    /// Takes the sounds played longest ago until the cache is under its cap; `keep` and the pinned stay whatever they hold.
    func trim(cap: Int = PodcastCache.cap, keeping keep: Set<URL> = []) {
        let pins = pinned
        var files = self.files().filter { !keep.contains($0.url.standardizedFileURL) && !pins.contains($0.url.deletingPathExtension().lastPathComponent) }.sorted { $0.date > $1.date }
        var total = self.files().reduce(0) { $0 + $1.size }
        while total > cap, let oldest = files.popLast() {
            try? FileManager.default.removeItem(at: oldest.url)
            total -= oldest.size
        }
    }

    /// The names (`name(_:scope:)`) of the sounds kept for listening offline, in `pinned.txt` beside them.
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

    private func files() -> [(url: URL, size: Int, date: Date)] {
        let keys: [URLResourceKey] = [.fileSizeKey, .contentModificationDateKey]
        let urls = ((try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: keys)) ?? []).filter { $0.pathExtension != "txt" }
        return urls.map { url in
            let values = try? url.resourceValues(forKeys: Set(keys))
            return (url.standardizedFileURL, values?.fileSize ?? 0, values?.contentModificationDate ?? .distantPast)
        }
    }
}

/// A podcast's sound fetched into the cache while it is played: parts in order into a `GrowingFile`, a break gone on
/// from the bytes kept (as a PDF's), the whole checked against the hash the parts carry (on a mismatch fetched once
/// more from the start), then kept whole. Beside it, a second `file` from near the end fetches the last part (`tail`),
/// which AVFoundation reads before it plays a WAV. Every arrival is told to the observers.
final class PodcastFetch: @unchecked Sendable {
    enum State: Equatable, Sendable {
        case going
        /// The computer or the relay is away: tried again by itself.
        case waiting(PeerError)
        case whole
        case failed(PeerError)
    }

    let file: GrowingFile
    private let podcast: Podcast
    private let peer: any Peer
    private let cache: PodcastCache
    private let lock = NSLock()
    private var _state = State.going
    private var task: Task<Void, Never>?
    private var observers: [Int: @Sendable (PodcastFetch) -> Void] = [:]
    private var next = 0

    init(podcast: Podcast, peer: any Peer, cache: PodcastCache = .shared) throws {
        self.podcast = podcast
        self.peer = peer
        self.cache = cache
        file = try GrowingFile(url: cache.part(podcast.sound, scope: peer.cacheScope))
        // Before the first part says it: the size the list gave.
        if podcast.bytes > 0 { file.total = podcast.bytes }
    }

    var state: State { lock.withLock { _state } }

    /// Told on every part, and when the state changes; on the fetch's own task.
    @discardableResult
    func observe(_ heard: @escaping @Sendable (PodcastFetch) -> Void) -> Int {
        lock.withLock {
            next += 1
            observers[next] = heard
            return next
        }
    }

    func forget(_ token: Int) {
        lock.withLock { observers[token] = nil }
    }

    func start() {
        lock.withLock {
            guard task == nil else { return }
            task = Task.detached { [weak self] in await self?.run() }
        }
    }

    func cancel() {
        lock.withLock {
            task?.cancel()
            task = nil
        }
    }

    private func tell(_ state: State? = nil) {
        let heard: [@Sendable (PodcastFetch) -> Void] = lock.withLock {
            if let state { _state = state }
            return Array(observers.values)
        }
        for one in heard { one(self) }
    }

    /// How much of the end is fetched apart. AVFoundation reads the last 4 KB pages of a WAV before it plays it
    /// (12 KB of a minute's sound, 22 KB of twelve minutes', measured): 64 KB holds them, and comes in one part.
    static let tail = 64 * 1024

    /// The last bytes, fetched apart; nothing kept when it fails (the beginning's fetch says why, and tries again).
    private func fetchTail(total: Int) async {
        let from = max(total - Self.tail, 0)
        guard file.held < from else { return }
        var bytes = Data()
        do {
            for try await piece in peer.file(library: podcast.library, paper: podcast.paper, file: podcast.sound, from: from) {
                guard piece.from == from + bytes.count, piece.total == total else { return }
                bytes.append(piece.bytes)
                if piece.last { break }
            }
        } catch {
            return
        }
        guard from + bytes.count == total, !Task.isCancelled else { return }
        file.setTail(bytes, from: from)
        tell()
    }

    private func run() async {
        var waits = 0
        var garbled = 0
        var checked = false
        var tailing: Task<Void, Never>?
        defer { tailing?.cancel() }
        // The tail asked for beside the beginning, once its size is known, and again with each try until it came.
        func tail(again: Bool) {
            guard !file.hasTail, let total = file.total, again || tailing == nil else { return }
            tailing?.cancel()
            tailing = Task { [weak self] in await self?.fetchTail(total: total) }
        }
        while !Task.isCancelled {
            do {
                var hash: String?
                tail(again: true)
                for try await piece in peer.file(library: podcast.library, paper: podcast.paper, file: podcast.sound, from: file.held) {
                    try file.append(piece.bytes, at: piece.from)
                    file.total = piece.total
                    if let sha = piece.sha256 { hash = sha }
                    waits = 0
                    tell(.going)
                    tail(again: false)
                    if piece.last { break }
                    #if DEBUG
                    // A slow way to the computer, for trying the waiting by hand: `-podcastPartPause <ms>` at launch.
                    let pause = UserDefaults.standard.integer(forKey: "podcastPartPause")
                    if pause > 0 { try await Task.sleep(for: .milliseconds(pause)) }
                    #endif
                }
                guard let total = file.total, file.held >= total else { throw PeerError.away() }
                if let hash, sha256Hex(try Data(contentsOf: file.url, options: .mappedIfSafe)) != hash.lowercased() {
                    // Fetched wrong: once more from the start; twice is the file, not the way.
                    guard !checked else { throw PeerError.broken() }
                    checked = true
                    try file.reset()
                    tell(.going)
                    continue
                }
                try file.close()
                let whole = cache.whole(podcast.sound, scope: peer.cacheScope)
                try? FileManager.default.removeItem(at: whole)
                try FileManager.default.moveItem(at: file.url, to: whole)
                await cache.trim(keeping: [whole.standardizedFileURL])
                tell(.whole)
                return
            } catch is CancellationError {
                return
            } catch let error as PeerError where error.mayPass && (error.code != .broken || garbled < 2) {
                // Away or offline: tried again, 1, 2, 4, 8 and then every 15 seconds, for as long as it is wanted; a
                // part that could not be read, twice more.
                if error.code == .broken { garbled += 1 }
                tell(.waiting(error))
                let seconds = min(15, 1 << min(waits, 4))
                waits += 1
                try? await Task.sleep(for: .seconds(seconds))
            } catch let error as PeerError {
                tell(.failed(error))
                return
            } catch {
                if Task.isCancelled { return }
                tell(.failed(PeerError(code: .failed, message: error.localizedDescription)))
                return
            }
        }
    }
}
