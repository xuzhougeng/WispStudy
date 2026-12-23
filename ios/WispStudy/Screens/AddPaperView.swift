import SwiftUI
import UniformTypeIdentifiers

/// 添加文献: a paper named by what the person types or pastes (a DOI, a PMID, an arXiv number, the link of its page or
/// PDF, an article that names papers), or a file (a PDF, a file of references), added to a library of the computer.
/// Everything goes through the outbox (`Outbox`): with the computer there, the sheet follows the item to its answer;
/// with it away, the item waits on the phone and the sheet says so and closes. Leaving the sheet early loses nothing.
/// The demo adds nothing and says so, as before.
struct AddPaperSheet: View {
    let peer: any Peer
    /// The library added to; nil: chosen in the sheet (from the shelf, a file opened in the app, the clipboard).
    let library: ShareState.Library?
    var initialText = ""
    /// A file handed over from outside (the app's Inbox, which the sheet empties when it is done with it).
    var initialFile: URL? = nil
    /// The library's list changed (something was added or was there).
    let changed: (String) -> Void
    /// Goes to the paper (or library) an item became; the sheet is closed by the caller.
    let open: (Route) -> Void
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var text = ""
    @State private var file: URL?
    @State private var chosen = ""
    @State private var phase = Phase.editing
    @State private var picking = false
    @State private var problem: String?
    /// 整篇收进来 and the tag (`Keeping`); the switch starts as it was last left.
    @State private var whole = false
    @State private var tag = ""
    /// The chosen library's tags, as the computer said them (or as kept for the extension).
    @State private var tags: [String] = []
    /// 收这一页: the address open in the app's web view, and the last page kept there.
    @State private var opened: OpenedPage?
    @State private var lastKept: String?
    @FocusState private var focused: Bool

    struct OpenedPage: Identifiable {
        let url: URL
        var id: String { url.absoluteString }
    }

    enum Phase: Equatable {
        case editing
        /// The demo's way: the computer asked directly.
        case asking
        case answered(Added)
        case failed(PeerError)
        /// A 公众号 article being read in the web view, for the outbox item of this id.
        case reading(String)
        /// Following an outbox item; `sent`: it was being sent at some point.
        case following(String, sent: Bool)
        /// The computer is away: kept on the phone, the sheet closes.
        case kept
    }

    /// The kinds of file the sheet takes: PDFs and files of references.
    static let fileTypes: [UTType] = [.pdf, .xml] + ["ris", "enw", "nbib", "bib", "ciw"].compactMap { UTType(filenameExtension: $0) }

    var body: some View {
        NavigationStack {
            Form {
                librarySection
                inputSection
                if editable, file == nil, !peer.isDemo, KeepingFields.holdsPage(text), let url = PageAddress.first(in: text) {
                    Section {
                        Button { focused = false; lastKept = nil; opened = OpenedPage(url: url) } label: { Label("在这里打开，收眼前这一页", systemImage: "doc.viewfinder") }
                            .disabled(!ready)
                            .accessibilityIdentifier("open-page")
                    } footer: {
                        Text("靠脚本显示的网页、点开的弹窗，电脑自己读不到：在这里打开，看到要收的内容后点「收这一页」。")
                    }
                }
                if file == nil, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    KeepingFields(whole: $whole, tag: $tag, tags: tags, page: KeepingFields.holdsPage(text))
                        .disabled(!editable)
                }
                progress
            }
            .fullScreenCover(item: $opened, onDismiss: followKept) { page in
                PageKeeper(url: page.url, keep: keepPage)
            }
            .navigationTitle(Text("添加文献"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    if !finished { Button(following ? "关闭" : "取消") { close() } }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if finished {
                        Button("完成") { close() }
                    } else if editable {
                        Button("添加", action: add)
                            .disabled(!ready)
                            .accessibilityIdentifier("add")
                    }
                }
            }
            // Changing the text after an answer is a new paper to add.
            .onChange(of: text) {
                switch phase {
                case .answered, .failed: phase = .editing
                default: break
                }
            }
            .onChange(of: model.outbox.items) { follow() }
            .onChange(of: whole) { model.lastWhole = whole }
            .task(id: chosen) { await readTags() }
            .onChange(of: model.presence) { follow() }
            .fileImporter(isPresented: $picking, allowedContentTypes: Self.fileTypes) { result in
                if case .success(let url) = result { take(url) }
            }
        }
        .onAppear {
            text = initialText
            if let initialFile { file = initialFile }
            chosen = library?.id ?? pickedFirst
            whole = model.lastWhole
            if file == nil, initialText.isEmpty { focused = true }
        }
    }

    @ViewBuilder
    private var librarySection: some View {
        if library == nil, model.shareLibraries.count > 1 || !model.shareLibraries.contains(where: { $0.id == chosen }) {
            Section {
                Picker("文献库", selection: $chosen) {
                    ForEach(model.shareLibraries, id: \.id) { library in
                        Text(verbatim: library.name).tag(library.id)
                    }
                }
                .disabled(!editable)
                .accessibilityIdentifier("add-library")
            }
        }
    }

    @ViewBuilder
    private var inputSection: some View {
        Section {
            if let file {
                HStack(spacing: 10) {
                    Image(systemName: "doc").foregroundStyle(Palette.accent).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: file.lastPathComponent).lineLimit(2)
                        if let size = try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize {
                            Text(verbatim: OutboxRow.bytes(size)).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                    Spacer(minLength: 0)
                    if editable {
                        Button { letGoOfFile(); self.file = nil } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary) }
                            .buttonStyle(.borderless)
                            .accessibilityLabel(Text("不用这个文件"))
                    }
                }
                .accessibilityIdentifier("add-file")
                if editable && file.pathExtension.lowercased() == "pdf" {
                    Button("仅加入本机待读") {
                        if model.reading.add(file) { close(); model.reading.show = true }
                        else { problem = model.reading.problem }
                    }
                }
            } else {
                TextField("DOI、PMID、arXiv 编号，或文献、文章的链接", text: $text, axis: .vertical)
                    .lineLimit(3...6)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .focused($focused)
                    .disabled(!editable)
                    .accessibilityIdentifier("add-text")
                HStack {
                    // The system's own paste: what is pasted is the person's to give, so iOS does not ask about it.
                    PasteButton(supportedContentTypes: Pasted.types) { providers in
                        Pasted.text(providers) { text = $0 }
                    }
                    .labelStyle(.titleAndIcon)
                    .buttonBorderShape(.capsule)
                    .disabled(!editable)
                    Spacer()
                    if !peer.isDemo {
                        Button { picking = true } label: { Label("选文件", systemImage: "doc.badge.plus") }
                            .buttonStyle(.borderless)
                            .disabled(!editable)
                            .accessibilityIdentifier("add-pick-file")
                    }
                }
            }
            if let problem {
                Text(verbatim: problem).font(.footnote).foregroundStyle(.orange)
            }
        } footer: {
            if file != nil {
                Text("电脑会读这个文件：PDF 查它的题录再附上，参考文献文件里的每一条都加进去。")
            } else {
                Text("电脑会联网查题录，再找能免费合法获取的全文 PDF；文章（如公众号文章）里提到的文献也会认出来。")
            }
        }
    }

    // MARK: what is shown under the field

    @ViewBuilder
    private var progress: some View {
        switch phase {
        case .editing:
            EmptyView()
        case .asking:
            Section { waitLine(Text("电脑正在查题录和全文…")) }
        case .answered(let added):
            Section {
                AddedLines(added: added)
                answeredButtons(added: added, retry: added.outcome == .failed ? { add() } as (() -> Void)? : nil)
            }
        case .failed(let error):
            Section {
                problemLine(error.message)
                if error.mayPass { Button("再试一次", action: add) }
            }
        case .kept:
            Section {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Image(systemName: "tray.and.arrow.down").foregroundStyle(Palette.accent).accessibilityHidden(true)
                    Text("电脑现在连不上，先存在手机上，电脑在时自动发过去")
                }
                .accessibilityIdentifier("add-kept")
            }
        case .reading(let id):
            if let item = model.outbox.item(id), let url = item.wechat {
                Section {
                    ArticleReaderView(url: url) { article in
                        model.outbox.read(id, article)
                        phase = .following(id, sent: false)
                        model.deliverOutbox()
                        follow()
                    }
                    .frame(height: 420)
                } footer: {
                    Text("公众号文章只能在手机上打开：读到的标题、正文和链接会和链接一起发给电脑。")
                }
            }
        case .following(let id, _):
            if let item = model.outbox.item(id) {
                Section { followed(item) }
            }
        }
    }

    @ViewBuilder
    private func followed(_ item: OutboxItem) -> some View {
        switch item.state {
        case .waiting:
            waitLine(model.presence == .here ? Text("马上发给电脑…") : Text("正在连电脑…"))
        case .sending:
            if item.isFile, let size = item.size {
                VStack(alignment: .leading, spacing: 6) {
                    waitLine(item.sent < size ? Text("正在发送 \(OutboxRow.bytes(item.sent)) / \(OutboxRow.bytes(size))") : Text("电脑正在读这个文件…"))
                    ProgressView(value: Double(min(item.sent, size)), total: Double(size))
                }
            } else {
                waitLine(Text("电脑正在查题录和全文…"))
            }
        case .done:
            if let added = item.added {
                AddedLines(added: added)
                answeredButtons(added: added, retry: nil, item: item)
            }
        case .refused:
            problemLine(item.reason ?? "")
            Button { again() } label: { Label("再添加一篇", systemImage: "plus") }
        case .failed:
            problemLine(item.reason ?? "")
            Button("再试一次") { model.outbox.retry(item.id) }
        }
    }

    private func waitLine(_ line: Text) -> some View {
        HStack(spacing: 10) {
            ProgressView()
            line.foregroundStyle(.secondary)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("adding")
    }

    private func problemLine(_ message: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange).accessibilityHidden(true)
            Text(verbatim: message).foregroundStyle(.secondary)
        }
        .accessibilityIdentifier("add-failed")
    }

    @ViewBuilder
    private func answeredButtons(added: Added, retry: (() -> Void)?, item: OutboxItem? = nil) -> some View {
        if let item, let route = OutboxRow.route(item) {
            Button { open(route) } label: { Label("打开", systemImage: "doc.text") }
                .accessibilityIdentifier("open-added")
        } else if added.inLibrary {
            Button { open(.paper(library: chosen, paper: added.paper, title: added.title)) } label: { Label("打开", systemImage: "doc.text") }
                .accessibilityIdentifier("open-added")
        } else if let retry {
            Button("再试一次", action: retry)
        }
        Button { again() } label: { Label("再添加一篇", systemImage: "plus") }
            .accessibilityIdentifier("add-another")
    }

    // MARK: state

    private var editable: Bool { phase == .editing || isAnsweredOrFailed }

    private var isAnsweredOrFailed: Bool {
        switch phase {
        case .answered, .failed: true
        default: false
        }
    }

    private var following: Bool {
        switch phase {
        case .following, .reading: true
        default: false
        }
    }

    /// Done with: an answer to read, nothing more to wait for.
    private var finished: Bool {
        switch phase {
        case .answered, .kept: return true
        case .following(let id, _):
            guard let item = model.outbox.item(id) else { return false }
            return item.state == .done || item.state == .refused
        default: return false
        }
    }

    private var ready: Bool {
        guard !chosen.isEmpty else { return false }
        return file != nil || !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    private var pickedFirst: String {
        let libraries = model.shareLibraries
        if let last = model.lastAdded, libraries.contains(where: { $0.id == last }) { return last }
        return libraries.first?.id ?? ""
    }

    private var target: ShareState.Library? {
        if let library { return library }
        return model.shareLibraries.first { $0.id == chosen }
    }

    // MARK: actions

    private func add() {
        guard ready, let target else { return }
        focused = false
        problem = nil
        if peer.isDemo { return ask(target) }
        let item: OutboxItem?
        if let file {
            do {
                let scoped = file.startAccessingSecurityScopedResource()
                defer { if scoped { file.stopAccessingSecurityScopedResource() } }
                item = try model.outbox.add(file: file, library: target)
                letGoOfFile()
            } catch let refusal as OutboxStore.Refusal {
                problem = Self.words(refusal)
                return
            } catch {
                problem = Self.words(.unreadable)
                return
            }
        } else {
            item = model.outbox.add(text: text, library: target, keeping: Keeping(whole: whole && KeepingFields.holdsPage(text), tag: tag))
        }
        guard let item else { return }
        model.lastAdded = target.id
        // A 公众号 article is read here first, in the web view; leaving before it is read keeps it in the 待发箱 to read.
        if item.unread { phase = .reading(item.id); return }
        phase = .following(item.id, sent: false)
        model.deliverOutbox()
        follow()
    }

    /// A page kept in the web view: an item of the outbox, sent at once when the computer is there. A sentence when not.
    private func keepPage(_ page: ReadPage) -> String? {
        guard let target else { return Self.words(.unreadable) }
        do {
            let item = try model.outbox.add(page: page, library: target, tag: tag)
            model.lastAdded = target.id
            lastKept = item.id
            model.deliverOutbox()
            return nil
        } catch {
            return Self.words(error as? OutboxStore.Refusal ?? .unreadable)
        }
    }

    /// The web view closed: the sheet follows the last page kept in it.
    private func followKept() {
        guard let lastKept, let item = model.outbox.item(lastKept) else { return }
        phase = .following(lastKept, sent: item.state != .waiting)
        follow()
    }

    /// The chosen library's tags: those kept for it first, then the computer's (`library_status`), kept for the extension.
    private func readTags() async {
        guard !chosen.isEmpty else { tags = []; return }
        tags = OutboxStore.readShare()?.tags?[chosen] ?? []
        guard !peer.isDemo, let status = try? await peer.call("library_status", ["library": .string(chosen)]).json else { return }
        let read = status["tags"].array.map { $0["tag"].text }.filter { !$0.isEmpty }
        guard !Task.isCancelled else { return }
        tags = read
        model.keepTags(read, of: chosen)
    }

    /// The item followed against the presence: kept and closed when the computer cannot be reached.
    private func follow() {
        guard case .following(let id, let sent) = phase else { return }
        guard let item = model.outbox.item(id) else { phase = .editing; return }
        switch item.state {
        case .sending:
            if !sent { phase = .following(id, sent: true) }
        case .waiting:
            let away = model.presence == .away || model.presence == .offline || model.presence == .unpaired
            // Away, or sent and come back unanswered: it waits on the phone.
            if away || sent { keep() } else { model.deliverOutbox() }
        case .done:
            if let added = item.added, added.taken { changed(item.library) }
        case .refused, .failed:
            break
        }
    }

    private func keep() {
        phase = .kept
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(2.2))
            if phase == .kept { dismiss() }
        }
    }

    /// The demo: asked directly, refused with its sentence.
    private func ask(_ target: ShareState.Library) {
        let text = self.text.trimmingCharacters(in: .whitespacesAndNewlines)
        phase = .asking
        let peer = self.peer
        Task { @MainActor in
            do {
                let added = try await peer.add(library: target.id, text: text)
                phase = .answered(added)
                if added.inLibrary { changed(target.id) }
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
        letGoOfFile()
        text = ""
        file = nil
        phase = .editing
        focused = true
    }

    private func close() {
        letGoOfFile()
        dismiss()
    }

    /// A file chosen in the sheet: used where it is (it is copied into the outbox when added).
    private func take(_ url: URL) {
        letGoOfFile()
        file = url
        problem = nil
        if case .answered = phase { phase = .editing }
        if case .failed = phase { phase = .editing }
    }

    /// The system's copy of a file opened in the app (`Documents/Inbox`), let go of once it was copied or not wanted.
    private func letGoOfFile() {
        if let file { ReadingList.releaseInboxCopy(file) }
    }

    static func words(_ refusal: OutboxStore.Refusal) -> String {
        switch refusal {
        case .empty: String(localized: "这个文件是空的。")
        case .tooLarge: String(localized: "文件太大了：最多 200 MB。")
        case .unreadable: String(localized: "这个文件读不出来。")
        }
    }
}
