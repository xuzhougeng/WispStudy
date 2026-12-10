import SwiftUI

/// 添加文献: a paper named by what the person types or pastes (a DOI, a PMID, an arXiv number, the link of its page or
/// PDF, also inside a longer shared text) added to a library by the computer, which looks its record up and then an
/// open PDF for it (`Peer.add`); then what became of it, said plainly. The answer may take a minute or two; the sheet
/// closed meanwhile, the computer adds it all the same and the library's list is read again when it is done.
struct AddPaperSheet: View {
    let peer: any Peer
    let library: String
    /// The paper is in the library now (added, or there already): the library's list is read again.
    let changed: () -> Void
    /// Goes to the paper added or held; the sheet is closed by the caller.
    let open: (Added) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var phase = Phase.editing
    @FocusState private var focused: Bool

    enum Phase {
        case editing
        case adding
        /// The computer's answer: added, held, or why not.
        case answered(Added)
        /// No answer: the computer refused, or was not reached.
        case failed(PeerError)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("DOI、PMID、arXiv 编号，或文献网页的链接", text: $text, axis: .vertical)
                        .lineLimit(3...6)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .focused($focused)
                        .disabled(adding)
                        .accessibilityIdentifier("add-text")
                    // The system's own paste: what is pasted is the person's to give, so iOS does not ask about it.
                    PasteButton(payloadType: String.self) { strings in
                        guard let pasted = strings.first else { return }
                        Task { @MainActor in text = pasted }
                    }
                    .labelStyle(.titleAndIcon)
                    .buttonBorderShape(.capsule)
                    .disabled(adding)
                } footer: {
                    Text("电脑会联网查题录，再找能免费合法获取的全文 PDF。")
                }
                switch phase {
                case .editing:
                    EmptyView()
                case .adding:
                    Section {
                        HStack(spacing: 10) {
                            ProgressView()
                            Text("电脑正在查题录和全文…").foregroundStyle(.secondary)
                        }
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("adding")
                    }
                case .answered(let added):
                    Section {
                        AddedLines(added: added)
                        if added.inLibrary {
                            Button { open(added) } label: { Label("打开", systemImage: "doc.text") }
                                .accessibilityIdentifier("open-added")
                        } else if added.outcome == .failed {
                            Button("再试一次", action: add)
                        }
                        Button { again() } label: { Label("再添加一篇", systemImage: "plus") }
                            .accessibilityIdentifier("add-another")
                    }
                case .failed(let error):
                    Section {
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange).accessibilityHidden(true)
                            Text(verbatim: error.message).foregroundStyle(.secondary)
                        }
                        .accessibilityIdentifier("add-failed")
                        if error.mayPass {
                            Button("再试一次", action: add)
                        }
                    }
                }
            }
            .navigationTitle(Text("添加文献"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    if case .answered = phase {
                        EmptyView()
                    } else {
                        Button("取消") { dismiss() }
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if case .answered = phase {
                        Button("完成") { dismiss() }
                    } else {
                        Button("添加", action: add)
                            .disabled(adding || text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            .accessibilityIdentifier("add")
                    }
                }
            }
            // Changing the text after an answer is a new paper to add.
            .onChange(of: text) {
                if case .answered = phase { phase = .editing }
                if case .failed = phase { phase = .editing }
            }
        }
        .onAppear { focused = true }
    }

    private var adding: Bool {
        if case .adding = phase { true } else { false }
    }

    private func add() {
        let text = self.text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !adding else { return }
        focused = false
        phase = .adding
        let (peer, library, changed) = (self.peer, self.library, self.changed)
        Task { @MainActor in
            do {
                let added = try await peer.add(library: library, text: text)
                phase = .answered(added)
                if added.inLibrary { changed() }
            } catch let error as PeerError {
                phase = .failed(error)
            } catch is CancellationError {
                phase = .editing
            } catch {
                phase = .failed(PeerError(code: .failed, message: error.localizedDescription))
            }
        }
    }

    private func again() {
        text = ""
        phase = .editing
        focused = true
    }
}

/// What became of a paper the computer was asked to add, and of its PDF.
private struct AddedLines: View {
    let added: Added

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: symbol).foregroundStyle(color).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 6) {
                headline
                if added.inLibrary, let pdf = pdfLine {
                    pdf.font(.footnote).foregroundStyle(.secondary)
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
        case .added: Text("已加入：\(title)")
        case .held: Text("库里已经有这篇：\(title)")
        case .inTrash, .notFound, .failed, .notRecognised:
            added.reason.isEmpty ? Text("没能添加这篇文献。") : Text(verbatim: added.reason)
        }
    }

    private var pdfLine: Text? {
        switch added.pdf {
        case .saved: Text("全文 PDF 也找到了，已附上。")
        case .absent: added.pdfReason.isEmpty ? Text("没有找到开放的全文。") : Text("没有找到开放的全文：\(added.pdfReason)")
        case .had, nil: nil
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
