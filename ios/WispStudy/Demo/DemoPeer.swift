import Foundation

/// The demo (演示): the same screens over the libraries of the `seed` example, as the real tools
/// answered for them (`ios/Demo/make.sh` keeps those answers in the bundle), and a scripted
/// assistant. Nothing goes over the network, so a review never depends on a server.
final class DemoPeer: Peer, @unchecked Sendable {
    let isDemo = true
    let fixtures: DemoFixtures
    /// How long the demo pauses between the steps of an answer; 0 in tests.
    let pace: Double
    /// Conversations asked in this demo, so that 历史 shows them. Guarded by `lock`.
    private var asked: [DemoConversation] = []
    private var stopped: Set<String> = []
    /// 筛选 in the demo: the decisions made here, by paper, and each write's papers in the order decided. Kept while
    /// the app runs, never written: the demo's queue comes back with the app. Guarded by `lock`.
    private var decided: [String: String] = [:]
    private var writes: [[String]] = []
    private let lock = NSLock()

    init(fixtures: DemoFixtures = .bundled, pace: Double = 1) {
        self.fixtures = fixtures
        self.pace = pace
    }

    func hello() async throws -> Hello {
        try await pause(0.25)
        let takes = Takes.demo
        return Hello(["name": .string(String(localized: "演示电脑")), "app": "demo", "contract": 1, "libraries": fixtures.answer("list_libraries", [:])?["libraries"] ?? [],
                      "takes": ["quotes": .number(Double(takes.quotes)), "quoteChars": .number(Double(takes.quoteChars)), "pictures": .number(Double(takes.pictures)), "pictureBytes": .number(Double(takes.pictureBytes))]])
    }

    func call(_ tool: String, _ args: [String: JSON]) async throws -> CallAnswer {
        try await pause(0.2)
        var args = args
        if let library = args["library"]?.string { args["library"] = .string(fixtures.libraryId(library) ?? library) }
        switch tool {
        case "list_papers": return CallAnswer(json: fixtures.papers(args))
        case "list_notes": return CallAnswer(json: fixtures.notes(args))
        case "list_note_sources": return CallAnswer(json: withAsked(fixtures.answer(tool, args) ?? ["conversations": [], "saved": []], args))
        case "read_conversation":
            if let id = args["id"]?.string, let own = lock.withLock({ asked.first { $0.id == id } }) { return CallAnswer(json: own.json(libraryName: fixtures.libraryName(own.library))) }
        case "search_conversations": return CallAnswer(json: searchConversations(args))
        case "search_fulltext": return CallAnswer(json: fixtures.searchFulltext(args))
        case "list_podcasts": return CallAnswer(json: fixtures.podcasts(args))
        case "screening_queue": return CallAnswer(json: fixtures.screeningQueue(args, decided: lock.withLock { decided }))
        // The demo's computer has translated nothing: the reader says so when 对照译文 is tapped.
        case "read_pdf_translation": return CallAnswer(json: fixtures.answer(tool, args) ?? ["paragraphs": 0, "translated": 0, "passages": []])
        default: break
        }
        guard let answer = fixtures.answer(tool, args) else {
            if tool == "read_podcast" { throw PeerError(code: .notFound, message: String(localized: "这篇文献还没有播客。")) }
            throw PeerError(code: .notFound, message: String(localized: "演示里没有这一项。"))
        }
        return CallAnswer(json: answer)
    }

    func file(library: String, paper: String, file: String, from: Int) -> AsyncThrowingStream<FilePart, Error> {
        let data = fixtures.file(file)
        let pace = self.pace
        return AsyncThrowingStream { continuation in
            let task = Task {
                guard let data else {
                    continuation.finish(throwing: PeerError(code: .notFound, message: String(localized: "演示里没有这个文件。")))
                    return
                }
                let hash = sha256Hex(data)
                // Parts of 32 KB with a pause, so that the progress is seen as it is with a computer.
                var at = min(max(from, 0), data.count)
                repeat {
                    let size = min(32 * 1024, data.count - at)
                    let last = at + size >= data.count
                    if pace > 0 { try? await Task.sleep(for: .milliseconds(Int(90 * pace))) }
                    if Task.isCancelled { return }
                    continuation.yield(FilePart(from: at, size: size, total: data.count, sha256: hash, last: last, bytes: data.subdata(in: at..<at + size)))
                    at += size
                } while at < data.count
                continuation.finish()
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func ask(_ question: Question) -> Asking {
        let id = randomHex()
        let script = DemoScript(fixtures: fixtures)
        let reply = script.reply(to: question)
        let pace = self.pace
        let (events, continuation) = AsyncStream<AskEvent>.makeStream()
        let task = Task {
            let conversation = question.conversation ?? "C-demo-\(randomHex(bytes: 6))"
            continuation.yield(.started(conversation: conversation, model: "demo"))
            var shown = ""
            func wait(_ seconds: Double) async { if pace > 0 { try? await Task.sleep(for: .milliseconds(Int(seconds * 1000 * pace))) } }
            for tool in reply.tools {
                await wait(0.3)
                continuation.yield(.tool(call: tool.call, name: tool.name, title: tool.title, state: .running))
                await wait(0.7)
                continuation.yield(.tool(call: tool.call, name: tool.name, title: tool.title, state: tool.state))
            }
            // The answer comes in pieces of a few characters, never cut inside a link: what was sent
            // is the beginning of what is sent next, as `remote::shown` promises.
            for piece in DemoScript.pieces(reply.text) {
                if self.lock.withLock({ self.stopped.contains(id) }) || Task.isCancelled {
                    continuation.yield(.done(conversation: conversation, stopped: true, shown: shown))
                    self.remember(question, conversation: conversation, answer: shown, tools: reply.tools)
                    continuation.finish()
                    return
                }
                await wait(0.035)
                shown += piece
                continuation.yield(.text(piece))
            }
            await wait(0.1)
            self.remember(question, conversation: conversation, answer: shown, tools: reply.tools)
            continuation.yield(.done(conversation: conversation, stopped: false, shown: shown))
            continuation.finish()
        }
        continuation.onTermination = { _ in task.cancel() }
        return Asking(id: id, events: events)
    }

    func stop(ask: String) async {
        lock.withLock { _ = stopped.insert(ask) }
    }

    /// The demo's libraries are what the fixtures kept: nothing is added to them.
    func add(library: String, text: String, id: String, article: ReadArticle?, keeping: Keeping?) async throws -> Added {
        try await pause(0.6)
        throw PeerError(code: .refused, message: String(localized: "演示里不能往文献库里添加文献。"))
    }

    /// Nothing is sent in the demo: its outbox (`Outbox.demo`) only shows what one looks like.
    func put(_ part: PutPart) async throws -> PutAnswer {
        throw PeerError(code: .refused, message: String(localized: "演示里不能往文献库里添加文献。"))
    }

    func seenNow() async -> Presence { .here }

    /// Decisions of 筛选, kept in memory as the computer would write them.
    func screen(library: String, decisions: [Choice], write: Int?, id: String) async throws -> Screened {
        try await pause(0.3)
        let library = fixtures.libraryId(library) ?? library
        return lock.withLock {
            var was = "pending"
            let write = write.flatMap { writes.indices.contains($0) ? $0 : nil } ?? { writes.append([]); return writes.count - 1 }()
            for made in decisions {
                was = decided[made.paper] ?? "pending"
                decided[made.paper] = made.status
                writes[write].append(made.paper)
            }
            let last = decisions.last ?? Choice(paper: "", status: "")
            let left = fixtures.screeningQueue(["library": .string(library)], decided: decided)["total"].int ?? 0
            // `most` as `remote::SCREEN_MOST`.
            return Screened(["write": .number(Double(write)), "paper": .string(last.paper), "screening": .string(last.status), "was": .string(was), "left": .number(Double(left)), "most": 50])
        }
    }

    func unscreen(library: String, write: Int) async throws -> Screened {
        try await pause(0.3)
        let library = fixtures.libraryId(library) ?? library
        return lock.withLock {
            guard writes.indices.contains(write), let paper = writes[write].popLast() else { return Screened(["paper": nil]) }
            decided[paper] = nil
            let left = fixtures.screeningQueue(["library": .string(library)], decided: decided)["total"].int ?? 0
            return Screened(["paper": .string(paper), "back": true, "screening": "pending", "left": .number(Double(left))])
        }
    }

    /// No podcast is made in the demo; its paper has one already.
    func makePodcast(library: String, paper: String) -> AsyncStream<PodcastEvent> {
        let pace = self.pace
        return AsyncStream { continuation in
            let task = Task {
                if pace > 0 { try? await Task.sleep(for: .milliseconds(Int(600 * pace))) }
                continuation.yield(.failed(PeerError(code: .refused, message: String(localized: "演示里不能生成播客：演示的文献已经带着一期播客。"))))
                continuation.finish()
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    func presence() -> AsyncStream<Presence> {
        AsyncStream { continuation in
            continuation.yield(.here)
        }
    }

    func unpair() async {}

    private func pause(_ seconds: Double) async throws {
        if pace > 0 { try await Task.sleep(for: .milliseconds(Int(seconds * 1000 * pace))) }
    }

    private func remember(_ question: Question, conversation: String, answer: String, tools: [DemoScript.Tool]) {
        lock.withLock {
            if let i = asked.firstIndex(where: { $0.id == conversation }) {
                asked[i].said.append((question.text, answer, tools))
            } else {
                asked.insert(DemoConversation(id: conversation, library: question.library, paper: question.paper, said: [(question.text, answer, tools)]), at: 0)
            }
        }
    }

    /// The conversations asked in this demo first, as `list_note_sources` lists them.
    private func withAsked(_ answer: JSON, _ args: [String: JSON]) -> JSON {
        let library = args["library"]?.string ?? ""
        let paper = args["paperId"]?.string ?? ""
        let own = lock.withLock { asked.filter { $0.library == library && ($0.paper ?? "") == paper } }
        guard !own.isEmpty else { return answer }
        var object = answer.object
        object["conversations"] = .array(own.map(\.source) + answer["conversations"].array)
        return .object(object)
    }

    private func searchConversations(_ args: [String: JSON]) -> JSON {
        let library = args["library"]?.string ?? ""
        let query = args["query"]?.string ?? ""
        let words = query.split(whereSeparator: \.isWhitespace).map { $0.lowercased() }
        var found: [JSON] = []
        let own = lock.withLock { asked.filter { $0.library == library } }
        let all = own.map { $0.json(libraryName: fixtures.libraryName(library)) } + fixtures.conversations(library)
        for conversation in all {
            let messages = conversation["messages"].array
            let whole = messages.map { $0["text"].text.lowercased() }.joined(separator: "\n")
            guard !words.isEmpty, words.allSatisfy({ whole.contains($0) }) else { continue }
            let hit = messages.first { m in words.contains { m["text"].text.lowercased().contains($0) } }
            found.append([
                "id": conversation["id"], "title": conversation["title"], "updatedAt": conversation["updatedAt"],
                "about": .string(conversation["about"]["kind"].text == "paper" ? "文献的对话" : "文献库的对话"),
                "questions": conversation["questions"], "question": hit?["question"] ?? 1,
                "said": .string(hit?["role"].text == "user" ? "问题" : "回答"), "excerpt": .string(String(hit?["text"].text.prefix(160) ?? "")),
            ])
        }
        return ["query": .string(query), "total": .number(Double(found.count)), "conversations": .array(Array(found.prefix(8)))]
    }
}

/// A conversation asked in the demo, kept while the app runs.
struct DemoConversation: Sendable {
    var id: String
    var library: String
    var paper: String?
    var said: [(question: String, answer: String, tools: [DemoScript.Tool])]
    let createdAt = ISO8601DateFormatter().string(from: Date())

    var source: JSON {
        ["id": .string(id), "title": .string(said.first?.question ?? ""), "questions": .array(said.enumerated().map { ["number": .number(Double($0.offset + 1)), "text": .string($0.element.question), "images": 0] })]
    }

    func json(libraryName: String) -> JSON {
        var messages: [JSON] = []
        for (n, turn) in said.enumerated() {
            let question = JSON.number(Double(n + 1))
            messages.append(["role": "user", "text": .string(turn.question), "question": question])
            for tool in turn.tools { messages.append(["role": "tool", "name": .string(tool.name), "title": .string(tool.title), "question": question]) }
            messages.append(["role": "assistant", "text": .string(turn.answer), "shown": .string(turn.answer), "question": question])
        }
        return [
            "id": .string(id), "title": .string(said.first?.question ?? ""),
            "library": ["id": .string(library), "name": .string(libraryName)],
            "about": paper.map { ["kind": "paper", "paperId": .string($0)] } ?? ["kind": "library"],
            "createdAt": .string(createdAt), "updatedAt": .string(createdAt),
            "questions": .number(Double(said.count)), "messages": .array(messages), "sources": [], "omitted": [],
        ]
    }
}

/// The answers `make.sh` kept, with the arguments each was given.
struct DemoFixtures: Sendable {
    struct Call: Sendable { var tool: String; var args: [String: JSON]; var answer: JSON }
    let calls: [Call]
    let folder: URL

    static let bundled: DemoFixtures = {
        let folder = Bundle.main.url(forResource: "fixtures", withExtension: nil) ?? Bundle.main.bundleURL.appendingPathComponent("fixtures")
        return DemoFixtures(folder: folder)
    }()

    init(folder: URL) {
        self.folder = folder
        var calls: [Call] = []
        if let data = try? Data(contentsOf: folder.appendingPathComponent("calls.json")), let index = try? JSON(data: data) {
            for entry in index["calls"].array {
                guard let file = entry["file"].string, let data = try? Data(contentsOf: folder.appendingPathComponent(file)), let answer = try? JSON(data: data) else { continue }
                calls.append(Call(tool: entry["tool"].text, args: entry["args"].object, answer: answer))
            }
        }
        self.calls = calls
    }

    /// Arguments that only say how much to give, not what: a fixture answers whatever they are.
    private static let measures: Set<String> = ["limit", "offset", "maxChars", "pages", "page", "questions", "from"]

    /// The kept answer whose arguments are those of the request (measures aside).
    func answer(_ tool: String, _ args: [String: JSON]) -> JSON? {
        calls.first { call in
            call.tool == tool && call.args.allSatisfy { key, value in Self.measures.contains(key) || args[key] == value }
                && args.allSatisfy { key, _ in Self.measures.contains(key) || call.args[key] != nil || key == "query" }
        }?.answer
    }

    var libraries: [JSON] { answer("list_libraries", [:])?["libraries"].array ?? [] }

    func libraryId(_ idOrName: String) -> String? {
        libraries.first { $0["id"].text == idOrName || $0["name"].text == idOrName }?["id"].string
    }

    func libraryName(_ id: String) -> String { libraries.first { $0["id"].text == id }?["name"].text ?? id }

    /// `screening_queue` over the kept queue of a library (`make.sh` keeps all of it): the papers decided in this demo
    /// leave it, and its part (`group`), counts and page are worked out here as the computer works them out.
    func screeningQueue(_ args: [String: JSON], decided: [String: String]) -> JSON {
        guard let kept = answer("screening_queue", ["library": args["library"] ?? .null]) else {
            return ["goal": "", "total": 0, "matching": 0, "offset": 0, "counts": [:], "papers": []]
        }
        let queue = kept["papers"].array.filter { decided[$0["id"].text] == nil }
        let group = args["group"]?.string ?? ""
        let matching = group.isEmpty ? queue : queue.filter { $0["group"].text == group }
        var counts: [String: JSON] = [:]
        for paper in queue { counts[paper["group"].text] = .number(Double((counts[paper["group"].text]?.int ?? 0) + 1)) }
        let offset = max(args["offset"]?.int ?? 0, 0), limit = max(args["limit"]?.int ?? 20, 0)
        // `skip`: what the phone holds is left out before the page, as the computer does.
        let skip = Set((args["skip"]?.array ?? []).compactMap(\.string))
        let rest = matching.filter { !skip.contains($0["id"].text) }
        var answer = kept.object
        answer["total"] = .number(Double(queue.count))
        answer["matching"] = .number(Double(matching.count))
        answer["skipped"] = .number(Double(matching.count - rest.count))
        answer["offset"] = .number(Double(offset))
        answer["counts"] = .object(counts)
        answer["papers"] = .array(Array(rest.dropFirst(offset).prefix(limit)))
        return .object(answer)
    }

    /// `list_papers`, its search done here over the kept list: every word in the title, the authors, the journal, the tags or the DOI.
    func papers(_ args: [String: JSON]) -> JSON {
        var plain = args
        plain["query"] = nil
        guard var answer = self.answer("list_papers", plain)?.object else {
            return ["papers": [], "total": 0, "offset": 0]
        }
        let query = args["query"]?.string ?? ""
        let words = query.split(whereSeparator: \.isWhitespace).map { $0.lowercased() }
        if !words.isEmpty {
            let papers = (answer["papers"] ?? []).array.filter { paper in
                let text = [paper["title"].text, paper["authors"].text, paper["journal"].text, paper["doi"].text, paper["year"].int.map(String.init) ?? ""].joined(separator: " ").lowercased() + " " + paper["tags"].array.map(\.text).joined(separator: " ").lowercased()
                return words.allSatisfy { text.contains($0) }
            }
            answer["papers"] = .array(papers)
            answer["total"] = .number(Double(papers.count))
        }
        return .object(answer)
    }

    /// `list_notes`, made here from what was kept of each paper (`get_paper`'s notes, `list_pdf_annotations`), as
    /// the desktop's `notebook` reads them: the latest written first, counted by kind before one kind is chosen.
    func notes(_ args: [String: JSON]) -> JSON {
        let library = args["library"]?.string ?? ""
        let papers = answer("list_papers", ["library": .string(library)])?["papers"].array ?? []
        var all: [(note: JSON, paper: JSON)] = []
        for paper in papers {
            let id = paper["id"].text
            let record = answer("get_paper", ["library": .string(library), "paperId": .string(id)]) ?? .null
            if !record["notes"].text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                all.append((["kind": "notes", "mark": nil, "id": .string(id), "paperId": .string(id), "title": paper["title"], "file": "", "attachment": 0, "page": 0,
                             "quote": "", "note": record["notes"], "color": "", "at": record["updatedAt"]], paper))
            }
            let marks = answer("list_pdf_annotations", ["library": .string(library), "paperId": .string(id)])?["annotations"].array ?? []
            all += Notebook.fromMarks(marks, titles: [id: paper["title"].text]).map { ($0, paper) }
        }
        let only = args["paperId"]?.string ?? ""
        let words = (args["query"]?.string ?? "").split(whereSeparator: \.isWhitespace).map { $0.lowercased() }
        let found = all.filter { note, paper in
            guard only.isEmpty || note["paperId"].text == only else { return false }
            let text = [note["quote"].text, note["note"].text, paper["title"].text, paper["authors"].text, paper["journal"].text, paper["year"].int.map(String.init) ?? ""].joined(separator: "\n").lowercased()
                + "\n" + paper["tags"].array.map(\.text).joined(separator: "\n").lowercased()
            return words.allSatisfy { text.contains($0) }
        }.map(\.note).sorted { $0["at"].text > $1["at"].text }
        var counts: [String: JSON] = [:]
        for kind in Notebook.Kind.allCases { counts[kind.rawValue] = .number(Double(found.filter { $0["kind"].text == kind.rawValue }.count)) }
        let kind = args["kind"]?.string ?? ""
        let shown = found.filter { kind.isEmpty || $0["kind"].text == kind }
        let limit = args["limit"]?.int ?? 100
        return ["total": .number(Double(shown.count)), "offset": 0, "counts": .object(counts), "notes": .array(Array(shown.prefix(limit)))]
    }

    /// The conversations kept for a library, as `read_conversation` answered them.
    func conversations(_ library: String) -> [JSON] {
        calls.filter { $0.tool == "read_conversation" && $0.args["library"]?.string == library }.map(\.answer)
    }

    /// `search_fulltext` over the pages `read_fulltext` gave: each page where the phrase is, with a piece around it.
    func searchFulltext(_ args: [String: JSON]) -> JSON {
        let query = (args["query"]?.string ?? "").lowercased()
        var hits: [JSON] = []
        for call in calls where call.tool == "read_fulltext" && (args["paperId"] == nil || call.args["paperId"] == args["paperId"]) {
            for page in call.answer["pages"].array {
                let text = page["text"].text.replacingOccurrences(of: "\n", with: " ")
                guard !query.isEmpty, let range = text.lowercased().range(of: query) else { continue }
                let lower = text.index(range.lowerBound, offsetBy: -60, limitedBy: text.startIndex) ?? text.startIndex
                let upper = text.index(range.upperBound, offsetBy: 60, limitedBy: text.endIndex) ?? text.endIndex
                hits.append(["paperId": call.answer["paperId"], "title": call.answer["title"], "page": page["page"], "snippet": .string(String(text[lower..<upper]))])
            }
        }
        return ["query": .string(query), "total": .number(Double(hits.count)), "hits": .array(hits)]
    }

    /// The demo's own paper: the one whose PDF is in the bundle.
    var demoPaper: (library: String, paper: String, file: String, title: String)? {
        for call in calls where call.tool == "get_paper" {
            if let file = call.answer["files"].array.first(where: { self.file($0["id"].text) != nil }) {
                return (call.args["library"]?.text ?? "", call.answer["id"].text, file["id"].text, call.answer["title"].text)
            }
        }
        return nil
    }

    /// A file of the demo, under the id `get_paper` gave it: the sample article, or another file `get_paper` names that
    /// the fixtures hold under its title (a podcast's sound); a podcast's sound `get_paper` does not name is
    /// `demo-podcast.wav`.
    func file(_ id: String) -> Data? {
        for call in calls where call.tool == "get_paper" {
            guard let named = call.answer["files"].array.first(where: { $0["id"].text == id }) else { continue }
            let title = named["title"].text
            guard !title.isEmpty, !title.contains("/"), !title.hasPrefix(".") else { continue }
            if let data = try? Data(contentsOf: folder.appendingPathComponent(title)) { return data }
        }
        let sound = calls.contains { $0.tool == "list_podcasts" && $0.answer["podcasts"].array.contains { $0["sound"]["file"].text == id } }
        return sound ? try? Data(contentsOf: folder.appendingPathComponent("demo-podcast.wav")) : nil
    }

    /// `list_podcasts`, from the kept list of the library's: one paper's alone when asked, only the count for a limit of 0.
    /// No podcasts when none was kept.
    func podcasts(_ args: [String: JSON]) -> JSON {
        let library = args["library"]?.string ?? ""
        let kept = answer("list_podcasts", ["library": .string(library)])?["podcasts"].array ?? []
        let paper = args["paperId"]?.string ?? ""
        let found = kept.filter { paper.isEmpty || $0["paperId"].text == paper }
        let offset = max(args["offset"]?.int ?? 0, 0)
        let limit = min(max(args["limit"]?.int ?? 100, 0), 500)
        return ["total": .number(Double(found.count)), "offset": .number(Double(offset)), "podcasts": .array(Array(found.dropFirst(offset).prefix(limit)))]
    }
}
