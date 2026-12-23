import SwiftUI

/// 待发箱: every item of the outbox, the oldest first, with its library and its state; swiped away while not sent,
/// 再试一次 for what did not go, 打开 for what the computer took. From the shelf's row and from 设置.
struct OutboxView: View {
    /// Opens where an item done leads (its paper, or its library); nil: the shelf's router, pushed as the lists push.
    var opening: ((Route) -> Void)? = nil
    @Environment(AppModel.self) private var model
    @Environment(Router.self) private var router
    @Environment(\.inList) private var inList
    /// The 公众号 article being read in the web view.
    @State private var reading: OutboxItem?
    /// Articles whose reading the person closed: not opened again by themselves while the list is shown.
    @State private var closed: Set<String> = []

    var body: some View {
        let outbox = model.outbox
        Group {
            if outbox.items.isEmpty {
                ContentUnavailableView("待发箱是空的", systemImage: "tray", description: Text("电脑连不上时添加的文献、从别的应用分享来的链接和文件，先存在这里，电脑在时自动发过去。"))
            } else {
                List {
                    Section {
                        ForEach(outbox.items.reversed()) { item in
                            OutboxRow(item: item, open: open, retry: { outbox.retry(item.id) }, read: { reading = item })
                                .swipeActions {
                                    if item.unsent {
                                        Button(role: .destructive) { outbox.delete(item.id) } label: { Label("删除", systemImage: "trash") }
                                    }
                                }
                        }
                    } footer: {
                        Text(footer)
                    }
                }
                .listStyle(.insetGrouped)
                .accessibilityIdentifier("outbox")
            }
        }
        .navigationTitle("待发箱")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear {
            outbox.reload()
            readNext()
        }
        // A 公众号 article queued unread (shared from 微信 with no network) is read here, the person seeing it load.
        .sheet(item: $reading, onDismiss: readNext) { item in
            NavigationStack {
                Group {
                    if let url = item.wechat {
                        ArticleReaderView(url: url) { article in
                            outbox.read(item.id, article)
                            reading = nil
                        }
                        .padding()
                    }
                }
                .navigationTitle(Text(verbatim: item.libraryName))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("关闭") { closed.insert(item.id); reading = nil }
                    }
                }
            }
        }
    }

    /// Opens the next article to read, unless the person closed it, the computer's relay cannot be reached (no
    /// network), or this is the demo.
    private func readNext() {
        guard model.mode == .paired, model.presence != .offline, reading == nil else { return }
        guard let next = model.outbox.toRead.first(where: { !closed.contains($0.id) }) else { return }
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(400))
            if reading == nil { reading = next }
        }
    }

    private var footer: LocalizedStringKey {
        if model.mode == .demo { return "演示里的待发箱只是个样子，什么也不发。" }
        switch model.presence {
        case .here: return "电脑在线，等着的会按顺序一项一项发过去。发完的留 7 天。"
        default: return "电脑在时自动发过去，打开应用时也会发；还没发的可以左滑删掉。发完的留 7 天。"
        }
    }

    private func open(_ item: OutboxItem) {
        guard let route = OutboxRow.route(item) else { return }
        if let opening { opening(route) } else { router.push(route, fromList: inList) }
    }
}

/// One item: what it is, its library, its state, and what can be done with it.
struct OutboxRow: View {
    let item: OutboxItem
    let open: (OutboxItem) -> Void
    let retry: () -> Void
    var read: () -> Void = {}

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: symbol)
                .foregroundStyle(color)
                .frame(width: 22)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(verbatim: item.shownName)
                    .font(.subheadline)
                    .lineLimit(2)
                Text(verbatim: "\(item.libraryName) · \(Self.when(item.doneAt ?? item.at))")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                state
                    .font(.caption)
                    .foregroundStyle(item.state == .done ? Color.secondary : color)
                if item.state == .sending, let size = item.size, size > 0 {
                    ProgressView(value: Double(item.sent), total: Double(size))
                        .accessibilityIdentifier("outbox-progress")
                }
                HStack(spacing: 16) {
                    if item.state == .done, Self.route(item) != nil {
                        Button("打开") { open(item) }
                            .accessibilityIdentifier("outbox-open")
                    }
                    if item.unread, item.state != .sending {
                        Button("打开文章", action: read)
                            .accessibilityIdentifier("outbox-read")
                    } else if item.state == .failed || item.state == .refused {
                        Button("再试一次", action: retry)
                            .accessibilityIdentifier("outbox-retry")
                    }
                }
                .font(.footnote)
                .buttonStyle(.borderless)
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("outbox-row")
    }

    @ViewBuilder
    private var state: some View {
        switch item.state {
        case .waiting: item.unread ? Text("要在手机上打开这篇文章") : Text("等电脑")
        case .sending:
            if let size = item.size, item.sent > 0 {
                Text("正在发送 \(Self.bytes(item.sent)) / \(Self.bytes(size))")
            } else {
                Text("正在发送")
            }
        case .done: item.added.map(OutboxWords.done) ?? Text("已加入")
        case .refused: Text("没认出：\(item.reason ?? "")")
        case .failed: Text("没发成：\(item.reason ?? "")")
        }
    }

    private var symbol: String {
        switch item.state {
        case .waiting: item.isFile ? "doc" : "link"
        case .sending: "arrow.up.circle"
        case .done: "checkmark.circle.fill"
        case .refused: "questionmark.circle"
        case .failed: "exclamationmark.triangle"
        }
    }

    private var color: Color {
        switch item.state {
        case .waiting, .sending: .secondary
        case .done: Palette.accent
        case .refused, .failed: .orange
        }
    }

    /// Where a done item opens: the paper it became (or the first its article named), else its library.
    static func route(_ item: OutboxItem) -> Route? {
        guard item.state == .done, let added = item.added else { return nil }
        if added.inLibrary { return .paper(library: item.library, paper: added.paper, title: added.title) }
        if let first = added.papers.first(where: \.inLibrary) { return .paper(library: item.library, paper: first.paper, title: first.title) }
        return .library(id: item.library, name: item.libraryName)
    }

    static func bytes(_ count: Int) -> String { ByteCountFormatter.string(fromByteCount: Int64(count), countStyle: .file) }

    static func when(_ date: Date) -> String { date.formatted(.relative(presentation: .named)) }
}

/// The words for what became of an item the computer took.
enum OutboxWords {
    /// One line: 已加入, 已在库里, 存了这篇文章, 认出 N 篇.
    static func done(_ added: Added) -> Text {
        if added.whole, added.papers.isEmpty { return added.outcome == .held ? Text("已在库里") : Text("存了这篇文章") }
        if added.whole { return added.outcome == .held ? Text("文章已在库里，认出 \(added.papers.count) 篇") : Text("存了这篇文章，认出 \(added.papers.count) 篇") }
        if added.fromArticle { return Text("认出 \(added.papers.count) 篇") }
        switch added.kind {
        case .references:
            return Text("认出 \((added.count ?? 0) + (added.held ?? 0)) 篇")
        case .article where !added.papers.isEmpty:
            return Text("认出 \(added.papers.count) 篇")
        case .article:
            return added.outcome == .held ? Text("已在库里") : Text("存了这篇文章")
        case .pdf, nil:
            return added.outcome == .held ? Text("已在库里") : Text("已加入")
        }
    }
}

/// What became of what was sent to the computer, and of its PDF: the add sheet's answer.
struct AddedLines: View {
    let added: Added

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: symbol).foregroundStyle(color).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 6) {
                headline
                ForEach(Array(details.enumerated()), id: \.offset) { _, line in
                    line.font(.footnote).foregroundStyle(.secondary)
                }
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("added")
    }

    private var title: String { added.title.isEmpty ? String(localized: "（无题）") : added.title }

    private var headline: Text {
        switch added.outcome {
        case .added, .held:
            if added.whole {
                let article = added.articleTitle.isEmpty ? title : added.articleTitle
                return added.outcome == .held ? Text("库里已经有这篇文章：\(article)") : Text("存了这篇文章：\(article)")
            }
            if added.fromArticle { return Text("从文章《\(added.articleTitle)》里认出 \(added.papers.count) 篇") }
            switch added.kind {
            case .references:
                return Text("认出 \((added.count ?? 0) + (added.held ?? 0)) 篇")
            case .article where !added.papers.isEmpty:
                return Text("从文章《\(added.articleTitle)》里认出 \(added.papers.count) 篇")
            case .article:
                let article = added.articleTitle.isEmpty ? title : added.articleTitle
                return added.outcome == .held ? Text("库里已经有这篇文章：\(article)") : Text("存了这篇文章：\(article)")
            case .pdf, nil:
                return added.outcome == .held ? Text("库里已经有这篇：\(title)") : Text("已加入：\(title)")
            }
        case .inTrash, .notFound, .failed, .notRecognised:
            return added.reason.isEmpty ? Text("没能添加这篇文献。") : Text(verbatim: added.reason)
        }
    }

    private var details: [Text] {
        guard added.taken else { return [] }
        return lines + (added.tag.isEmpty ? [] : [Text("标签：\(added.tag)")])
    }

    private var lines: [Text] {
        if added.whole, added.papers.isEmpty { return [] }
        if added.whole { return [Text("文中提到的 \(added.papers.count) 篇：")] + paperLines }
        if added.fromArticle { return paperLines }
        switch added.kind {
        case .references:
            return [Text("新加入 \(added.count ?? 0) 篇，库里已有 \(added.held ?? 0) 篇。")]
        case .article where !added.papers.isEmpty:
            return paperLines
        case .article:
            return added.articleSite.isEmpty ? [] : [Text(verbatim: added.articleSite)]
        case .pdf, nil:
            guard added.inLibrary else { return [] }
            switch added.pdf {
            case .saved: return [Text("全文 PDF 也找到了，已附上。")]
            case .absent: return [added.pdfReason.isEmpty ? Text("没有找到开放的全文。") : Text("没有找到开放的全文：\(added.pdfReason)")]
            case .had, nil: return []
            }
        }
    }

    /// Each paper an article named: added, there already, or why not.
    private var paperLines: [Text] {
        added.papers.prefix(5).map { paper in
            let name = paper.title.isEmpty ? String(localized: "（无题）") : paper.title
            return paper.outcome == .held ? Text("库里已有：\(name)") : paper.taken ? Text("已加入：\(name)") : Text(verbatim: paper.reason.isEmpty ? name : paper.reason)
        }
    }

    private var symbol: String {
        switch added.outcome {
        case .added: "checkmark.circle.fill"
        case .held: "books.vertical"
        case .inTrash: "trash"
        case .notFound, .failed, .notRecognised: "exclamationmark.triangle"
        }
    }

    private var color: Color {
        switch added.outcome {
        case .added, .held: Palette.accent
        case .inTrash: .secondary
        case .notFound, .failed, .notRecognised: .orange
        }
    }
}
