import SwiftUI
import UniformTypeIdentifiers

/// What was shared, as the outbox takes it.
enum Shared: Equatable, Sendable {
    /// A web address or a text: an `add`.
    case text(String)
    /// A file copied out of what the sharing app lent: a `put`.
    case file(URL, name: String)
}

@MainActor
@Observable
final class ShareModel {
    enum Phase: Equatable {
        case loading
        /// No pairing in the app (or no library known yet): nowhere to send it.
        case unpaired
        /// Nothing shared is a link, a text, a PDF or a file of references.
        case unusable
        case ready
        /// Written into the outbox.
        case added
    }

    private(set) var phase = Phase.loading
    private(set) var shared: Shared?
    var library = ""
    /// 整篇收进来 and the tag, as in the app's sheet; the switch starts as it was last left.
    var whole = false
    var tag = ""
    private(set) var problem: String?
    let state: ShareState?
    private weak var context: NSExtensionContext?

    init(context: NSExtensionContext?) {
        self.context = context
        state = OutboxStore.readShare()
    }

    var libraries: [ShareState.Library] { state?.libraries ?? [] }

    /// The chosen library's tags, as the app last heard them from the computer.
    var tags: [String] { state?.tags?[library] ?? [] }

    func load() async {
        guard let state, !state.libraries.isEmpty else { phase = .unpaired; return }
        library = state.libraries.first { $0.id == state.last }?.id ?? state.libraries[0].id
        whole = state.whole ?? false
        let items = context?.inputItems.compactMap { $0 as? NSExtensionItem } ?? []
        shared = await Self.extract(items)
        phase = shared == nil ? .unusable : .ready
    }

    /// Writes the item into the outbox; the sheet closes a moment later.
    func add() {
        guard phase == .ready, let state, let shared, let target = state.libraries.first(where: { $0.id == library }) else { return }
        let store = OutboxStore(room: state.room)
        switch shared {
        case .text(let text):
            store.add(text: text, library: target, keeping: Keeping(whole: whole && KeepingFields.holdsPage(text), tag: tag))
        case .file(let url, let name):
            do {
                try store.add(copying: url, name: name, library: target)
            } catch OutboxStore.Refusal.tooLarge {
                problem = String(localized: "文件太大了：最多 200 MB。")
                return
            } catch OutboxStore.Refusal.empty {
                problem = String(localized: "这个文件是空的。")
                return
            } catch {
                problem = String(localized: "这个文件读不出来。")
                return
            }
        }
        var kept = state
        kept.last = target.id
        if case .text(let text) = shared, KeepingFields.holdsPage(text) { kept.whole = whole }
        OutboxStore.writeShare(kept)
        phase = .added
        Task {
            try? await Task.sleep(for: .seconds(1.2))
            self.done()
        }
    }

    func done() {
        context?.completeRequest(returningItems: [])
    }

    func cancel() {
        context?.cancelRequest(withError: CocoaError(.userCancelled))
    }

    // MARK: what was shared

    /// A file first (a PDF, a file of references), then a web address, then a text.
    static func extract(_ items: [NSExtensionItem]) async -> Shared? {
        let providers = items.flatMap { $0.attachments ?? [] }
        for provider in providers {
            if let file = await file(provider) { return file }
        }
        for provider in providers where provider.hasItemConformingToTypeIdentifier(UTType.url.identifier) {
            guard let url = await loadURL(provider, UTType.url.identifier) else { continue }
            if url.isFileURL {
                if takes(name: url.lastPathComponent), let copy = copied(url, name: url.lastPathComponent) { return .file(copy, name: url.lastPathComponent) }
                continue
            }
            return .text(url.absoluteString)
        }
        for provider in providers where provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier) {
            if let text = await loadText(provider), !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return .text(text) }
        }
        return nil
    }

    /// Whether a file of this name is one the computer reads: a PDF or a file of references.
    nonisolated static func takes(name: String) -> Bool {
        OutboxStore.fileExtensions.contains((name as NSString).pathExtension.lowercased())
    }

    private static func file(_ provider: NSItemProvider) async -> Shared? {
        for type in provider.registeredTypeIdentifiers {
            guard let kind = UTType(type) else { continue }
            let named = kind.preferredFilenameExtension.map { OutboxStore.fileExtensions.contains($0) } ?? false
            guard kind.conforms(to: .pdf) || named || (provider.suggestedName.map(takes(name:)) ?? false) && kind.conforms(to: .data) else { continue }
            if let (url, name) = await loadFile(provider, type, suggested: provider.suggestedName) { return .file(url, name: name) }
        }
        return nil
    }

    private static func loadURL(_ provider: NSItemProvider, _ type: String) async -> URL? {
        await withCheckedContinuation { continuation in
            provider.loadItem(forTypeIdentifier: type, options: nil) { item, _ in
                let url = (item as? URL) ?? (item as? Data).flatMap { URL(dataRepresentation: $0, relativeTo: nil) } ?? (item as? String).flatMap { URL(string: $0) }
                continuation.resume(returning: url)
            }
        }
    }

    private static func loadText(_ provider: NSItemProvider) async -> String? {
        await withCheckedContinuation { continuation in
            provider.loadItem(forTypeIdentifier: UTType.plainText.identifier, options: nil) { item, _ in
                let text = (item as? String) ?? (item as? Data).flatMap { String(data: $0, encoding: .utf8) } ?? (item as? URL)?.absoluteString
                continuation.resume(returning: text)
            }
        }
    }

    /// The file the provider lends for a moment, copied into the extension's own temporary folder under its name.
    private static func loadFile(_ provider: NSItemProvider, _ type: String, suggested: String?) async -> (URL, String)? {
        await withCheckedContinuation { continuation in
            _ = provider.loadFileRepresentation(forTypeIdentifier: type) { url, _ in
                guard let url else { return continuation.resume(returning: nil) }
                var name = url.lastPathComponent
                if let suggested, !suggested.isEmpty {
                    let ext = url.pathExtension
                    name = (suggested as NSString).pathExtension.isEmpty && !ext.isEmpty ? suggested + "." + ext : suggested
                }
                continuation.resume(returning: copied(url, name: name).map { ($0, name) })
            }
        }
    }

    private nonisolated static func copied(_ url: URL, name: String) -> URL? {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let into = folder.appendingPathComponent(OutboxStore.safeName(name))
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try FileManager.default.copyItem(at: url, to: into)
            return into
        } catch {
            return nil
        }
    }
}

/// The small sheet: what was shared, the library it goes to, and 添加.
struct ShareSheet: View {
    @Bindable var model: ShareModel

    var body: some View {
        NavigationStack {
            Form {
                switch model.phase {
                case .loading:
                    Section { ProgressView().frame(maxWidth: .infinity) }
                case .unpaired:
                    Section {
                        Label { Text("先配对") } icon: { Image(systemName: "link.badge.plus") }
                            .font(.headline)
                        Text("在 Wisp Study 里和电脑配对之后，分享来的链接和文件才有地方去：它们会加到电脑上的文献库。")
                            .foregroundStyle(.secondary)
                    }
                case .unusable:
                    Section {
                        Text("这里收网页链接、文字、PDF 和参考文献文件（RIS、EndNote、BibTeX、NBIB、Web of Science），这次分享的不是这些。")
                            .foregroundStyle(.secondary)
                    }
                case .ready, .added:
                    if let shared = model.shared {
                        Section { SharedRow(shared: shared) }
                    }
                    Section {
                        Picker("文献库", selection: $model.library) {
                            ForEach(model.libraries, id: \.id) { library in
                                Text(verbatim: library.name).tag(library.id)
                            }
                        }
                        .disabled(model.phase == .added)
                    } footer: {
                        if let problem = model.problem {
                            Text(verbatim: problem).foregroundStyle(.orange)
                        } else if model.phase == .added {
                            Label { Text("已存进待发箱，打开 Wisp Study 时发到电脑") } icon: { Image(systemName: "checkmark.circle.fill") }
                        } else {
                            Text("打开 Wisp Study 时发到电脑")
                        }
                    }
                    if case .text(let text) = model.shared {
                        KeepingFields(whole: $model.whole, tag: $model.tag, tags: model.tags, page: KeepingFields.holdsPage(text))
                            .disabled(model.phase == .added)
                    }
                }
            }
            .navigationTitle(Text("添加到 Wisp Study"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    if model.phase != .added { Button("取消") { model.cancel() } }
                }
                ToolbarItem(placement: .confirmationAction) {
                    switch model.phase {
                    case .ready: Button("添加") { model.add() }.disabled(model.library.isEmpty)
                    case .added: Button("完成") { model.done() }
                    default: Button("好") { model.cancel() }
                    }
                }
            }
        }
    }
}

private struct SharedRow: View {
    let shared: Shared

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Image(systemName: symbol).foregroundStyle(.tint).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                switch shared {
                case .text(let text):
                    if let url = URL(string: text), let host = url.host(), url.scheme?.hasPrefix("http") == true {
                        Text(verbatim: host).font(.subheadline.weight(.medium))
                        Text(verbatim: text).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                    } else {
                        Text(verbatim: text).lineLimit(6)
                    }
                case .file(let url, let name):
                    Text(verbatim: name).lineLimit(3)
                    if let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize {
                        Text(verbatim: ByteCountFormatter.string(fromByteCount: Int64(size), countStyle: .file)).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
        }
    }

    private var symbol: String {
        switch shared {
        case .text(let text): URL(string: text)?.scheme?.hasPrefix("http") == true ? "link" : "text.alignleft"
        case .file: "doc"
        }
    }
}
