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
    /// How many papers wait in 筛选: a row over the list opens it when there are some. A computer of an earlier build
    /// refuses `screening_queue`, which reads as none.
    @State private var waiting = 0

    var body: some View {
        Loaded(load: load, retry: reload) { answer in
            let papers = answer["papers"].array
            if papers.isEmpty {
                if query.isEmpty {
                    ContentUnavailableView("这个文献库还是空的", systemImage: "doc.text", description: Text("在电脑上加进来的文献会出现在这里。"))
                } else {
                    ContentUnavailableView.search(text: query)
                }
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
                    Section {
                        ForEach(papers, id: \.self) { paper in
                            RouteLink(Route.paper(library: library, paper: paper["id"].text, title: paper["title"].text)) {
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
                .listStyle(.plain)
            }
        }
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: Text("题目、作者、期刊、标签"))
        .task(id: query) {
            if !query.isEmpty { try? await Task.sleep(for: .milliseconds(300)) }
            guard !Task.isCancelled else { return }
            await reload()
        }
        .refreshable { await reload() }
        .contentMargins(.bottom, 88, for: .scrollContent)
        .overlay(alignment: .bottomTrailing) { AskButton(target: AskTarget(library: library, title: name)) }
        .onAppear { lastLibrary = library }
        .task { podcasts = await Podcast.count(peer: peer, libraries: [library]) }
        // Counted again each time the library comes back on screen: papers were decided in 筛选 meanwhile.
        .onAppear { Task { waiting = (try? await peer.call("screening_queue", ["library": .string(library), "limit": 0]).json["total"].int) ?? 0 } }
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

    private func reload() async {
        var args: [String: JSON] = ["library": .string(library), "limit": 200]
        if !query.isEmpty { args["query"] = .string(query) }
        let fresh = await Load.of { try await peer.call("list_papers", args).json }
        if case .loading = fresh { return }
        load = fresh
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
                        .accessibilityLabel(Text("有 PDF"))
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
