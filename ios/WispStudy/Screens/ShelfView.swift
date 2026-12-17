import SwiftUI

/// The shelf: the computer's libraries, and whether the computer is there; a search over every library's papers at
/// the top, and the ways into 笔记 (and 播客, when there are any) above the libraries.
struct ShelfView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.peer) private var peer
    @State private var settings = false
    @State private var query = ""
    /// The library last opened, which the floating button asks; the first on the shelf when it is gone.
    @AppStorage("lastLibrary") private var lastLibrary = ""
    /// How many podcasts the libraries hold together: 播客 is shown when there is one.
    @State private var podcasts = 0
    @Environment(\.scenePhase) private var phase
    /// The clipboard's `changeCount` when it holds a link to offer (`ClipboardRow`), and the last one offered.
    @State private var clipboard: Int?
    @AppStorage("clipboardOffered") private var clipboardOffered = -1

    var body: some View {
        Loaded(load: model.greeting, retry: model.sayHello) { hello in
            let libraries = hello.libraries.array
            if !query.trimmingCharacters(in: .whitespaces).isEmpty {
                ShelfSearch(libraries: libraries, query: query.trimmingCharacters(in: .whitespaces))
            } else if libraries.isEmpty {
                ContentUnavailableView("电脑上还没有文献库", systemImage: "books.vertical", description: Text("在电脑上的 Wisp Study 里建一个文献库，这里就会出现。"))
            } else {
                List {
                    if !model.notices.recent.isEmpty { JustDone(notices: model.notices) }
                    if !model.outbox.open.isEmpty { OutboxShelfRow(outbox: model.outbox) }
                    ClipboardRow(link: clipboard, offered: $clipboardOffered)
                    Section {
                        NotesShortcuts(podcasts: podcasts)
                            .listRowInsets(EdgeInsets())
                            .listRowBackground(Color.clear)
                    }
                    Section {
                        ForEach(libraries, id: \.self) { library in
                            NavigationLink(value: Route.library(id: library["id"].text, name: library["name"].text)) {
                                LibraryRow(library: library)
                            }
                            .libraryActions(library: library)
                        }
                    } header: {
                        if !peer.isDemo {
                            PresenceBadge(presence: model.presence, name: model.hello?.name ?? model.pairing?.name ?? "")
                                .textCase(nil)
                                .accessibilityIdentifier("presence")
                        }
                    }
                }
                .listStyle(.insetGrouped)
                // The tiles right under the search field, not a section's gap below it.
                .listSectionSpacing(.compact)
                .contentMargins(.top, 4, for: .scrollContent)
            }
        }
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: Text("搜所有文献库的文献"))
        .contentMargins(.bottom, 88, for: .scrollContent)
        .overlay(alignment: .bottomTrailing) {
            if let target = askTarget { AskButton(target: target) }
        }
        .refreshable { await model.sayHello() }
        // Looked at each time the app comes to the front: a link copied in 微信 meanwhile.
        .task(id: phase) {
            guard phase == .active, !model.isDemoMode else { return }
            let found = await ClipboardRow.look(offered: clipboardOffered)
            if !Task.isCancelled { clipboard = found }
        }
        // Every library asked at once whenever the computer said its libraries again.
        .task(id: model.hello) {
            guard let hello = model.hello else { return }
            let counted = await Podcast.count(peer: peer, libraries: hello.libraries.array.map { $0["id"].text })
            if !Task.isCancelled { podcasts = counted }
        }
        .navigationTitle("文献库")
        // The title in the bar beside the gear: a large title would stand on a row of its own under an empty bar.
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                ReadingButton(compact: true)
                Button { settings = true } label: { Image(systemName: "gearshape") }
                    .accessibilityLabel(Text("设置"))
                    .accessibilityIdentifier("settings")
            }
        }
        .sheet(isPresented: $settings) { SettingsView() }
    }
}

struct LibraryRow: View {
    let library: JSON
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        // At the accessibility sizes the count goes under the name rather than squeezing it.
        let head = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline))
        VStack(alignment: .leading, spacing: 4) {
            head {
                Text(verbatim: library["name"].text)
                    .font(.headline)
                if !typeSize.isAccessibilitySize { Spacer(minLength: 8) }
                if let papers = library["papers"].int {
                    Text("\(papers) 篇")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .monospacedDigit()
                }
            }
            if !library["topic"].text.isEmpty {
                Text(verbatim: library["topic"].text)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .lineLimit(typeSize.isAccessibilitySize ? 5 : 2)
            }
        }
        .padding(.vertical, 4)
    }
}

extension ShelfView {
    /// Whom the floating button asks from the shelf: the library last opened, else the first.
    fileprivate var askTarget: AskTarget? {
        let libraries = model.hello?.libraries.array ?? []
        guard let library = libraries.first(where: { $0["id"].text == lastLibrary }) ?? libraries.first else { return nil }
        return AskTarget(library: library["id"].text, title: library["name"].text)
    }
}

/// 电脑上刚做完: what the computer told of by itself and was not opened yet, each opening where it leads (接力). Put
/// away by a swipe, or all at once; under it, once, the way to let these come to the lock screen too.
private struct JustDone: View {
    let notices: Notices

    var body: some View {
        Section {
            ForEach(notices.recent.prefix(5)) { notice in
                Button { notices.open(notice) } label: { NoticeRow(notice: notice) }
                    .buttonStyle(.plain)
                    .swipeActions { Button("收起") { notices.put(away: notice) }.tint(.gray) }
            }
        } header: {
            HStack {
                Text("电脑上刚做完")
                Spacer()
                Button("全部收起") { notices.clear() }
                    .font(.footnote)
                    .textCase(nil)
                    .accessibilityIdentifier("notices-clear")
            }
        } footer: {
            if notices.allowed == .notDetermined {
                Button("电脑上做完事时，在锁屏上也提醒我") { Task { await notices.ask() } }
                    .font(.footnote)
                    .accessibilityIdentifier("notices-allow")
            }
        }
        .task { await notices.lookAllowed() }
        .accessibilityIdentifier("just-done")
    }
}

private struct NoticeRow: View {
    let notice: Notice

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: symbol)
                .foregroundStyle(notice.error ? Color.red : notice.what == .waits ? Color.orange : Palette.accent)
                .frame(width: 22)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: notice.said)
                    .font(.subheadline)
                    .foregroundStyle(.primary)
                    .lineLimit(3)
                    .multilineTextAlignment(.leading)
                Text(verbatim: "\(notice.libraryName) · \(notice.at.shownAgo)")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 0)
            Image(systemName: "chevron.forward")
                .font(.caption.weight(.semibold))
                .foregroundStyle(.tertiary)
                .accessibilityHidden(true)
        }
        .padding(.vertical, 2)
        .contentShape(Rectangle())
    }

    private var symbol: String {
        if notice.error { return "exclamationmark.circle" }
        switch notice.what {
        case .answer: return "text.bubble"
        case .run: return "checkmark.circle"
        case .waits: return "hand.raised"
        }
    }
}

/// The ways into 笔记 the shelf keeps at hand: every library's notes, or those of one kind; under them 播客, every
/// library's, when there are any.
private struct NotesShortcuts: View {
    let podcasts: Int
    @Environment(Router.self) private var router
    @Environment(AppModel.self) private var model
    @Environment(\.inList) private var inList
    private let columns = [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)]

    var body: some View {
        VStack(spacing: 10) {
            LazyVGrid(columns: columns, spacing: 10) {
                tile(nil, label: "全部笔记", symbol: "tray.full")
                ForEach([Notebook.Kind.notes, .highlights, .comments], id: \.self) { kind in
                    tile(kind, label: kind.label, symbol: kind.symbol)
                }
            }
            .accessibilityIdentifier("notes-shortcuts")
            if podcasts > 0 {
                let playing = model.player.playing
                tile(.podcasts(library: nil, title: ""), label: "播客", symbol: "headphones") {
                    if playing {
                        Image(systemName: "waveform")
                            .symbolEffect(.variableColor.iterative, isActive: true)
                            .foregroundStyle(Palette.accent)
                            .accessibilityLabel(Text("正在播放"))
                    }
                    Text(verbatim: "\(podcasts)")
                        .font(.subheadline.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                .accessibilityIdentifier("podcasts-shortcut")
            }
        }
    }

    private func tile(_ kind: Notebook.Kind?, label: LocalizedStringKey, symbol: String) -> some View {
        tile(.notes(NotesScope(library: nil, paper: nil, kind: kind)), label: label, symbol: symbol) { EmptyView() }
    }

    private func tile(_ route: Route, label: LocalizedStringKey, symbol: String, @ViewBuilder trailing: () -> some View) -> some View {
        // A button rather than a link: in a list a link draws its chevron beside each tile.
        Button { router.push(route, fromList: inList) } label: {
            HStack(spacing: 10) {
                Image(systemName: symbol)
                    .font(.body.weight(.medium))
                    .foregroundStyle(Palette.accent)
                    .frame(width: 24)
                    .accessibilityHidden(true)
                Text(label)
                    .font(.subheadline.weight(.medium))
                    .foregroundStyle(.primary)
                    .lineLimit(2)
                    .multilineTextAlignment(.leading)
                Spacer(minLength: 0)
                trailing()
            }
            .padding(.horizontal, 12).padding(.vertical, 12)
            .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Color(uiColor: .secondarySystemGroupedBackground)))
        }
        .buttonStyle(.plain)
    }
}

/// The shelf searched: every library's papers that say the words, each library a section of its own.
private struct ShelfSearch: View {
    let libraries: [JSON]
    let query: String
    @Environment(\.peer) private var peer
    @State private var load: Load<[Found]> = .loading

    struct Found: Identifiable, Sendable {
        let id: String
        let name: String
        let papers: [JSON]
        let total: Int
    }

    /// How many papers each library shows.
    static let each = 20

    var body: some View {
        Loaded(load: load, retry: reload) { found in
            let hits = found.filter { !$0.papers.isEmpty }
            if hits.isEmpty {
                ContentUnavailableView.search(text: query)
            } else {
                List {
                    ForEach(hits) { library in
                        Section {
                            ForEach(library.papers, id: \.self) { paper in
                                RouteLink(Route.paper(library: library.id, paper: paper["id"].text, title: paper["title"].text)) {
                                    PaperRow(paper: paper)
                                }
                                .paperActions(library: library.id, paper: paper)
                            }
                        } header: {
                            Text(verbatim: library.name)
                        } footer: {
                            if library.total > library.papers.count {
                                Text("「\(library.name)」里共有 \(library.total) 篇，在文献库里搜看全部。")
                            }
                        }
                    }
                }
                .listStyle(.insetGrouped)
            }
        }
        .task(id: query) {
            load = .loading
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled else { return }
            await reload()
        }
    }

    private func reload() async {
        let asked = libraries.map { (id: $0["id"].text, name: $0["name"].text) }
        let (peer, query, each) = (self.peer, self.query, Self.each)
        let fresh = await Load.of {
            // Each library is asked at once; one that fails is left out unless every one did.
            var found: [Found] = []
            var failure: Error?
            await withTaskGroup(of: Result<Found, Error>.self) { group in
                for library in asked {
                    group.addTask {
                        do {
                            let answer = try await peer.call("list_papers", ["library": .string(library.id), "query": .string(query), "limit": .number(Double(each))]).json
                            return .success(Found(id: library.id, name: library.name, papers: answer["papers"].array, total: answer["total"].int ?? 0))
                        } catch {
                            return .failure(error)
                        }
                    }
                }
                for await result in group {
                    switch result {
                    case .success(let one): found.append(one)
                    case .failure(let error): failure = failure ?? error
                    }
                }
            }
            if found.isEmpty, let failure { throw failure }
            // In the shelf's order.
            return asked.compactMap { library in found.first { $0.id == library.id } }
        }
        if case .loading = fresh { return }
        load = fresh
    }
}

/// 「待发 N 项」: on the shelf while anything in the outbox waits or is not done, opening 待发箱.
private struct OutboxShelfRow: View {
    let outbox: Outbox

    var body: some View {
        let open = outbox.open
        Section {
            NavigationLink(value: Route.outbox) {
                HStack(spacing: 12) {
                    Image(systemName: open.contains { $0.state == .sending } ? "arrow.up.circle" : "tray.and.arrow.up")
                        .foregroundStyle(Palette.accent)
                        .frame(width: 22)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("待发 \(open.count) 项")
                            .font(.subheadline.weight(.medium))
                        if let line = line(open) {
                            line.font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        }
                    }
                }
            }
            .accessibilityIdentifier("outbox-shelf")
        }
    }

    private func line(_ open: [OutboxItem]) -> Text? {
        if open.contains(where: { $0.state == .sending }) { return Text("正在发给电脑…") }
        if open.contains(where: \.unread) { return Text("有公众号文章要在手机上打开") }
        if open.contains(where: { $0.state == .failed || $0.state == .refused }) { return Text("有没发成的，点开看看") }
        return Text("电脑在时自动发过去")
    }
}

/// 「剪贴板里有一个链接」: when the clipboard holds an address not offered before, told by its pattern without reading it;
/// it is read only through the system's paste button, which opens the add sheet with it. Not offered again for the same
/// copy (`changeCount`), added or put away. The clipboard is looked at by the shelf (`look`), not by this row: a row with
/// nothing to show is no view, and a `.task` on it never runs.
private struct ClipboardRow: View {
    @Environment(AppModel.self) private var model
    /// The clipboard's `changeCount` when it holds a link to offer; nil when there is none.
    let link: Int?
    @Binding var offered: Int

    var body: some View {
        if let link, link != offered {
            Section {
                HStack(spacing: 12) {
                    Image(systemName: "doc.on.clipboard")
                        .foregroundStyle(Palette.accent)
                        .frame(width: 22)
                        .accessibilityHidden(true)
                    Text("剪贴板里有一个链接")
                        .font(.subheadline)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    PasteButton(supportedContentTypes: Pasted.types) { providers in
                        Pasted.text(providers) { text in
                            offered = link
                            model.incoming = Incoming(text: text)
                        }
                    }
                    .labelStyle(.titleOnly)
                    .buttonBorderShape(.capsule)
                    .accessibilityIdentifier("clipboard-paste")
                    Button { offered = link } label: { Image(systemName: "xmark").foregroundStyle(.secondary) }
                        .buttonStyle(.borderless)
                        .accessibilityLabel(Text("不用了"))
                }
            }
            .accessibilityIdentifier("clipboard-row")
        }
    }

    /// The clipboard's `changeCount` when it holds a web address not offered before.
    static func look(offered: Int) async -> Int? {
        let board = UIPasteboard.general
        let count = board.changeCount
        guard count != offered, board.hasURLs || board.hasStrings else { return nil }
        // There is no pattern for a DOI: a bare one is pasted in the add sheet.
        let found = (try? await board.detectedPatterns(for: [\UIPasteboard.DetectedValues.probableWebURL]))?.contains(\UIPasteboard.DetectedValues.probableWebURL) ?? false
        return found ? count : nil
    }
}
