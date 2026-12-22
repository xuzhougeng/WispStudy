import Foundation
import Network
import Observation

/// 留着离线看: a paper's or a library's records, PDFs and podcasts fetched ahead of time while the phone is on Wi‑Fi,
/// so that they open when the computer cannot be reached. The PDFs and sounds are pinned in their caches (the caps
/// take none of them); what was kept is written beside the pairing's shelf (`kept.json`), so that it can be let go of.
/// One run at a time; it stops when the Wi‑Fi goes, and what it fetched stays. docs/dev/mobile.md, "The offline shelf".
@MainActor
@Observable
final class OfflineKeeper {
    static let shared = OfflineKeeper()

    enum State: Equatable {
        case idle
        /// Papers done of all, the one being fetched.
        case keeping(done: Int, of: Int)
        /// Kept, how many papers.
        case finished(Int)
        /// Not on Wi‑Fi: nothing fetched.
        case needsWiFi
        /// Stopped part of the way: the Wi‑Fi went, or the computer.
        case stopped(String)
    }

    private(set) var state: State = .idle
    /// Bumped when what is kept changes, for the menus that say 留着 or 不再留着.
    private(set) var changes = 0
    private var task: Task<Void, Never>?
    private var clearing: Task<Void, Never>?

    // MARK: what is kept

    /// The papers kept (`library/paper`) and the libraries kept, of the pairing of `peer`.
    func isKept(library: String, paper: String? = nil, peer: any Peer) -> Bool {
        _ = changes
        guard let shelf = peer.offlineShelf else { return false }
        return KeptList.read(shelf).has(paper.map { KeptList.paper(library, $0) } ?? KeptList.library(library))
    }

    /// Lets a paper or a library go: its files unpinned, so that the caps may take them again; nothing is deleted.
    func letGo(library: String, paper: String? = nil, peer: any Peer) {
        guard let shelf = peer.offlineShelf else { return }
        var list = KeptList.read(shelf)
        let papers = paper.map { [KeptList.paper(library, $0)] } ?? list.papers(of: library)
        for key in papers {
            for file in list.files[key] ?? [] {
                let scope = shelf.scope
                Task {
                    if file.hasPrefix("sound:") { await PodcastCache.shared.unpin(String(file.dropFirst(6)), scope: scope) } else { await PDFCache.shared.unpin(file, scope: scope) }
                }
            }
            list.files[key] = nil
        }
        if paper == nil { list.libraries.remove(library) }
        list.write(shelf)
        changes += 1
    }

    // MARK: keeping

    /// A paper: its record, marks, conversations, PDF and podcast.
    func keep(library: String, paperId: String, peer: any Peer) {
        start(peer, library: library, whole: false) { _ in [paperId] }
    }

    /// A library: its list and every paper of it as `keep(library:paperId:)` keeps one.
    func keep(library: String, peer: any Peer) {
        start(peer, library: library, whole: true) { peer in
            var ids: [String] = []
            // The first page as the library's screen asks for it, so that the screen opens offline; then the rest.
            let first = try await peer.call("list_papers", ["library": .string(library), "limit": 200]).json
            ids += first["papers"].array.map { $0["id"].text }
            let total = first["total"].int ?? ids.count
            while ids.count < total {
                let page = try await peer.call("list_papers", ["library": .string(library), "limit": 500, "offset": .number(Double(ids.count))]).json["papers"].array
                if page.isEmpty { break }
                ids += page.map { $0["id"].text }
            }
            _ = try? await peer.call("list_podcasts", ["library": .string(library), "limit": 0])
            return ids.filter { !$0.isEmpty }
        }
    }

    func stop() {
        task?.cancel()
        task = nil
        state = .idle
    }

    /// Said for a moment, then the line goes.
    private func settle(_ state: State) {
        self.state = state
        clearing?.cancel()
        clearing = Task { [weak self] in
            try? await Task.sleep(for: .seconds(4))
            guard !Task.isCancelled, let self, self.state == state else { return }
            self.state = .idle
        }
    }

    /// Fetches the papers `papers` names, one after another; `whole`: the library itself is marked kept.
    private func start(_ peer: any Peer, library: String, whole: Bool, papers: @escaping @Sendable (any Peer) async throws -> [String]) {
        guard let shelf = peer.offlineShelf else { return }
        task?.cancel()
        clearing?.cancel()
        task = Task { [weak self] in
            guard await Wifi.now() else {
                self?.settle(.needsWiFi)
                return
            }
            self?.state = .keeping(done: 0, of: 0)
            let watching = Wifi.watch()
            defer { watching.cancel() }
            do {
                let ids = try await papers(peer)
                if whole {
                    var list = KeptList.read(shelf)
                    list.libraries.insert(library)
                    list.write(shelf)
                }
                for (index, id) in ids.enumerated() {
                    try Task.checkCancellation()
                    guard watching.onWiFi else { throw Stop.wifi }
                    self?.state = .keeping(done: index, of: ids.count)
                    let files = try await Self.keepPaper(library: library, paper: id, peer: peer)
                    var list = KeptList.read(shelf)
                    list.files[KeptList.paper(library, id)] = files
                    list.write(shelf)
                    self?.changes += 1
                }
                self?.settle(.finished(ids.count))
            } catch is CancellationError {
            } catch Stop.wifi {
                self?.settle(.stopped(String(localized: "Wi‑Fi 断了，没存完的下次再存。")))
            } catch let error as PeerError {
                self?.settle(.stopped(error.message))
            } catch {
                self?.settle(.stopped(error.localizedDescription))
            }
            self?.changes += 1
        }
    }

    private enum Stop: Error { case wifi }

    /// One paper: what its screen asks (so that it opens offline), its main text (a PDF or an EPUB) and its podcast's sound and script, fetched and
    /// pinned. The names pinned, the sounds' as `sound:<id>`.
    nonisolated static func keepPaper(library: String, paper: String, peer: any Peer) async throws -> [String] {
        let record = try await peer.call("get_paper", ["library": .string(library), "paperId": .string(paper)]).json
        _ = try? await peer.call("list_pdf_annotations", ["library": .string(library), "paperId": .string(paper), "limit": 200])
        _ = try? await peer.call("list_note_sources", ["library": .string(library), "paperId": .string(paper)])
        let scope = peer.cacheScope
        var pinned: [String] = []
        if let main = mainFile(record) {
            let file = main["id"].text
            // An EPUB's words are an answer of the computer's, kept with the others; its file holds the pictures.
            if isEPUB(main) { _ = try? await peer.call("read_book", ["library": .string(library), "paperId": .string(paper), "resourceId": .string(file)]) }
            await PDFCache.shared.pin(file, scope: scope)
            pinned.append(file)
            _ = try await PDFCache.shared.fetch(file, library: library, paper: paper, peer: peer) { _, _ in }
        }
        let podcasts = (try? await Podcast.load(peer: peer, libraries: [(id: library, name: "")], paper: paper, limit: 1)) ?? []
        if let podcast = podcasts.first {
            // Its script, as the player asks for it.
            _ = try? await peer.call("read_podcast", ["library": .string(podcast.library), "paperId": .string(podcast.paper)])
            await PodcastCache.shared.pin(podcast.sound, scope: scope)
            pinned.append("sound:" + podcast.sound)
            if PodcastCache.shared.cached(podcast.sound, scope: scope) == nil { try await fetchSound(podcast, peer: peer) }
        }
        return pinned
    }

    /// A podcast's sound fetched whole into its cache, as the player fetches it, without playing.
    nonisolated static func fetchSound(_ podcast: Podcast, peer: any Peer) async throws {
        let fetch = try PodcastFetch(podcast: podcast, peer: peer)
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                let once = Once()
                fetch.observe { fetch in
                    switch fetch.state {
                    case .whole: if once.first() { continuation.resume() }
                    case .failed(let error), .waiting(let error): if once.first() { fetch.cancel(); continuation.resume(throwing: error) }
                    case .going: break
                    }
                }
                fetch.start()
            }
        } onCancel: {
            fetch.cancel()
        }
    }
}

/// Says yes once, for a continuation resumed from callbacks that may come more than once.
private final class Once: @unchecked Sendable {
    private let lock = NSLock()
    private var done = false
    func first() -> Bool { lock.withLock { defer { done = true }; return !done } }
}

/// What 留着离线看 kept of one pairing: the libraries, and for each paper (`library/paper`) the files pinned for it.
struct KeptList: Equatable {
    var libraries: Set<String> = []
    var files: [String: [String]] = [:]

    static func paper(_ library: String, _ paper: String) -> String { library + "/" + paper }
    static func library(_ library: String) -> String { "library:" + library }

    func has(_ key: String) -> Bool {
        key.hasPrefix("library:") ? libraries.contains(String(key.dropFirst(8))) : files[key] != nil
    }

    func papers(of library: String) -> [String] { files.keys.filter { $0.hasPrefix(library + "/") } }

    static func url(_ shelf: OfflineShelf) -> URL { shelf.folder.appendingPathComponent(OfflineShelf.keptName) }

    static func read(_ shelf: OfflineShelf) -> KeptList {
        guard let data = try? Data(contentsOf: url(shelf)), let json = try? JSON(data: data) else { return KeptList() }
        var list = KeptList()
        list.libraries = Set(json["libraries"].array.map(\.text))
        for (key, value) in json["papers"].object { list.files[key] = value.array.map(\.text) }
        return list
    }

    func write(_ shelf: OfflineShelf) {
        let json: JSON = ["libraries": .array(libraries.sorted().map { .string($0) }), "papers": .object(files.mapValues { .array($0.map { .string($0) }) })]
        try? FileManager.default.createDirectory(at: shelf.folder, withIntermediateDirectories: true)
        try? json.data().write(to: Self.url(shelf), options: .atomic)
    }
}

/// Whether the phone is on Wi‑Fi or Ethernet, as the system's path says.
enum Wifi {
    /// The path now.
    static func now() async -> Bool {
        await withCheckedContinuation { continuation in
            let monitor = NWPathMonitor()
            let once = Once()
            monitor.pathUpdateHandler = { path in
                guard once.first() else { return }
                monitor.cancel()
                continuation.resume(returning: path.status == .satisfied && (path.usesInterfaceType(.wifi) || path.usesInterfaceType(.wiredEthernet)))
            }
            monitor.start(queue: DispatchQueue(label: "com.wisp.study.wifi"))
        }
    }

    /// The path as it changes, read when asked.
    static func watch() -> Watch { Watch() }

    final class Watch: @unchecked Sendable {
        private let monitor = NWPathMonitor()
        private let lock = NSLock()
        private var local = true

        init() {
            monitor.pathUpdateHandler = { [weak self] path in
                self?.set(path.status == .satisfied && (path.usesInterfaceType(.wifi) || path.usesInterfaceType(.wiredEthernet)))
            }
            monitor.start(queue: DispatchQueue(label: "com.wisp.study.wifi.watch"))
        }

        private func set(_ local: Bool) { lock.withLock { self.local = local } }

        var onWiFi: Bool { lock.withLock { local } }

        func cancel() { monitor.cancel() }
    }
}
