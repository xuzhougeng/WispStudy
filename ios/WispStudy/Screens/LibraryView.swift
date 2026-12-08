import SwiftUI

/// A library's papers, with search; 历史 and the library's assistant in the toolbar.
struct LibraryView: View {
    let library: String
    let name: String
    @Environment(\.peer) private var peer
    @State private var load: Load<JSON> = .loading
    @State private var query = ""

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
                    Section {
                        ForEach(papers, id: \.self) { paper in
                            NavigationLink(value: Route.paper(library: library, paper: paper["id"].text, title: paper["title"].text)) {
                                PaperRow(paper: paper)
                            }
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
        .searchable(text: $query, prompt: Text("题目、作者、期刊、标签"))
        .task(id: query) {
            if !query.isEmpty { try? await Task.sleep(for: .milliseconds(300)) }
            guard !Task.isCancelled else { return }
            await reload()
        }
        .refreshable { await reload() }
        .navigationTitle(Text(verbatim: name))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItemGroup(placement: .topBarTrailing) {
                NavigationLink(value: Route.history(library: library, paper: nil, title: name)) {
                    Image(systemName: "clock.arrow.circlepath")
                }
                .accessibilityLabel(Text("历史"))
                .accessibilityIdentifier("history")
                NavigationLink(value: Route.assistant(library: library, paper: nil, conversation: nil, title: name)) {
                    Image(systemName: "bubble.left.and.text.bubble.right")
                }
                .accessibilityLabel(Text("问助手"))
                .accessibilityIdentifier("ask-library")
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
