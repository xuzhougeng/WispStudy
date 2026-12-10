import SwiftUI

/// A paper: what `get_paper` gives (the record, the journal's metrics, abstract, notes, tags, files),
/// its conversations and its marks as a list, and its podcast when it has one.
struct PaperView: View {
    let library: String
    let paper: String
    let title: String
    @Environment(\.peer) private var peer
    @State private var load: Load<Sheet> = .loading

    struct Sheet {
        var record: JSON
        var marks: [JSON]
        var conversations: [JSON]
        var podcast: Podcast?
    }

    var body: some View {
        Loaded(load: load, retry: reload) { sheet in
            let record = sheet.record
            let pdf = record["files"].array.first { $0["format"].text == "pdf" }
            List {
                Section {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(verbatim: record["title"].text)
                            .font(.title3.weight(.semibold))
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityAddTraits(.isHeader)
                        if !record["authors"].text.isEmpty {
                            Text(verbatim: record["authors"].text)
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                        Text(verbatim: source(record))
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                        StatusLine(record: record)
                    }
                    .padding(.vertical, 4)
                    .textSelection(.enabled)
                    if let pdf {
                        NavigationLink(value: Route.pdf(PDFTarget(library: library, paper: paper, file: pdf["id"].text, title: record["title"].text))) {
                            Label { Text("读 PDF") } icon: { Image(systemName: "doc.richtext") }
                        }
                        .accessibilityIdentifier("read-pdf")
                    }
                    if let podcast = sheet.podcast {
                        NavigationLink(value: Route.podcast(podcast)) {
                            Label { Text("播客 · \(podcast.length)") } icon: { Image(systemName: "headphones") }
                        }
                        .accessibilityIdentifier("podcast")
                    }
                }
                if !record["journalMetrics"].isNull {
                    Section("期刊") { Metrics(metrics: record["journalMetrics"]) }
                }
                if !record["abstract"].text.isEmpty {
                    Section("摘要") {
                        Text(verbatim: record["abstract"].text)
                            .font(.callout)
                            .textSelection(.enabled)
                    }
                }
                if !record["notes"].text.isEmpty {
                    Section("笔记") {
                        Text(verbatim: record["notes"].text)
                            .font(.callout)
                            .textSelection(.enabled)
                    }
                }
                let tags = record["tags"].array.map(\.text)
                let fields = record["fields"].object.filter { !$0.value.array.isEmpty }
                if !tags.isEmpty || !fields.isEmpty {
                    Section("标签与词条") {
                        if !tags.isEmpty {
                            Text(verbatim: tags.map { "#\($0)" }.joined(separator: "  "))
                                .font(.callout)
                                .foregroundStyle(Palette.accent)
                        }
                        ForEach(fields.keys.sorted(), id: \.self) { name in
                            LabeledContent { Text(verbatim: fields[name]!.array.map(\.text).joined(separator: "、")) } label: { Text(verbatim: name) }
                        }
                    }
                }
                if !sheet.marks.isEmpty {
                    Section("标注") {
                        ForEach(sheet.marks, id: \.self) { mark in
                            NavigationLink(value: Route.pdf(PDFTarget(library: library, paper: paper, file: mark["resourceId"].text, title: record["title"].text, page: mark["page"].int ?? 0, quote: mark["quote"].text))) {
                                MarkRow(mark: mark)
                            }
                        }
                    }
                }
                if !sheet.conversations.isEmpty {
                    Section {
                        ForEach(sheet.conversations.prefix(5), id: \.self) { conversation in
                            NavigationLink(value: Route.conversation(library: library, id: conversation["id"].text, paper: paper)) {
                                ConversationRow(conversation: conversation)
                            }
                        }
                        if sheet.conversations.count > 5 {
                            NavigationLink(value: Route.history(library: library, paper: paper, title: record["title"].text)) {
                                Text("全部 \(sheet.conversations.count) 次对话")
                            }
                        }
                    } header: {
                        Text("对话")
                    }
                }
                let others = record["files"].array.filter { $0 != pdf }
                if !others.isEmpty {
                    Section("附件") {
                        ForEach(others, id: \.self) { file in
                            if file["format"].text == "pdf" {
                                NavigationLink(value: Route.pdf(PDFTarget(library: library, paper: paper, file: file["id"].text, title: file["title"].text))) { FileRow(file: file) }
                            } else {
                                FileRow(file: file)
                            }
                        }
                    }
                }
            }
            .listStyle(.insetGrouped)
        }
        .refreshable { await reload() }
        .contentMargins(.bottom, 88, for: .scrollContent)
        .overlay(alignment: .bottomTrailing) { AskButton(target: AskTarget(library: library, paper: paper, title: load.value?.record["title"].text ?? title)) }
        .navigationTitle(Text("文献"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                NavigationLink(value: Route.history(library: library, paper: paper, title: title)) {
                    Image(systemName: "clock.arrow.circlepath")
                }
                .accessibilityLabel(Text("这篇文献的历史"))
            }
        }
        .task { await reload() }
    }

    private func source(_ record: JSON) -> String {
        var parts = [record["journal"].text]
        if let year = record["year"].int { parts.append(String(year)) }
        let issue = [record["volume"].text, record["issue"].text.isEmpty ? "" : "(\(record["issue"].text))"].joined()
        parts.append(issue)
        parts.append(record["pages"].text)
        if !record["doi"].text.isEmpty { parts.append("DOI " + record["doi"].text) }
        return parts.filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private func reload() async {
        let fresh = await Load.of {
            async let record = peer.call("get_paper", ["library": .string(library), "id": .string(paper)])
            async let marks = peer.call("list_pdf_annotations", ["library": .string(library), "paperId": .string(paper), "limit": 200])
            async let talks = peer.call("list_note_sources", ["library": .string(library), "paperId": .string(paper)])
            async let podcasts = Podcast.load(peer: peer, libraries: [(id: library, name: "")], paper: paper, limit: 1)
            let full = try await record.json
            // Marks and conversations are extras: the paper is shown without them when they fail.
            let marked = (try? await marks.json["annotations"].array) ?? []
            let talked = (try? await talks.json["conversations"].array) ?? []
            let podcast = (try? await podcasts)?.first
            return Sheet(record: full, marks: marked, conversations: talked, podcast: podcast)
        }
        if case .loading = fresh { return }
        load = fresh
    }
}

/// Reading and screening state, and whether it is starred, as one quiet line.
struct StatusLine: View {
    let record: JSON

    var body: some View {
        // The words run on as one text, so they wrap as a sentence does at large sizes.
        let words = [Labels.reading(record["reading"].text), Labels.screening(record["screening"].text), Labels.publication(record["publicationStatus"].text)]
            .compactMap { $0 }.map { Text($0) }
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            if record["starred"].bool == true {
                Image(systemName: "star.fill").foregroundStyle(.yellow)
                    .accessibilityLabel(Text("收藏"))
            }
            words.dropFirst().reduce(words.first ?? Text(verbatim: "")) { $0 + Text(verbatim: "  ·  ") + $1 }
        }
        .font(.footnote)
        .foregroundStyle(.secondary)
    }
}

/// A journal's metrics as the desktop's 分区 column writes them (`journals::Journal::summary`): the impact
/// factor to one decimal, the JCR quartile and the two Chinese partitions with their categories, a warning.
struct Metrics: View {
    let metrics: JSON

    var body: some View {
        if let impact = metrics["impact"].double {
            LabeledContent { Text(verbatim: String(format: "%.1f", impact)).monospacedDigit() } label: { Text("影响因子") }
        }
        if !metrics["quartile"].text.isEmpty {
            row("JCR", zone: Text(verbatim: metrics["quartile"].text), category: metrics["quartileCategory"].text)
        }
        if let cas = metrics["cas"].int {
            row("中科院", zone: Self.zone(cas, top: metrics["casTop"].bool == true), category: metrics["casCategory"].text)
        }
        if let xr = metrics["xr"].int {
            row("新锐", zone: Self.zone(xr, top: metrics["xrTop"].bool == true), category: metrics["xrCategory"].text)
        }
        if !metrics["warning"].text.isEmpty {
            LabeledContent { Text(verbatim: metrics["warning"].text).foregroundStyle(.orange) } label: { Text("预警") }
        }
    }

    private func row(_ label: LocalizedStringKey, zone: Text, category: String) -> some View {
        LabeledContent {
            VStack(alignment: .trailing, spacing: 2) {
                zone
                if !category.isEmpty { Text(verbatim: category).font(.caption).foregroundStyle(.secondary) }
            }
        } label: { Text(label) }
    }

    static func zone(_ number: Int, top: Bool) -> Text {
        top ? Text("\(number) 区 Top") : Text("\(number) 区")
    }
}

struct MarkRow: View {
    let mark: JSON

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Image(systemName: Labels.markSymbol(mark["kind"].text))
                    .foregroundStyle(Palette.accent)
                    .accessibilityHidden(true)
                Text(Labels.mark(mark["kind"].text))
                Text("第 \(mark["page"].int ?? 0) 页")
            }
            .font(.footnote)
            .foregroundStyle(.secondary)
            if !mark["quote"].text.isEmpty {
                Text(verbatim: mark["quote"].text)
                    .font(.callout)
                    .lineLimit(4)
            }
            if !mark["note"].text.isEmpty {
                Text(verbatim: mark["note"].text)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .lineLimit(4)
            }
        }
        .padding(.vertical, 2)
    }
}

struct FileRow: View {
    let file: JSON

    var body: some View {
        HStack {
            Image(systemName: file["format"].text == "pdf" ? "doc.richtext" : "doc")
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            Text(verbatim: file["title"].text)
                .lineLimit(1)
            Spacer()
            if let size = file["sizeBytes"].int {
                Text(verbatim: ByteCountFormatter.string(fromByteCount: Int64(size), countStyle: .file))
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
    }
}
