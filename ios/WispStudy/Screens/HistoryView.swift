import SwiftUI

/// 历史 of a library or of a paper: its saved conversations, the latest first (`list_note_sources`).
struct HistoryView: View {
    let library: String
    let paper: String?
    let title: String
    @Environment(\.peer) private var peer
    @State private var load: Load<[JSON]> = .loading
    @State private var query = ""
    @State private var found: Load<[JSON]>?

    var body: some View {
        Group {
            if let found, !query.isEmpty {
                Loaded(load: found, retry: search) { hits in
                    if hits.isEmpty {
                        ContentUnavailableView.search(text: query)
                    } else {
                        List(hits, id: \.self) { hit in
                            RouteLink(Route.conversation(library: library, id: hit["id"].text, paper: paper)) {
                                VStack(alignment: .leading, spacing: 4) {
                                    Text(verbatim: hit["title"].text).font(.body).lineLimit(2)
                                    Text(verbatim: hit["excerpt"].text).font(.footnote).foregroundStyle(.secondary).lineLimit(3)
                                }
                            }
                        }
                        .listStyle(.plain)
                    }
                }
            } else {
                Loaded(load: load, retry: reload) { conversations in
                    if conversations.isEmpty {
                        ContentUnavailableView("还没有对话", systemImage: "bubble.left.and.bubble.right", description: Text(paper == nil ? "在这个文献库里问过的问题会出现在这里。" : "关于这篇文献问过的问题会出现在这里。"))
                    } else {
                        List(conversations, id: \.self) { conversation in
                            RouteLink(Route.conversation(library: library, id: conversation["id"].text, paper: paper)) {
                                ConversationRow(conversation: conversation)
                            }
                        }
                        .listStyle(.plain)
                    }
                }
            }
        }
        .searchable(text: $query, prompt: Text("在对话里找"))
        .onSubmit(of: .search) { Task { await search() } }
        .onChange(of: query) { if query.isEmpty { found = nil } }
        .refreshable { await reload() }
        .navigationTitle(Text("历史"))
        .navigationBarTitleDisplayMode(.inline)
        .task { await reload() }
    }

    private func reload() async {
        var args: [String: JSON] = ["library": .string(library)]
        if let paper { args["paperId"] = .string(paper) }
        let fresh = await Load.of { try await peer.call("list_note_sources", args).json["conversations"].array }
        if case .loading = fresh { return }
        load = fresh
    }

    private func search() async {
        guard !query.isEmpty else { return }
        found = .loading
        found = await Load.of { try await peer.call("search_conversations", ["library": .string(library), "query": .string(query)]).json["conversations"].array }
    }
}

struct ConversationRow: View {
    let conversation: JSON

    var body: some View {
        let questions = conversation["questions"].array
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: conversation["title"].text.isEmpty ? questions.first?["text"].text ?? "" : conversation["title"].text)
                .font(.body)
                .lineLimit(2)
            if questions.count > 1 {
                Text("\(questions.count) 个问题")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 2)
    }
}

/// An earlier conversation, read as it was saved: each answer drawn from its `shown` text, so its citations
/// open the paper at the page as a new answer's do.
struct ConversationView: View {
    let library: String
    let id: String
    let paper: String?
    @Environment(\.peer) private var peer
    @Environment(Router.self) private var router
    @Environment(AppModel.self) private var model
    @State private var load: Load<JSON> = .loading
    @State private var outside: URL?

    var body: some View {
        Loaded(load: load, retry: reload) { answer in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 18) {
                    Text(verbatim: answer["updatedAt"].text.shownDate)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .center)
                    if !answer["omitted"].array.isEmpty {
                        Text("更早的 \(answer["omitted"].array.count) 个问题没有列出。")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                    ForEach(Self.turns(of: answer)) { turn in
                        TurnView(turn: turn) { url in follow(url, router: router) { outside = $0 } }
                    }
                }
                .padding(16)
            }
            .safeAreaInset(edge: .bottom) {
                NavigationLink(value: Route.assistant(library: library, paper: answer["about"]["paperId"].string ?? paper, conversation: id, title: answer["title"].text)) {
                    Label("接着问", systemImage: "arrowshape.turn.up.left")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .background(.bar)
                .accessibilityIdentifier("go-on")
            }
        }
        .navigationTitle(Text(verbatim: load.value?["title"].text ?? ""))
        // The computer said this conversation has more: read again.
        .onChange(of: model.notices.freshened) { _, notice in
            if notice?.conversation == id { Task { await reload() } }
        }
        .navigationBarTitleDisplayMode(.inline)
        .alert("打开这个网址？", isPresented: Binding { outside != nil } set: { if !$0 { outside = nil } }, presenting: outside) { url in
            Button("打开") { UIApplication.shared.open(url) }
            Button("取消", role: .cancel) {}
        } message: { url in
            Text(verbatim: url.absoluteString)
        }
        .task { await reload() }
    }

    private func reload() async {
        let fresh = await Load.of { try await peer.call("read_conversation", ["library": .string(library), "id": .string(id), "maxChars": 100000]).json }
        if case .loading = fresh { return }
        load = fresh
    }

    /// The turns of `read_conversation`'s messages: a question, the tool lines under it, its answer as `shown`. A question
    /// that quoted the PDF (引用给助手) has its passages drawn as they were when it was asked, apart from its words
    /// (`quotes`, `words`); a computer of an earlier build sends neither, and the question is its text.
    nonisolated static func turns(of answer: JSON) -> [Turn] {
        var turns: [Turn] = []
        for message in answer["messages"].array {
            switch message["role"].text {
            case "user":
                let quotes = message["quotes"].array.map { Passage(text: $0["text"].text, page: $0["page"].int ?? 1, last: $0["last"].int ?? $0["page"].int ?? 1) }
                turns.append(Turn(question: quotes.isEmpty ? message["text"].text : message["words"].text, passages: quotes, done: true))
            case "tool":
                guard !turns.isEmpty else { continue }
                let name = message["name"].text
                turns[turns.count - 1].tools.append(Turn.Tool(id: "\(turns[turns.count - 1].tools.count)", name: name, title: message["title"].string ?? message["text"].string ?? name, state: .done))
            case "assistant":
                let text = message["shown"].string ?? message["text"].text
                if turns.isEmpty { turns.append(Turn(question: "", done: true)) }
                turns[turns.count - 1].answer += (turns[turns.count - 1].answer.isEmpty ? "" : "\n\n") + text
            default: break
            }
        }
        return turns
    }
}
