import SwiftUI

/// 笔记 as the desktop's page lists them (`list_notes`): a paper's own notes, and the marks on its PDFs that say
/// something (a comment, a highlight, an underline), the latest written first. Of one library, of one paper, or of
/// every library on the shelf.
struct NotesView: View {
    let scope: NotesScope
    @Environment(\.peer) private var peer
    @Environment(AppModel.self) private var model
    @State private var load: Load<Notebook.Listed> = .loading
    @State private var kind: Notebook.Kind?
    @State private var query = ""

    init(scope: NotesScope) {
        self.scope = scope
        _kind = State(initialValue: scope.kind)
    }

    var body: some View {
        Loaded(load: load, retry: reload) { listed in
            List {
                Section {
                    Picker(selection: $kind) {
                        Text("全部").tag(Notebook.Kind?.none)
                        ForEach(Notebook.Kind.allCases.filter { $0 != .notes || !listed.marksOnly }, id: \.self) { kind in
                            Text(kind.label).tag(Notebook.Kind?.some(kind))
                        }
                    } label: { Text("类型") }
                    .pickerStyle(.segmented)
                    .listRowInsets(EdgeInsets(top: 8, leading: 12, bottom: 8, trailing: 12))
                    .listRowBackground(Color.clear)
                    .accessibilityIdentifier("note-kinds")
                }
                let shown = listed.notes.filter { kind == nil || $0.kind == kind }
                if shown.isEmpty {
                    ContentUnavailableView(query.isEmpty ? "还没有笔记" : "没有找到", systemImage: "note.text", description: Text(query.isEmpty ? "在电脑上写下的笔记、批注、高亮和下划线会列在这里。" : "换个词试试。"))
                        .listRowBackground(Color.clear)
                } else {
                    Section {
                        ForEach(shown) { note in
                            NavigationLink(value: note.route) {
                                NoteRow(note: note, showsPaper: scope.paper == nil, showsLibrary: scope.library == nil)
                            }
                            .contextMenu { NoteActions(note: note) }
                        }
                    } header: {
                        let total = kind.map { listed.counts[$0] ?? 0 } ?? listed.total
                        if total > shown.count {
                            Text("共 \(total) 条，显示最近 \(shown.count) 条")
                        }
                    } footer: {
                        if listed.marksOnly {
                            Text("电脑上的 Wisp Study 更新后，这里也会列出「我的笔记」。")
                        }
                    }
                }
            }
            .listStyle(.insetGrouped)
            .listSectionSpacing(.compact)
            .contentMargins(.top, 4, for: .scrollContent)
        }
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: Text("笔记、原文、文献题目"))
        .task(id: query) {
            if !query.isEmpty { try? await Task.sleep(for: .milliseconds(300)) }
            guard !Task.isCancelled else { return }
            await reload()
        }
        .refreshable { await reload() }
        .navigationTitle(Text("笔记"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if !scope.title.isEmpty {
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 0) {
                        Text("笔记").font(.headline)
                        Text(verbatim: scope.title).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    private func reload() async {
        // Every library on the shelf when none is named: each is asked apart, as the computer lists them.
        var libraries: [(id: String, name: String)] = []
        if let library = scope.library {
            libraries = [(id: library, name: scope.title)]
        } else {
            libraries = (model.hello?.libraries.array ?? []).map { (id: $0["id"].text, name: $0["name"].text) }
        }
        let fresh = await Load.of {
            try await Notebook.load(peer: peer, libraries: libraries, paper: scope.paper, query: query)
        }
        if case .loading = fresh { return }
        load = fresh
    }
}

/// Whose notes a page of 笔记 lists: a library's (`paper` nil), a paper's, or every library's (`library` nil).
struct NotesScope: Hashable {
    var library: String?
    var paper: String?
    /// The library's name or the paper's title, under the page's title; empty for every library.
    var title: String = ""
    /// The kind chosen when the page opens; every kind when nil.
    var kind: Notebook.Kind?
}

/// The notes of 笔记 as the phone reads them.
enum Notebook {
    enum Kind: String, CaseIterable, Hashable {
        case notes, comments, highlights, underlines

        var label: LocalizedStringKey {
            switch self { case .notes: "我的笔记"; case .comments: "批注"; case .highlights: "高亮"; case .underlines: "下划线" }
        }

        var symbol: String {
            switch self { case .notes: "note.text"; case .comments: "text.bubble"; case .highlights: "highlighter"; case .underlines: "underline" }
        }
    }

    struct Note: Identifiable, Hashable {
        var id: String { "\(library)/\(kind.rawValue)/\(json["id"].text)" }
        let library: String
        let libraryName: String
        let kind: Kind
        let json: JSON

        var paper: String { json["paperId"].text }
        var title: String { json["title"].text }
        var page: Int { json["page"].int ?? 0 }
        var quote: String { json["quote"].text }
        var note: String { json["note"].text }
        var at: String { json["at"].text }

        /// A mark opens its page with what it marked found; a paper's own notes open the paper.
        var route: Route {
            kind == .notes || json["file"].text.isEmpty
                ? .paper(library: library, paper: paper, title: title)
                : .pdf(PDFTarget(library: library, paper: paper, file: json["file"].text, title: title, page: page, quote: quote))
        }

        /// What copying it gives: the words written, and what was marked.
        var copied: String { [quote, note].filter { !$0.isEmpty }.joined(separator: "\n") }
    }

    struct Listed {
        var notes: [Note]
        var total: Int
        var counts: [Kind: Int]
        /// The computer is of a build before `list_notes`: only the marks, read through `list_pdf_annotations`.
        var marksOnly = false
    }

    /// How many each library is asked for.
    static let limit = 200

    @MainActor static func load(peer: any Peer, libraries: [(id: String, name: String)], paper: String?, query: String) async throws -> Listed {
        var all = Listed(notes: [], total: 0, counts: [:])
        for library in libraries {
            let one = try await listed(peer: peer, library: library.id, name: library.name, paper: paper, query: query)
            all.notes += one.notes
            all.total += one.total
            for (kind, n) in one.counts { all.counts[kind, default: 0] += n }
            all.marksOnly = all.marksOnly || one.marksOnly
        }
        // The latest written first, whichever library it is in.
        all.notes.sort { $0.at > $1.at }
        return all
    }

    @MainActor private static func listed(peer: any Peer, library: String, name: String, paper: String?, query: String) async throws -> Listed {
        var args: [String: JSON] = ["library": .string(library), "limit": .number(Double(limit))]
        if let paper { args["paperId"] = .string(paper) }
        if !query.isEmpty { args["query"] = .string(query) }
        do {
            let answer = try await peer.call("list_notes", args).json
            return Listed(notes: notes(answer["notes"].array, library: library, name: name), total: answer["total"].int ?? 0, counts: counts(answer["counts"]))
        } catch let error as PeerError where error.code == .refused {
            // A computer of an earlier build has no `list_notes`: its marks are read as they always were.
            var marks = args
            marks["limit"] = 500
            let answer = try await peer.call("list_pdf_annotations", marks).json
            let made = fromMarks(answer["annotations"].array)
            let found = notes(made, library: library, name: name)
            var counted: [Kind: Int] = [:]
            for note in found { counted[note.kind, default: 0] += 1 }
            return Listed(notes: Array(found.prefix(limit)), total: found.count, counts: counted, marksOnly: true)
        }
    }

    private static func notes(_ listed: [JSON], library: String, name: String) -> [Note] {
        listed.compactMap { json in Kind(rawValue: json["kind"].text).map { Note(library: library, libraryName: name, kind: $0, json: json) } }
    }

    private static func counts(_ json: JSON) -> [Kind: Int] {
        var counts: [Kind: Int] = [:]
        for kind in Kind.allCases { counts[kind] = json[kind.rawValue].int ?? 0 }
        return counts
    }

    /// Marks as `list_notes` lists them, as the desktop's `notebook::Entry::of_mark` reads them: a highlight and an
    /// underline always, a sticky note, a text box or a box only when something is written on it. Paper titles are
    /// not in what `list_pdf_annotations` gives; `titles` names them when they are known.
    static func fromMarks(_ marks: [JSON], titles: [String: String] = [:]) -> [JSON] {
        marks.compactMap { mark in
            let written = !mark["note"].text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            let kind: Kind
            switch mark["kind"].text {
            case "highlight": kind = .highlights
            case "underline": kind = .underlines
            case "note", "text", "box":
                guard written else { return nil }
                kind = .comments
            default: return nil
            }
            let paper = mark["paperId"].text
            return ["kind": .string(kind.rawValue), "mark": mark["kind"], "id": mark["id"], "paperId": .string(paper), "title": .string(titles[paper] ?? ""), "file": mark["resourceId"],
                    "page": mark["page"], "quote": mark["quote"], "note": mark["note"], "color": mark["color"], "at": mark["updatedAt"].isNull ? mark["createdAt"] : mark["updatedAt"]]
        }
    }

    /// A highlight's colour as the desktop paints it (`annotation::COLORS`), for the bar beside its words.
    static func color(_ key: String) -> Color {
        switch key {
        case "green": .green
        case "blue": .blue
        case "pink": .pink
        case "purple": .purple
        case "red": .red
        case "orange": .orange
        case "yellow": .yellow
        default: Palette.accent
        }
    }
}

struct NoteRow: View {
    let note: Notebook.Note
    let showsPaper: Bool
    let showsLibrary: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(systemName: note.kind.symbol)
                    .foregroundStyle(note.kind == .highlights ? Notebook.color(note.json["color"].text) : Palette.accent)
                    .accessibilityHidden(true)
                Text(note.kind.label)
                if note.page > 0 { Text("第 \(note.page) 页") }
                if showsLibrary && !note.libraryName.isEmpty {
                    Text(verbatim: "· \(note.libraryName)").lineLimit(1)
                }
            }
            .font(.footnote)
            .foregroundStyle(.secondary)
            if !note.quote.isEmpty {
                Text(verbatim: note.quote)
                    .font(.callout)
                    .lineLimit(5)
                    .padding(.leading, 8)
                    .overlay(alignment: .leading) {
                        RoundedRectangle(cornerRadius: 1.5)
                            .fill(note.kind == .highlights ? Notebook.color(note.json["color"].text) : Color.secondary.opacity(0.5))
                            .frame(width: 3)
                    }
            }
            if !note.note.isEmpty {
                Text(verbatim: note.note)
                    .font(.callout)
                    .foregroundStyle(note.quote.isEmpty ? .primary : .secondary)
                    .lineLimit(note.kind == .notes ? 8 : 5)
            }
            if showsPaper && !note.title.isEmpty {
                Text(verbatim: note.title)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 3)
    }
}

/// What a long press on a note offers.
private struct NoteActions: View {
    let note: Notebook.Note
    @Environment(Router.self) private var router
    @Environment(\.inList) private var inList

    var body: some View {
        if !note.copied.isEmpty {
            Button { UIPasteboard.general.string = note.copied } label: { Label("复制", systemImage: "doc.on.doc") }
        }
        Button { router.push(.paper(library: note.library, paper: note.paper, title: note.title), fromList: inList) } label: { Label("看这篇文献", systemImage: "doc.text") }
        Button { router.push(.assistant(library: note.library, paper: note.paper, conversation: nil, title: note.title, ask: QuickQuestion.aboutNote(note)), fromList: inList) } label: { Label("就这条问助手", systemImage: "bubble.left.and.text.bubble.right") }
    }
}
