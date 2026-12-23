import CryptoKit
import Foundation

// Compiled into the app and into the share extension (WispStudyShare): the 待发箱 as files in the App Group's
// container, which both can reach. The extension only writes new items; the app sends them, changes their state and
// takes them away. docs/dev/mobile.md, "待发箱 and what is shared in".

/// One thing to be added to a library of the computer: a text (a DOI, an address, a shared page) or a file copied into
/// the outbox (a PDF, a file of references). Its `id` is what the computer knows it by on every attempt: the request id
/// of its `add`, the `upload` of its `put`.
struct OutboxItem: Codable, Identifiable, Equatable, Sendable {
    enum State: String, Codable, Sendable {
        /// 等电脑: not sent yet, or not answered because the computer could not be reached.
        case waiting
        /// 正在发送 (with `sent` of `size` for a file).
        case sending
        /// The computer took it: `answer` says what became of it.
        case done
        /// 没认出: the computer answered and it will answer the same again (no paper named, not a file it reads, too
        /// large). Not tried again.
        case refused
        /// 没发成: what may pass (the computer could not look it up, was busy, the bytes came garbled). Tried again by
        /// itself after `nextTry`, and by 再试一次.
        case failed
    }

    var id: String
    var library: String
    var libraryName: String
    /// What was typed, pasted or shared, for an `add`.
    var text: String?
    /// The file's name as it came, kept in the item's folder under this name, for a `put`.
    var file: String?
    var size: Int?
    /// The SHA-256 of the file in lowercase hex, worked out before the first part goes.
    var sha256: String?
    var at: Date
    var state: State = .waiting
    /// The bytes of the file the computer holds, as its last answer said.
    var sent: Int = 0
    /// Attempts that ended in `failed`, for the wait before the next.
    var tries: Int = 0
    var nextTry: Date?
    /// Why it was refused or failed: the computer's sentence, or the app's.
    var reason: String?
    /// The computer's `ok`, as JSON.
    var answer: Data?
    /// The title, once the computer said one.
    var title: String?
    var doneAt: Date?
    /// The id the next attempt goes by, when not `id`: a new one after the computer answered that adding failed (it
    /// keeps that answer by the id, and would give it again), never after an attempt whose answer did not come.
    var attempt: String?

    /// A 公众号 article as the app's web view read it (`ArticleReader`), sent with the `add`: 微信 answers only a browser,
    /// so the computer cannot read it itself.
    var article: ReadArticle?

    /// 整篇收进来 and the tag chosen with a text, sent with its `add`; nil for neither (and in an item of an earlier build).
    var keeping: Keeping?

    /// The address of a web page kept as it was shown (收这一页, `PageKeeper`): the file is the page, sent with this.
    /// `article` has its words, for a computer that takes no page yet.
    var page: String?

    /// The `add`'s request id, the `put`'s upload.
    var sendId: String { attempt ?? id }

    /// The 公众号 address the text is or holds, when it names one.
    var wechat: URL? { text.flatMap(WeChat.address(in:)) }

    /// A 公众号 article not read yet: it waits for the app's web view (the 待发箱 opens it), not for the computer.
    var unread: Bool { article == nil && wechat != nil }

    var isFile: Bool { file != nil }

    /// What the row calls it: the title once known, else the text on one line, else the file's name.
    var shownName: String {
        if let title, !title.isEmpty { return title }
        if let text { return text.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }.joined(separator: " ") }
        return file ?? ""
    }

    /// Not taken by the computer yet, so that deleting it loses nothing sent.
    var unsent: Bool { state == .waiting || state == .failed || state == .refused }
}

/// What an `add` asks besides the paper (docs/dev/mobile.md, "整篇收进来 and a tag"): `whole`, an article kept as a
/// record of its own (its words its full text) even when it names papers, beside them; `tag`, put on what came in.
struct Keeping: Codable, Equatable, Sendable {
    var whole = false
    var tag = ""

    var isEmpty: Bool { !whole && tag.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    /// Itself, or nil when it asks for nothing.
    var asked: Keeping? { isEmpty ? nil : Keeping(whole: whole, tag: tag.trimmingCharacters(in: .whitespacesAndNewlines)) }
}

/// An article as a page read in a browser gives it: its title, the 公众号 (or site), the date (`YYYY-MM-DD`), its words
/// (a paragraph a line) and the links in them. docs/dev/mobile.md, "Reading an article on the phone".
struct ReadArticle: Codable, Equatable, Sendable {
    var title: String
    var site: String
    var date: String
    var text: String
    var links: [String]
}

/// A web page as the app's web view showed it (`Web/page.js`): the page, or the dialog open over it, as a small HTML
/// document for the computer to read. docs/dev/mobile.md, "A page kept as it is shown".
struct ReadPage: Equatable, Sendable {
    var url: String
    var html: String
    /// Its title, site, date, words and links.
    var article: ReadArticle
}

/// The addresses of web pages the app may open for the person.
enum PageAddress {
    /// The first address of a page in a text, when it is no 公众号 article (which the app reads its own way).
    static func first(in text: String) -> URL? {
        guard WeChat.address(in: text) == nil else { return nil }
        for word in text.split(whereSeparator: { $0.isWhitespace || "，。；、“”「」<>\"'".contains($0) }) {
            guard let start = word.range(of: "http", options: .caseInsensitive) else { continue }
            let candidate = String(word[start.lowerBound...]).trimmingCharacters(in: CharacterSet(charactersIn: ".,;:!?)）】]"))
            if let url = URL(string: candidate), url.host() != nil, ["http", "https"].contains(url.scheme?.lowercased()) { return url }
        }
        return nil
    }
}

/// 微信's articles: read only by a browser, so on the phone.
enum WeChat {
    /// The first address of `mp.weixin.qq.com` in a text.
    static func address(in text: String) -> URL? {
        for word in text.split(whereSeparator: { $0.isWhitespace || "，。；、“”「」<>\"'".contains($0) }) {
            guard let start = word.range(of: "http", options: .caseInsensitive) else { continue }
            let candidate = String(word[start.lowerBound...]).trimmingCharacters(in: CharacterSet(charactersIn: ".,;:!?)）】]"))
            guard let url = URL(string: candidate), let host = url.host()?.lowercased(), url.scheme?.lowercased().hasPrefix("http") == true else { continue }
            if host == "mp.weixin.qq.com" { return url }
        }
        return nil
    }
}

/// The libraries the extension offers, and which pairing new items belong to: written by the app whenever the computer
/// said its libraries (from the offline shelf too), read by the extension.
struct ShareState: Codable, Equatable, Sendable {
    struct Library: Codable, Equatable, Sendable, Hashable {
        var id: String
        var name: String
    }
    /// The pairing's room (`RemoteKeys.room`): its outbox's folder.
    var room: String
    var computer: String
    var libraries: [Library]
    /// The library last added to, chosen first.
    var last: String?
    /// 整篇收进来 as it was last chosen, by the app's sheet or the extension's.
    var whole: Bool? = nil
    /// The tags of each library as the computer last said them (`library_status`), offered with a text to add.
    var tags: [String: [String]]? = nil
}

/// The outbox of one pairing: an item a file (`<id>.json`), its copied file in a folder of the same id.
final class OutboxStore: @unchecked Sendable {
    /// The App Group the app and its share extension share (both targets' entitlements).
    static let group = "group.com.wisp.study.ios"
    /// The most a file may be: the computer refuses more (`UPLOAD_MOST`).
    static let largest = 200 * 1024 * 1024
    /// How long a done item stays listed.
    static let keptDone: TimeInterval = 7 * 24 * 3600

    /// Where every pairing's outbox is: the App Group's container, or, where there is none (a build without the
    /// entitlement), the app's own Application Support, which the extension cannot reach.
    static var root: URL {
        if let group = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group) {
            return group.appendingPathComponent("Outbox", isDirectory: true)
        }
        return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("Outbox", isDirectory: true)
    }

    let room: String
    let folder: URL
    private let lock = NSLock()

    init(room: String, root: URL = OutboxStore.root) {
        self.room = room
        self.folder = root.appendingPathComponent(room, isDirectory: true)
    }

    /// Every item, the oldest first: the order they are sent in.
    func all() -> [OutboxItem] {
        lock.withLock {
            let names = (try? FileManager.default.contentsOfDirectory(atPath: folder.path)) ?? []
            let decoder = JSONDecoder()
            let items = names.filter { $0.hasSuffix(".json") }.compactMap { name -> OutboxItem? in
                guard let data = try? Data(contentsOf: folder.appendingPathComponent(name)) else { return nil }
                return try? decoder.decode(OutboxItem.self, from: data)
            }
            return items.sorted { ($0.at, $0.id) < ($1.at, $1.id) }
        }
    }

    func item(_ id: String) -> OutboxItem? {
        lock.withLock { (try? Data(contentsOf: url(id))).flatMap { try? JSONDecoder().decode(OutboxItem.self, from: $0) } }
    }

    func save(_ item: OutboxItem) {
        lock.withLock {
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            guard let data = try? JSONEncoder().encode(item) else { return }
            try? data.write(to: url(item.id), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        }
    }

    /// The item and its file, gone.
    func remove(_ id: String) {
        lock.withLock {
            try? FileManager.default.removeItem(at: url(id))
            try? FileManager.default.removeItem(at: folder.appendingPathComponent(id, isDirectory: true))
        }
    }

    /// The copied file of an item.
    func fileURL(_ item: OutboxItem) -> URL? {
        item.file.map { folder.appendingPathComponent(item.id, isDirectory: true).appendingPathComponent($0) }
    }

    @discardableResult
    func add(text: String, library: ShareState.Library, keeping: Keeping? = nil, at: Date = Date()) -> OutboxItem {
        var item = OutboxItem(id: Self.newId(), library: library.id, libraryName: library.name, text: text, at: at)
        item.keeping = keeping?.asked
        save(item)
        return item
    }

    /// A page kept as it was shown: its file, its address and its words.
    @discardableResult
    func add(page: ReadPage, library: ShareState.Library, tag: String = "", at: Date = Date()) throws -> OutboxItem {
        let data = Data(page.html.utf8)
        if data.isEmpty { throw Refusal.empty }
        if data.count > Self.largest { throw Refusal.tooLarge }
        let id = Self.newId()
        let title = Self.safeName(page.article.title.isEmpty ? (URL(string: page.url)?.host() ?? "page") : page.article.title)
        let name = String(title.prefix(60)) + ".html"
        let into = folder.appendingPathComponent(id, isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: into, withIntermediateDirectories: true)
            try data.write(to: into.appendingPathComponent(name), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        } catch {
            try? FileManager.default.removeItem(at: into)
            throw Refusal.unreadable
        }
        var item = OutboxItem(id: id, library: library.id, libraryName: library.name, text: page.url, file: name, size: data.count, at: at)
        item.title = page.article.title
        item.article = page.article
        item.page = page.url
        item.keeping = Keeping(tag: tag).asked
        save(item)
        return item
    }

    enum Refusal: Error, Equatable {
        case empty, tooLarge, unreadable
    }

    /// A file copied into the outbox (what another app shares is not kept for long), under the name it came by.
    @discardableResult
    func add(copying source: URL, name: String? = nil, library: ShareState.Library, at: Date = Date()) throws -> OutboxItem {
        let size = (try? source.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? (try? FileManager.default.attributesOfItem(atPath: source.path)[.size] as? Int) ?? nil
        guard let size else { throw Refusal.unreadable }
        if size == 0 { throw Refusal.empty }
        if size > Self.largest { throw Refusal.tooLarge }
        let id = Self.newId()
        let fileName = Self.safeName(name ?? source.lastPathComponent)
        let into = folder.appendingPathComponent(id, isDirectory: true)
        do {
            try FileManager.default.createDirectory(at: into, withIntermediateDirectories: true)
            try FileManager.default.copyItem(at: source, to: into.appendingPathComponent(fileName))
        } catch {
            try? FileManager.default.removeItem(at: into)
            throw Refusal.unreadable
        }
        let item = OutboxItem(id: id, library: library.id, libraryName: library.name, file: fileName, size: size, at: at)
        save(item)
        return item
    }

    /// Takes away the done items listed longer than `keptDone`.
    func prune(now: Date = Date()) {
        for item in all() where item.state == .done && now.timeIntervalSince(item.doneAt ?? item.at) > Self.keptDone {
            remove(item.id)
        }
    }

    /// The whole outbox of this pairing, gone (the pairing ended: nothing in it can reach a computer any more).
    func forget() {
        lock.withLock { _ = try? FileManager.default.removeItem(at: folder) }
    }

    private func url(_ id: String) -> URL { folder.appendingPathComponent(id + ".json") }

    /// 32 hex digits, as the protocol's ids are.
    static func newId() -> String {
        var generator = SystemRandomNumberGenerator()
        return (0..<16).map { _ in String(format: "%02x", UInt8.random(in: 0...255, using: &generator)) }.joined()
    }

    /// A name that stays one file's name in the item's folder.
    static func safeName(_ name: String) -> String {
        let cleaned = name.replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: ":", with: "-").trimmingCharacters(in: .whitespacesAndNewlines)
        return cleaned.isEmpty || cleaned.hasPrefix(".") ? "file" + cleaned : cleaned
    }

    // MARK: the state the extension reads

    /// A PDF explicitly kept on the phone by the share sheet. No pairing or outbox item is involved.
    static var readingInbox: URL { root.deletingLastPathComponent().appending(path: "ReadingInbox", directoryHint: .isDirectory) }

    static func keepForReading(_ url: URL, name: String, folder: URL = readingInbox) throws {
        let manager = FileManager.default
        let key = UUID().uuidString
        var target = folder.appending(path: key, directoryHint: .isDirectory)
        try manager.createDirectory(at: target, withIntermediateDirectories: true)
        do {
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            try target.setResourceValues(values)
            let temp = target.appending(path: "copy.part")
            try manager.copyItem(at: url, to: temp)
            try manager.moveItem(at: temp, to: target.appending(path: safeName(name)))
        } catch {
            try? manager.removeItem(at: target)
            throw error
        }
    }

    static func shareFile(root: URL) -> URL { root.appendingPathComponent("share.json") }

    static func readShare(root: URL = OutboxStore.root) -> ShareState? {
        (try? Data(contentsOf: shareFile(root: root))).flatMap { try? JSONDecoder().decode(ShareState.self, from: $0) }
    }

    static func writeShare(_ state: ShareState?, root: URL = OutboxStore.root) {
        let file = shareFile(root: root)
        guard let state, let data = try? JSONEncoder().encode(state) else {
            try? FileManager.default.removeItem(at: file)
            return
        }
        try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try? data.write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    /// The SHA-256 of a file in lowercase hex, read a megabyte at a time.
    static func sha256(of url: URL) throws -> String {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        var hash = SHA256()
        while let chunk = try handle.read(upToCount: 1 << 20), !chunk.isEmpty { hash.update(data: chunk) }
        return hash.finalize().map { String(format: "%02x", $0) }.joined()
    }

    /// What the extension and the add sheet take as a file: a PDF or a file of references, by its name.
    static let fileExtensions: Set<String> = ["pdf", "ris", "enw", "nbib", "bib", "ciw", "xml"]
}
