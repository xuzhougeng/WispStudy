import Foundation

/// What the phone last saw of one paired computer: the answers of `hello` and of the reading tools, kept in
/// Application Support under the pairing's room (`offline/<room>/`), one file an answer. When the computer cannot be
/// reached, a screen is given what was kept instead of an empty page; a fresh answer takes the kept one's place. It is
/// only a cache: nothing is written to the computer from it, and the computer stays what is true.
/// docs/dev/mobile.md, "The offline shelf".
final class OfflineShelf: @unchecked Sendable {
    /// Where every pairing's shelf is.
    static var root: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("offline", isDirectory: true)
    }

    /// The file beside the kept answers that says what 留着离线看 kept (`KeptList`); the cap never takes it.
    static let keptName = "kept.json"

    /// Posted on the main queue when a screen was given a kept answer, the object being the shelf.
    static let served = Notification.Name("WispStudy.OfflineShelf.served")

    /// The most the kept answers of all pairings take; the ones read longest ago go first.
    static let cap = 50 * 1024 * 1024

    /// The answers kept: everything a reading tool answers, but the pictures (`view_page`, `view_figure`), which are
    /// large and seen again only where they were.
    static func keeps(_ tool: String) -> Bool { tool != "view_page" && tool != "view_figure" }

    let room: String
    let folder: URL
    private let base: URL
    /// Writes go on it in order and off the caller's way; reads wait for the writes before them.
    private let queue = DispatchQueue(label: "com.wisp.study.offline", qos: .utility)
    private var writes = 0

    init(room: String, root: URL = OfflineShelf.root) {
        self.room = room
        self.base = root
        self.folder = root.appendingPathComponent(room, isDirectory: true)
    }

    /// What the PDF and podcast caches put before a file's name, so that two computers' files are kept apart.
    var scope: String { Self.scope(room: room) }

    static func scope(room: String) -> String { String(room.prefix(12)) + "-" }

    /// An answer kept, and when it was answered.
    struct Kept: Sendable {
        var json: JSON
        var at: Date
    }

    /// The file of an answer: the hash of the tool and its arguments as JSON with its keys sorted.
    private func file(_ tool: String, _ args: [String: JSON]) -> URL {
        let key: JSON = ["tool": .string(tool), "args": .object(args)]
        return folder.appendingPathComponent(sha256Hex(key.data()) + ".json")
    }

    /// Keeps a fresh answer, in the place of the one kept before.
    func keep(_ tool: String, _ args: [String: JSON], _ json: JSON) {
        guard Self.keeps(tool) else { return }
        let record: JSON = ["tool": .string(tool), "at": .number(Date().timeIntervalSince1970), "ok": json]
        let url = file(tool, args)
        queue.async { [self] in
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try? record.data().write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
            writes += 1
            if writes % 100 == 1 { Self.trim(root: base) }
        }
    }

    /// Waits for the writes asked for so far (the tests).
    func settle() { queue.sync {} }

    /// The answer kept for this tool and these arguments, touched so that it is among the last to go.
    func kept(_ tool: String, _ args: [String: JSON]) -> Kept? {
        queue.sync {
            let url = file(tool, args)
            guard let data = try? Data(contentsOf: url), let record = try? JSON(data: data), record["tool"].text == tool else { return nil }
            try? FileManager.default.setAttributes([.modificationDate: Date()], ofItemAtPath: url.path)
            return Kept(json: record["ok"], at: Date(timeIntervalSince1970: record["at"].double ?? 0))
        }
    }

    /// Forgets everything kept of this pairing (unpaired: the computer is gone for this phone).
    func forget() {
        queue.sync { _ = try? FileManager.default.removeItem(at: folder) }
    }

    /// The bytes every pairing's kept answers take.
    static func size(root: URL = OfflineShelf.root) -> Int {
        files(root: root).reduce(0) { $0 + $1.size }
    }

    /// Forgets every pairing's kept answers (设置 › 清除缓存).
    static func clear(root: URL = OfflineShelf.root) {
        try? FileManager.default.removeItem(at: root)
    }

    /// Takes the answers read longest ago until all of them are under `cap`.
    static func trim(root: URL = OfflineShelf.root, cap: Int = OfflineShelf.cap) {
        let all = self.files(root: root)
        var total = all.reduce(0) { $0 + $1.size }
        var files = all.filter { $0.url.lastPathComponent != keptName }.sorted { $0.date > $1.date }
        while total > cap, let oldest = files.popLast() {
            try? FileManager.default.removeItem(at: oldest.url)
            total -= oldest.size
        }
    }

    private static func files(root: URL) -> [(url: URL, size: Int, date: Date)] {
        let keys: [URLResourceKey] = [.fileSizeKey, .contentModificationDateKey, .isRegularFileKey]
        guard let walk = FileManager.default.enumerator(at: root, includingPropertiesForKeys: keys) else { return [] }
        var found: [(URL, Int, Date)] = []
        for case let url as URL in walk {
            guard let values = try? url.resourceValues(forKeys: Set(keys)), values.isRegularFile == true else { continue }
            found.append((url, values.fileSize ?? 0, values.contentModificationDate ?? .distantPast))
        }
        return found
    }

    // MARK: answering

    /// How long a request may still answer once the computer is known not to be there, before the kept answer is given.
    static let grace: Duration = .milliseconds(1500)

    /// An answer for a screen: the computer's when it comes, and kept; the kept one when there is one and the computer
    /// cannot answer: it is away or the relay out of reach (`presence`, as the link knows it now, settles that before
    /// the request's own wait runs out), or the request failed so. Any other failure is the screen's to show. Once the
    /// kept answer is given, the request is cancelled and not waited for: a request held where its cancelling does
    /// not reach (the link busy with something else) never keeps a screen from what the phone has.
    func answer(_ tool: String, _ args: [String: JSON], presence: @escaping @Sendable () async -> Presence, live: @escaping @Sendable () async throws -> CallAnswer) async throws -> CallAnswer {
        guard Self.keeps(tool), let kept = kept(tool, args) else {
            let fresh = try await live()
            if fresh.image == nil { keep(tool, args, fresh.json) }
            return fresh
        }
        let first = First<Outcome>()
        let request = Task {
            do {
                let fresh = try await live()
                if fresh.image == nil { keep(tool, args, fresh.json) }
                first.say(.fresh(fresh))
            } catch let error as PeerError where error.code == .away || error.code == .offline {
                first.say(.kept)
            } catch {
                first.say(.failed(error))
            }
        }
        let watch = Task {
            while !Task.isCancelled {
                let now = await presence()
                if now == .away || now == .offline {
                    try await Task.sleep(for: Self.grace)
                    first.say(.kept)
                    return
                }
                try await Task.sleep(for: .milliseconds(250))
            }
        }
        let outcome = await withTaskCancellationHandler { await first.value() } onCancel: { first.say(.failed(CancellationError())) }
        request.cancel()
        watch.cancel()
        switch outcome {
        case .fresh(let answer):
            return answer
        case .failed(let error):
            throw error
        case .kept:
            DispatchQueue.main.async { NotificationCenter.default.post(name: Self.served, object: self) }
            return CallAnswer(json: kept.json)
        }
    }

    /// How `answer` ended: the computer's answer, the kept one, or the request's failure.
    private enum Outcome: Sendable {
        case fresh(CallAnswer)
        case kept
        case failed(Error)
    }
}

/// The first of the values said, given to the one who waits for it; those said after it are passed over.
private final class First<Value: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var said: Value?
    private var waiter: CheckedContinuation<Value, Never>?

    func say(_ value: Value) {
        let waiter: CheckedContinuation<Value, Never>? = lock.withLock {
            guard said == nil else { return nil }
            said = value
            defer { self.waiter = nil }
            return self.waiter
        }
        waiter?.resume(returning: value)
    }

    func value() async -> Value {
        await withCheckedContinuation { continuation in
            let ready: Value? = lock.withLock {
                if let said { return said }
                waiter = continuation
                return nil
            }
            if let ready { continuation.resume(returning: ready) }
        }
    }
}

extension Peer {
    /// What the PDF and podcast caches put before a file's name: the demo's own, or the pairing's, so that a second
    /// computer paired keeps files of its own.
    var cacheScope: String {
        if isDemo { return "demo-" }
        if let relay = self as? RelayPeer { return relay.shelf.scope }
        return ""
    }

    /// The shelf of what this computer answered, kept on the phone; none for the demo.
    var offlineShelf: OfflineShelf? { (self as? RelayPeer)?.shelf }
}

extension RelayPeer {
    /// Forgets everything kept of this computer: its answers, PDFs and podcasts (unpaired, from either side).
    func forgetKept() async {
        await OfflineKeeper.shared.stop()
        shelf.forget()
        await PDFCache.shared.clear(scope: shelf.scope)
        await PodcastCache.shared.clear(scope: shelf.scope)
    }
}
