import SwiftUI

/// The questions a long press offers to ask at once, each sent to the computer's assistant as it reads here.
struct QuickQuestion: Identifiable {
    let label: LocalizedStringResource
    let symbol: String
    let question: LocalizedStringResource
    var id: String { symbol }

    /// About one paper: the assistant reads its full text.
    static let paper: [QuickQuestion] = [
        QuickQuestion(label: "总结要点", symbol: "list.bullet.rectangle", question: "用几段话总结这篇文献：研究问题、方法、主要发现和局限。"),
        QuickQuestion(label: "方法和数据", symbol: "flask", question: "这篇文献用了哪些方法、材料和数据？关键的实验设计是什么？"),
        QuickQuestion(label: "结论和证据", symbol: "checkmark.seal", question: "这篇文献的主要结论是什么？各自由哪些结果支持，证据有多强？"),
        QuickQuestion(label: "和库里的文献比", symbol: "arrow.left.arrow.right", question: "这个文献库里有哪些文献和这篇相关？它们的结论有什么相同和不同？"),
    ]

    /// About a library.
    static let library: [QuickQuestion] = [
        QuickQuestion(label: "这个库讲了什么", symbol: "books.vertical", question: "这个文献库的文献主要研究了哪些问题？按主题归纳一下，每个主题举出代表文献。"),
        QuickQuestion(label: "最近加的文献", symbol: "clock", question: "最近加进这个文献库的文献有哪些？各用一两句话说说讲了什么。"),
        QuickQuestion(label: "还有哪些分歧", symbol: "questionmark.bubble", question: "这个文献库里的文献在哪些问题上结论不一致，或者还没有定论？"),
    ]

    /// A question about one note: what was marked and written, to be explained in its paper.
    static func aboutNote(_ note: Notebook.Note) -> String {
        let page = note.page > 0 ? String(localized: "（第 \(note.page) 页）") : ""
        if !note.quote.isEmpty {
            let mine = note.note.isEmpty ? "" : String(localized: "\n我的笔记：\(note.note)")
            return String(localized: "这篇文献里的这段话\(page)是什么意思？结合上下文讲讲。\n「\(note.quote)」\(mine)")
        }
        return String(localized: "我对这篇文献记了这条笔记\(page)：\n「\(note.note)」\n结合原文看，它说得对吗？还有什么要补充的？")
    }
}

extension View {
    /// A long press on a paper: quick questions, its PDF, its notes and conversations, and copying what names it.
    /// `paper` is a row of `list_papers` (or a record of `get_paper`).
    func paperActions(library: String, paper: JSON) -> some View {
        contextMenu { PaperActions(library: library, paper: paper) }
    }

    /// A long press on a library on the shelf: its papers, notes, history and assistant, and quick questions.
    func libraryActions(library: JSON) -> some View {
        contextMenu { LibraryActions(library: library) }
    }
}

private struct PaperActions: View {
    let library: String
    let paper: JSON
    @Environment(Router.self) private var router
    @Environment(\.inList) private var inList

    var body: some View {
        let id = paper["id"].text
        let title = paper["title"].text
        Menu {
            ForEach(QuickQuestion.paper) { quick in
                Button { ask(String(localized: quick.question)) } label: { Label { Text(quick.label) } icon: { Image(systemName: quick.symbol) } }
            }
            Divider()
            Button { router.push(.assistant(library: library, paper: id, conversation: nil, title: title), fromList: inList) } label: { Label("自己提问…", systemImage: "square.and.pencil") }
        } label: {
            Label("快捷提问", systemImage: "sparkles")
        }
        if paper["fulltext"].text != "missing" {
            Button { Task { await router.openFirstPDF(OpenLink(library: library, paper: id), fromList: inList) } } label: { Label("读 PDF", systemImage: "doc.richtext") }
        }
        Button { router.push(.notes(NotesScope(library: library, paper: id, title: title)), fromList: inList) } label: { Label("笔记", systemImage: "note.text") }
        Button { router.push(.history(library: library, paper: id, title: title), fromList: inList) } label: { Label("历史对话", systemImage: "clock.arrow.circlepath") }
        KeepOfflineButton(library: library, paper: id)
        Divider()
        Button { UIPasteboard.general.string = title } label: { Label("复制题目", systemImage: "doc.on.doc") }
        if !paper["doi"].text.isEmpty {
            Button { UIPasteboard.general.string = paper["doi"].text } label: { Label("复制 DOI", systemImage: "link") }
            if let url = URL(string: "https://doi.org/" + paper["doi"].text) {
                ShareLink(item: url, subject: Text(verbatim: title)) { Label("分享", systemImage: "square.and.arrow.up") }
            }
        }
    }

    private func ask(_ question: String) {
        router.push(.assistant(library: library, paper: paper["id"].text, conversation: nil, title: paper["title"].text, ask: question), fromList: inList)
    }
}

private struct LibraryActions: View {
    let library: JSON
    @Environment(Router.self) private var router
    @Environment(\.inList) private var inList

    var body: some View {
        let (id, name) = (library["id"].text, library["name"].text)
        Menu {
            ForEach(QuickQuestion.library) { quick in
                Button { router.push(.assistant(library: id, paper: nil, conversation: nil, title: name, ask: String(localized: quick.question)), fromList: inList) } label: { Label { Text(quick.label) } icon: { Image(systemName: quick.symbol) } }
            }
            Divider()
            Button { router.push(.assistant(library: id, paper: nil, conversation: nil, title: name), fromList: inList) } label: { Label("自己提问…", systemImage: "square.and.pencil") }
        } label: {
            Label("快捷提问", systemImage: "sparkles")
        }
        Button { router.push(.notes(NotesScope(library: id, paper: nil, title: name)), fromList: inList) } label: { Label("笔记", systemImage: "note.text") }
        Button { router.push(.history(library: id, paper: nil, title: name), fromList: inList) } label: { Label("历史对话", systemImage: "clock.arrow.circlepath") }
        KeepOfflineButton(library: id)
    }
}
