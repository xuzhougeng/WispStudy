import SwiftUI

/// A library's papers, with search; 播客 (when it has one), 笔记, 历史 and 添加文献 in the toolbar, the library's assistant in
/// the floating button; a long press on a paper offers quick questions and the ways to its PDF, notes and conversations
/// (`paperActions`).
struct LibraryView: View {
    let library: String
    let name: String
    @Environment(\.peer) private var peer
    @Environment(Router.self) private var router
    @Environment(\.inList) private var inList
    /// 添加文献's sheet is open.
    @State private var adding = false
    @State private var load: Load<JSON> = .loading
    @State private var query = ""
    /// The library last opened: the one the shelf's floating button asks.
    @AppStorage("lastLibrary") private var lastLibrary = ""
    /// How many podcasts the library holds: 播客 is in the toolbar when there is one.
    @State private var podcasts = 0
    /// How many papers wait in 筛选: a row over the list opens it when there are some. Nil until counted; a computer of
    /// an earlier build refuses `screening_queue`, which reads as none.
    @State private var waiting: Int?
    /// How many papers were judged 不确定 or 排除, which are not in the list: an empty one says so.
    @State private var passed = 0
    @State private var onScreen = false
    /// Reads the library again once the decisions of 筛选 have arrived.
    @State private var settling: Task<Void, Never>?
    /// The last visit to this library's 筛选: on a large screen it stands beside the list, and on a phone its decisions
    /// may still be on their way when the person is back here.
    private var visit: Screening? { Screening.visit(library: library, peer: peer) }

    var body: some View {
        Loaded(load: load, retry: reload) { answer in
            let papers = answer["papers"].array
            let waiting = waiting ?? 0
            if papers.isEmpty, !query.isEmpty {
                ContentUnavailableView.search(text: query)
            } else if papers.isEmpty, waiting == 0 {
                empty(answer)
            } else {
                List {
                    if waiting > 0, query.isEmpty {
                        Section {
                            RouteLink(Route.screening(library: library, title: name)) {
                                Label { Text("筛选 · \(waiting) 篇等你判断") } icon: { Image(systemName: "checklist") }
                            }
                            .accessibilityIdentifier("screening")
                        }
                    }
                    if papers.isEmpty {
                        // Under the row and not over the list, so that large text pushes it down instead of covering the row.
                        empty(answer)
                            .padding(.top, 60)
                            .frame(maxWidth: .infinity)
                            .listRowSeparator(.hidden)
                    } else {
                        Section {
                            ForEach(papers, id: \.self) { paper in
                                RouteLink(Route.paper(library: library, paper: paper["id"].text, title: paper["title"].text), pdf: ["stored", "textless"].contains(paper["fulltext"].text)) {
                                    PaperRow(paper: paper)
                                }
                                .paperActions(library: library, paper: paper)
                            }
                        } header: {
                            if let total = answer["total"].int, total > papers.count {
                                Text("共 \(total) 篇，显示前 \(papers.count) 篇")
                            }
                        }
                    }
                }
                .listStyle(.plain)
            }
        }
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: Text("题目、作者、期刊、标签"))
        .task(id: query) {
            if !query.isEmpty { try? await Task.sleep(for: .milliseconds(300)) }
            guard !Task.isCancelled else { return }
            await reload()
        }
        .refreshable {
            async let counted: Void = count()
            await reload()
            await counted
        }
        .contentMargins(.bottom, 88, for: .scrollContent)
        .overlay(alignment: .bottomTrailing) { AskButton(target: AskTarget(library: library, title: name)) }
        .onAppear { lastLibrary = library }
        .task { podcasts = await Podcast.count(peer: peer, libraries: [library]) }
        // Counted again each time the library comes back on screen: papers were decided in 筛选 meanwhile.
        .onAppear {
            onScreen = true
            Task { await count() }
        }
        .onDisappear { onScreen = false }
        // The row follows what is decided in 筛选 at once; the list, when the decisions have arrived.
        .onChange(of: visit?.total) { _, total in if let total { waiting = total } }
        .onChange(of: visit?.sending ?? false) { _, sending in
            settling?.cancel()
            guard !sending, onScreen else { return }
            settling = Task {
                // Several decided in a row are read once, after the last.
                try? await Task.sleep(for: .milliseconds(600))
                guard !Task.isCancelled else { return }
                await count()
                await reload()
            }
        }
        .navigationTitle(Text(verbatim: name))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                if podcasts > 0 {
                    NavigationLink(value: Route.podcasts(library: library, title: name)) {
                        Image(systemName: "headphones")
                    }
                    .accessibilityLabel(Text("播客"))
                    .accessibilityIdentifier("podcasts")
                }
                NavigationLink(value: Route.notes(NotesScope(library: library, paper: nil, title: name))) {
                    Image(systemName: "note.text")
                }
                .accessibilityLabel(Text("笔记"))
                .accessibilityIdentifier("notes")
                NavigationLink(value: Route.history(library: library, paper: nil, title: name)) {
                    Image(systemName: "clock.arrow.circlepath")
                }
                .accessibilityLabel(Text("历史"))
                .accessibilityIdentifier("history")
                Button { adding = true } label: { Image(systemName: "plus") }
                    .accessibilityLabel(Text("添加文献"))
                    .accessibilityIdentifier("add-paper")
            }
        }
        .sheet(isPresented: $adding) {
            AddPaperSheet(peer: peer, library: ShareState.Library(id: library, name: name), changed: { _ in Task { await reload() } }) { route in
                adding = false
                router.push(route, fromList: inList)
            }
        }
    }

    /// What stands in the place of a list with no paper in it.
    @ViewBuilder
    private func empty(_ answer: JSON) -> some View {
        switch EmptyLibrary.of(inbox: answer["inbox"].int ?? 0, waiting: waiting, passed: passed, sending: visit?.sending ?? false) {
        case .counting:
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        case .waiting:
            ContentUnavailableView("文献都还在筛选里", systemImage: "checklist", description: Text("检索带来的文献先在「筛选」里等你判断，纳入的会出现在这里。"))
        case .passed(let count):
            ContentUnavailableView("还没有纳入的文献", systemImage: "doc.text", description: Text("判断过的 \(count) 篇是「不确定」或「排除」，纳入的会出现在这里。"))
        case .nothing:
            ContentUnavailableView("这个文献库还是空的", systemImage: "doc.text", description: Text("在电脑上加进来的文献会出现在这里。"))
        }
    }

    private func count() async {
        let queue = (try? await peer.call("screening_queue", ["library": .string(library), "limit": 0]).json) ?? .null
        passed = (queue["decided"]["uncertain"].int ?? 0) + (queue["decided"]["irrelevant"].int ?? 0)
        // The computer still counts the decisions on their way as waiting; the visit that made them does not.
        if let visit, visit.sending { waiting = visit.total } else { waiting = queue["total"].int ?? 0 }
    }

    private func reload() async {
        var args: [String: JSON] = ["library": .string(library), "limit": 200]
        if !query.isEmpty { args["query"] = .string(query) }
        let fresh = await Load.of { try await peer.call("list_papers", args).json }
        if case .loading = fresh { return }
        load = fresh
    }
}

/// Why a library's list has no paper: the papers a search brings in wait in 筛选 and join the list once included, so a
/// list without any is not always an empty library.
enum EmptyLibrary: Equatable {
    /// Not known yet.
    case counting
    /// Papers wait in 筛选, or decisions made there have not reached the computer.
    case waiting
    /// All were judged, none 纳入: how many.
    case passed(Int)
    case nothing

    /// `inbox` is what `list_papers` says waits outside the list (the 不确定 ones too), `waiting` the papers in 筛选's
    /// queue (nil until counted), `passed` those judged 不确定 or 排除.
    static func of(inbox: Int, waiting: Int?, passed: Int, sending: Bool) -> EmptyLibrary {
        if sending || (waiting ?? 0) > 0 { return .waiting }
        if passed > 0 { return .passed(passed) }
        // Not counted yet, or an earlier build that refuses to count: the list itself says that papers wait.
        if inbox > 0 { return .waiting }
        return waiting == nil ? .counting : .nothing
    }
}

struct PaperRow: View {
    let paper: JSON
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let large = typeSize.isAccessibilitySize
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: paper["title"].text.isEmpty ? String(localized: "（无题）") : paper["title"].text)
                .font(.body)
                .lineLimit(large ? 8 : 3)
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                if paper["starred"].bool == true {
                    Image(systemName: "star.fill").foregroundStyle(.yellow).font(.caption)
                        .accessibilityLabel(Text("收藏"))
                }
                if paper["fulltext"].text == "stored" {
                    Image(systemName: "doc.richtext").foregroundStyle(.secondary).font(.caption)
                        .accessibilityLabel(Text("有全文"))
                }
                Text(verbatim: byline)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .lineLimit(large ? 4 : 1)
            }
        }
        .padding(.vertical, 3)
    }

    private var byline: String {
        [paper["authors"].text, paper["year"].int.map(String.init) ?? "", paper["journal"].text].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}
