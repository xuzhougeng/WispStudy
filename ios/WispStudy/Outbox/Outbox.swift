import Foundation
import Observation

/// 待发箱: what was added on the phone (the `+` sheet, a file opened in the app, what the share extension wrote) waiting
/// for the computer, and sent to it in order, one at a time, whenever the computer is there. The items are files in the
/// App Group's container (`OutboxStore`), one outbox a pairing; the computer is the only library, and nothing here is
/// ever added on the phone alone. docs/dev/mobile.md, "待发箱 and what is shared in".
@MainActor
@Observable
final class Outbox {
    /// Every item, the oldest first.
    private(set) var items: [OutboxItem] = []
    /// The demo's outbox: shown, never sent.
    private(set) var isDemo = false
    /// The app is in front: an item done while it is not is told by a notification.
    var active = true
    @ObservationIgnored private(set) var store: OutboxStore?
    @ObservationIgnored private var running: Task<Void, Never>?
    @ObservationIgnored private var timer: Task<Void, Never>?
    /// Asked to deliver again when an item that failed is due (the app checks the computer is there first).
    @ObservationIgnored var due: (@MainActor () -> Void)?
    /// Something was taken into a library: the libraries' counts are read again.
    @ObservationIgnored var tookIn: (@MainActor () -> Void)?
    /// Items that were done while the app was not in front, to be told of.
    @ObservationIgnored var told: (@MainActor ([OutboxItem]) -> Void)?
    /// The clock (the tests move it).
    @ObservationIgnored var now: @Sendable () -> Date = { Date() }

    init() {}

    /// The outbox of a pairing, or none.
    func use(_ store: OutboxStore?) {
        stop()
        isDemo = false
        self.store = store
        items = []
        reload()
    }

    /// The demo's: two items done and one waiting, in the interface's language. Nothing is sent.
    func useDemo() {
        stop()
        store = nil
        isDemo = true
        items = Self.demoItems(now: now())
    }

    private func stop() {
        running?.cancel()
        running = nil
        timer?.cancel()
        timer = nil
    }

    /// Reads the items again (the extension may have written some), done ones older than a week taken away. One left
    /// sending by a run that is no more (the app was killed) waits again.
    func reload() {
        guard let store else { return }
        store.prune(now: now())
        var all = store.all()
        if running == nil {
            for index in all.indices where all[index].state == .sending {
                all[index].state = .waiting
                store.save(all[index])
            }
        }
        items = all
    }

    /// What waits or is not done: the shelf's row counts these.
    var open: [OutboxItem] { items.filter { $0.state != .done } }

    func item(_ id: String) -> OutboxItem? { items.first { $0.id == id } }

    /// Whether anything would be sent now.
    var hasDue: Bool { items.contains(where: isDue) }

    // MARK: adding and taking away

    @discardableResult
    func add(text: String, library: ShareState.Library, keeping: Keeping? = nil) -> OutboxItem? {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }
        if isDemo {
            var item = OutboxItem(id: OutboxStore.newId(), library: library.id, libraryName: library.name, text: text, at: nextAt)
            item.keeping = keeping?.asked
            items.append(item)
            return item
        }
        guard let store else { return nil }
        let item = store.add(text: text, library: library, keeping: keeping, at: nextAt)
        items.append(item)
        return item
    }

    /// A file copied into the outbox.
    @discardableResult
    func add(file: URL, name: String? = nil, library: ShareState.Library) throws -> OutboxItem {
        guard let store else { throw OutboxStore.Refusal.unreadable }
        let item = try store.add(copying: file, name: name, library: library, at: nextAt)
        items.append(item)
        return item
    }

    /// A page kept as it was shown.
    @discardableResult
    func add(page: ReadPage, library: ShareState.Library, tag: String = "") throws -> OutboxItem {
        guard let store else { throw OutboxStore.Refusal.unreadable }
        let item = try store.add(page: page, library: library, tag: tag, at: nextAt)
        items.append(item)
        return item
    }

    /// When a new item is added: now, and never at or before the last, so that the order sent is the order added.
    private var nextAt: Date {
        let last = items.map(\.at).max() ?? .distantPast
        return max(now(), last.addingTimeInterval(0.001))
    }

    /// Takes away an item not being sent.
    func delete(_ id: String) {
        guard let item = item(id), item.state != .sending else { return }
        store?.remove(id)
        items.removeAll { $0.id == id }
    }

    /// 再试一次: waits again, to go with the next delivery, which is asked for. What the computer refused goes by a new id
    /// (it keeps its refusal by the old one): nothing of it was taken in.
    func retry(_ id: String) {
        guard var item = item(id), item.state == .failed || item.state == .refused else { return }
        if item.state == .refused { item.attempt = OutboxStore.newId() }
        item.state = .waiting
        item.nextTry = nil
        item.reason = nil
        put(item)
        due?()
    }

    private func put(_ item: OutboxItem) {
        if !isDemo { store?.save(item) }
        if let index = items.firstIndex(where: { $0.id == item.id }) { items[index] = item } else { items.append(item) }
    }

    /// Due to be sent: waiting, or failed and its wait over; never a 公众号 article not read yet.
    private func isDue(_ item: OutboxItem) -> Bool {
        guard !item.unread else { return false }
        return item.state == .waiting || (item.state == .failed && (item.nextTry ?? .distantPast) <= now())
    }

    /// The 公众号 articles that wait to be read in the app's web view, the oldest first.
    var toRead: [OutboxItem] { items.filter { $0.unread && $0.state != .done && $0.state != .sending } }

    /// An article read in the web view: kept with its item, which waits to be sent now (and is, when the computer is there).
    func read(_ id: String, _ article: ReadArticle) {
        guard var item = item(id) else { return }
        item.article = article
        if item.title == nil || item.title?.isEmpty == true, !article.title.isEmpty { item.title = article.title }
        if item.state == .failed || item.state == .refused { item.state = .waiting; item.nextTry = nil; item.reason = nil }
        put(item)
        due?()
    }

    // MARK: sending

    /// Starts sending what is due, unless a run is under way. The caller knows the computer is there.
    func deliver(peer: any Peer) {
        guard !isDemo, store != nil, running == nil else { return }
        running = Task { [weak self] in
            await self?.runAll(peer)
            self?.running = nil
        }
    }

    /// Sends what is due and returns when it is done (a background refresh, the tests). A run under way is waited for.
    func deliverNow(peer: any Peer) async {
        if let running { await running.value; return }
        deliver(peer: peer)
        await running?.value
    }

    private func runAll(_ peer: any Peer) async {
        reload()
        var doneAway: [OutboxItem] = []
        var took = false
        while !Task.isCancelled, let store, let next = items.first(where: isDue) {
            var item = next
            item.state = .sending
            put(item)
            if item.isFile, item.sha256 == nil {
                guard let url = store.fileURL(item), let sum = try? await Task.detached(operation: { try OutboxStore.sha256(of: url) }).value else {
                    item.state = .refused
                    item.reason = String(localized: "文件读不出来了。")
                    put(item)
                    continue
                }
                item.sha256 = sum
                put(item)
            }
            let id = item.id
            let sent = await OutboxSending.send(item, peer: peer, store: store) { [weak self] have in
                await MainActor.run { self?.progressed(id, have) }
            }
            guard self.store === store, var now = self.item(id) else { break }
            Self.apply(sent, to: &now, at: self.now())
            put(now)
            if case .unreached = sent { break }
            if now.state == .done { took = true }
            if now.state == .done, !active { doneAway.append(now) }
        }
        if took { tookIn?() }
        if !doneAway.isEmpty { told?(doneAway) }
        scheduleRetry()
    }

    private func progressed(_ id: String, _ have: Int) {
        guard var item = item(id), item.state == .sending else { return }
        item.sent = have
        put(item)
    }

    /// What one attempt makes of an item.
    nonisolated static func apply(_ sent: OutboxSending.Result, to item: inout OutboxItem, at now: Date) {
        switch sent {
        case .taken(let added):
            item.state = .done
            item.answer = added.json.data()
            // An article is called by its own title, whether it was kept or named papers.
            let title = (added.kind == .article || added.fromArticle) && !added.articleTitle.isEmpty ? added.articleTitle : added.title
            if !title.isEmpty { item.title = title }
            item.reason = nil
            item.doneAt = now
            if let size = item.size { item.sent = size }
        case .refused(let reason):
            item.state = .refused
            item.reason = reason
        case .failed(let reason), .again(let reason):
            if case .failed = sent { item.attempt = OutboxStore.newId() }
            item.state = .failed
            item.tries += 1
            item.reason = reason
            // 1, 2, 4 … minutes, at most an hour.
            item.nextTry = now.addingTimeInterval(min(60 * pow(2, Double(item.tries - 1)), 3600))
        case .unreached:
            item.state = .waiting
        }
    }

    /// An item that failed is tried again by itself when its wait is over, while the app runs.
    private func scheduleRetry() {
        timer?.cancel()
        timer = nil
        guard let next = items.filter({ $0.state == .failed }).compactMap(\.nextTry).min() else { return }
        let wait = max(next.timeIntervalSince(now()), 1)
        timer = Task { [weak self] in
            try? await Task.sleep(for: .seconds(wait))
            guard !Task.isCancelled else { return }
            self?.due?()
        }
    }

    // MARK: the demo

    static func demoItems(now: Date) -> [OutboxItem] {
        // The demo's libraries are named in Chinese in either language, as its fixtures are.
        let llm = ShareState.Library(id: "L-1796864730696-086d511170f6120b", name: "大语言模型")
        let roots = ShareState.Library(id: "L-1796864730718-a25aee6afa593dab", name: "植物根尖单细胞")
        var paper = OutboxItem(id: "demo-outbox-1", library: llm.id, libraryName: llm.name, text: "https://arxiv.org/abs/1706.03762", at: now.addingTimeInterval(-26 * 3600))
        apply(.taken(Added(["outcome": "held", "paperId": "P-1796864730716-3e87b2b9c9ea871d", "title": "Attention Is All You Need", "pdf": "had"])), to: &paper, at: now.addingTimeInterval(-26 * 3600 + 20))
        let article = String(localized: "一个根尖里的九类细胞")
        var shared = OutboxItem(id: "demo-outbox-2", library: roots.id, libraryName: roots.name, text: "https://mp.weixin.qq.com/s/demo-root-tip", at: now.addingTimeInterval(-3 * 3600))
        let named: JSON = ["outcome": "held", "paperId": "P-1796864832682-4dde4ca5116f1630", "title": "Cell Identity Along a Model Root Tip: A Sample Single-Cell Atlas", "pdf": "had"]
        apply(.taken(Added(["outcome": "held", "paperId": "P-1796864832682-4dde4ca5116f1630", "title": "Cell Identity Along a Model Root Tip: A Sample Single-Cell Atlas", "pdf": "had", "kind": "article", "papers": [named], "article": ["title": .string(article), "site": .string(String(localized: "根尖读书会"))]])), to: &shared, at: now.addingTimeInterval(-3 * 3600 + 40))
        let waiting = OutboxItem(id: "demo-outbox-3", library: roots.id, libraryName: roots.name, file: String(localized: "根毛发育综述.pdf"), size: 2_340_000, at: now.addingTimeInterval(-600))
        return [paper, shared, waiting]
    }
}

/// One attempt at sending an item: an `add` with the item's id as the request's, or a file's `put` parts.
enum OutboxSending {
    enum Result: Equatable, Sendable {
        /// The computer took it in (added or had it): what became of it.
        case taken(Added)
        /// The computer answered and would answer the same again.
        case refused(String)
        /// The computer answered that it failed (a lookup, a page that was a check, a file garbled on the way): tried
        /// again later under a new id, since nothing was taken in and the computer keeps that answer by the old one.
        case failed(String)
        /// What may pass without an answer of the computer's about the item (busy, a garbled answer): tried again later
        /// under the same id.
        case again(String)
        /// The computer or the relay could not be reached: it waits for the computer.
        case unreached
    }

    /// Sends one item; `progress` hears the bytes of a file the computer holds as they grow.
    static func send(_ item: OutboxItem, peer: any Peer, store: OutboxStore, progress: @escaping @Sendable (Int) async -> Void) async -> Result {
        do {
            if item.isFile {
                do {
                    return result(of: try await putFile(item, peer: peer, store: store, progress: progress))
                } catch let error as PeerError where error.code == .refused && item.page != nil && item.article != nil {
                    // A computer that takes no page yet: its words go, as an article's. By an id of their own, the same
                    // on every attempt, since the computer keeps its refusal by the upload's.
                    let keeping = Keeping(whole: true, tag: item.keeping?.tag ?? "")
                    return result(of: try await peer.add(library: item.library, text: item.page ?? "", id: String(item.sendId.reversed()), article: item.article, keeping: keeping))
                }
            }
            return result(of: try await peer.add(library: item.library, text: item.text ?? "", id: item.sendId, article: item.article, keeping: item.keeping))
        } catch {
            return result(of: error)
        }
    }

    static func result(of added: Added) -> Result {
        switch added.outcome {
        case .added, .held: return .taken(added)
        case .failed: return .failed(added.reason.isEmpty ? String(localized: "电脑没能添加，过一会儿再试。") : added.reason)
        case .inTrash, .notFound, .notRecognised: return .refused(added.reason.isEmpty ? String(localized: "没有认出要添加的文献。") : added.reason)
        }
    }

    static func result(of error: Error) -> Result {
        guard let error = error as? PeerError else {
            return error is CancellationError ? .unreached : .failed(error.localizedDescription)
        }
        switch error.code {
        case .away, .offline, .unpaired: return .unreached
        case .failed: return .failed(error.message)
        case .busy, .broken: return .again(error.message)
        case .refused, .notFound, .tooNew, .appTooOld: return .refused(error.message)
        }
    }

    /// The file in parts, one at a time, each sent after the one before was answered: first a part of no bytes to learn
    /// how far an earlier attempt came, then from there (`have`) to the end. A computer that holds the whole is sent
    /// the last part of no bytes at the end, and answers what became of the file.
    static func putFile(_ item: OutboxItem, peer: any Peer, store: OutboxStore, progress: @escaping @Sendable (Int) async -> Void) async throws -> Added {
        guard let url = store.fileURL(item), let total = item.size, let sum = item.sha256, let name = item.file else {
            throw PeerError(code: .refused, message: String(localized: "文件读不出来了。"))
        }
        let handle: FileHandle
        do { handle = try FileHandle(forReadingFrom: url) } catch { throw PeerError(code: .refused, message: String(localized: "文件读不出来了。")) }
        defer { try? handle.close() }
        func part(from: Int, last: Bool, bytes: Data) -> PutPart {
            PutPart(upload: item.sendId, library: item.library, name: name, from: from, total: total, sha256: sum, last: last, bytes: bytes, page: item.page, tag: item.keeping?.tag ?? "")
        }
        var answer = try await peer.put(part(from: 0, last: false, bytes: Data()))
        var have = -1
        var same = 0
        while true {
            switch answer {
            case .taken(let added):
                return added
            case .have(let held):
                let held = min(max(held, 0), total)
                // A computer that keeps answering the same without the part it was sent: not to be sent forever.
                if held == have { same += 1 } else { same = 0 }
                if same >= 3 { throw PeerError.broken() }
                have = held
                await progress(have)
            }
            try Task.checkCancellation()
            if have >= total {
                answer = try await peer.put(part(from: total, last: true, bytes: Data()))
                continue
            }
            let size = min(PutPart.most, total - have)
            try handle.seek(toOffset: UInt64(have))
            let bytes = try handle.read(upToCount: size) ?? Data()
            guard bytes.count == size else { throw PeerError(code: .refused, message: String(localized: "文件读不出来了。")) }
            answer = try await peer.put(part(from: have, last: have + size == total, bytes: bytes))
        }
    }
}

extension Added {
    /// The answer as the computer sent it, the fields this app reads: kept with an outbox item.
    var json: JSON {
        var fields: [String: JSON] = ["outcome": .string(outcome.rawValue), "paperId": .string(paper), "title": .string(title), "reason": .string(reason), "pdfReason": .string(pdfReason)]
        if let pdf { fields["pdf"] = .string(pdf.rawValue) }
        if let kind { fields["kind"] = .string(kind.rawValue) }
        if let count { fields["count"] = .number(Double(count)) }
        if let held { fields["held"] = .number(Double(held)) }
        if !papers.isEmpty { fields["papers"] = .array(papers.map(\.json)) }
        if !articleTitle.isEmpty || !articleSite.isEmpty || !articleURL.isEmpty { fields["article"] = ["title": .string(articleTitle), "site": .string(articleSite), "url": .string(articleURL)] }
        if whole { fields["whole"] = .bool(true) }
        if !tag.isEmpty { fields["tag"] = .string(tag) }
        return .object(fields)
    }
}

extension OutboxItem {
    /// What the computer answered, when it took the item.
    var added: Added? { answer.flatMap { try? JSON(data: $0) }.map(Added.init) }
}
