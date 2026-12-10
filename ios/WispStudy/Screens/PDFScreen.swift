import PDFKit
import SwiftUI

/// A paper's PDF: fetched in parts with progress, kept in Caches, opened at a page and with the
/// quotation of a citation found and shown, else at the page it was left at. Its bar searches it and
/// shows its outline; a selection is copied or translated by the system's own menu.
struct PDFScreen: View {
    let target: PDFTarget
    @Environment(\.peer) private var peer
    @State private var state: Fetch = .starting
    @State private var foundQuote: Bool?
    @State private var page = 0
    @State private var pages = 0
    @State private var reader = PDFReader()
    @State private var outlineShown = false
    @State private var asking = PDFAsk()
    @State private var said: String?
    @State private var tooOld = false
    @Environment(Router.self) private var router
    @Environment(AppModel.self) private var model

    enum Fetch {
        case starting
        case fetching(held: Int, total: Int)
        /// The file, and its id (a citation without one is given the paper's first PDF).
        case ready(URL, file: String)
        case failed(PeerError)
    }

    private var places: PDFPlaces { PDFPlaces() }

    var body: some View {
        Group {
            switch state {
            case .starting:
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            case .fetching(let held, let total):
                VStack(spacing: 12) {
                    ProgressView(value: Double(held), total: Double(max(total, 1)))
                        .frame(maxWidth: 260)
                    Text(verbatim: "\(ByteCountFormatter.string(fromByteCount: Int64(held), countStyle: .file)) / \(ByteCountFormatter.string(fromByteCount: Int64(total), countStyle: .file))")
                        .font(.footnote.monospacedDigit())
                        .foregroundStyle(.secondary)
                    Text("正在从电脑取这个 PDF")
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .accessibilityElement(children: .combine)
            case .ready(let url, let file):
                // A citation opens at its page; anything else where the PDF was left.
                // Page 1 is where it opens anyway, at the top with its margin.
                let left = target.page > 0 ? 0 : places.page(library: target.library, paper: target.paper, file: file, demo: peer.isDemo) ?? 0
                VStack(spacing: 0) {
                    PDFKitView(url: url, page: target.page > 0 ? target.page : (left > 1 ? left : 0), quote: target.page > 0 ? target.quote : "", reader: reader, asking: asking, found: $foundQuote, current: $page, count: $pages)
                        // Under the home indicator, not under the keyboard or the search: a match is placed in the part seen.
                        .ignoresSafeArea(.container, edges: .bottom)
                        .accessibilityIdentifier("pdf")
                        .overlay { if asking.boxing { BoxOverlay(done: { cut($0, file: file) }, cancel: { asking.boxing = false }) } }
                        .onChange(of: page) { _, page in
                            places.keep(page, library: target.library, paper: target.paper, file: file, demo: peer.isDemo)
                        }
                        .onAppear { readyToAsk(file: file) }
                        .task(id: file) { await readTranslation(file: file) }
                    if reader.searching { PDFSearchBar(reader: reader) }
                }
            case .failed(let error):
                FailedView(error: error) { await fetch() }
            }
        }
        .overlay(alignment: .bottom) {
            if let said {
                Text(verbatim: said)
                    .font(.footnote)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 14).padding(.vertical, 8)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .padding(.horizontal, 24).padding(.bottom, 24)
                    .transition(.opacity)
                    .accessibilityIdentifier("pdf-said")
                    .task(id: said) {
                        try? await Task.sleep(for: .seconds(5))
                        withAnimation { self.said = nil }
                    }
            } else if foundQuote == false {
                Text("这一页上没找到引用的原句")
                    .font(.footnote)
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .background(.regularMaterial, in: Capsule())
                    .padding(.bottom, 24)
                    .transition(.opacity)
                    .task {
                        try? await Task.sleep(for: .seconds(4))
                        withAnimation { foundQuote = nil }
                    }
            }
        }
        .navigationTitle(pages > 0 ? Text("第 \(page) / \(pages) 页") : Text("PDF"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if case .ready = state {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    if !reader.outline.isEmpty {
                        Button { outlineShown = true } label: { Image(systemName: "list.bullet.indent") }
                            .accessibilityLabel(Text("目录"))
                            .accessibilityIdentifier("pdf-outline")
                    }
                    Button { if reader.searching { reader.end() } else { reader.searching = true } } label: { Image(systemName: "magnifyingglass") }
                        .accessibilityLabel(Text("在 PDF 里找"))
                        .accessibilityIdentifier("pdf-find")
                    askButtons
                }
            }
        }
        .sheet(isPresented: $outlineShown) { OutlineSheet(reader: reader) }
        .alert("电脑上的 Wisp Study 需要更新", isPresented: $tooOld) {
            Button("好", role: .cancel) {}
        } message: {
            Text("把电脑上的 Wisp Study 更新到最新版本，才收得到引用的原文和框出的图。")
        }
        .task { await fetch() }
    }

    /// 框一块问 and 对照译文, one entry of the bar so the page's number keeps its room on a phone: the box always (the
    /// computer may be older, which is said when it is chosen), the translation once the computer answered whether it
    /// has one. The entry is lit while either is on.
    private var askButtons: some View {
        Menu {
            Button { startBox() } label: { Label("框一块问", systemImage: "viewfinder") }
                .accessibilityIdentifier("pdf-box")
            if case .unknown = asking.translated {} else {
                Toggle(isOn: Binding(get: { asking.facing }, set: { _ in toggleFacing() })) { Label("对照译文", systemImage: "translate") }
                    .accessibilityIdentifier("pdf-facing")
            }
        } label: {
            Image(systemName: "sparkles").lit(asking.facing || asking.boxing)
        }
        .accessibilityLabel(Text("问助手和看译文"))
        .accessibilityIdentifier("pdf-ask")
    }

    /// What the selection's 引用给助手 does. Set each time the reader is shown: coming back from the conversation a
    /// quote opened may find the screen made anew.
    private func readyToAsk(file: String) {
        asking.quoted = { selection in
            guard let passage = PDFAsk.passage(of: selection, file: file) else { return }
            put(.passage(passage))
        }
    }

    /// Whether the computer has this PDF's translation (the desktop's 对照译文). A computer of an earlier build refuses
    /// the tool, and nothing is offered.
    private func readTranslation(file: String) async {
        guard let answer = try? await peer.call("read_pdf_translation", ["library": .string(target.library), "paperId": .string(target.paper), "fileId": .string(file)]) else { return }
        let translation = PDFTranslation(answer.json)
        asking.translated = translation.passages.isEmpty ? .none : .some(translation)
    }

    private func toggleFacing() {
        switch asking.translated {
        case .unknown: return
        case .none:
            said = String(localized: "电脑上还没有这篇的译文。在电脑上打开这篇的 PDF，点工具栏的「译文」翻好后，这里就能对照着看。")
        case .some(let translation):
            asking.setFacing(!asking.facing, in: reader.view)
            if asking.facing, translation.translated < translation.paragraphs {
                said = String(localized: "电脑上已译 \(translation.translated) / \(translation.paragraphs) 段，其余还是原文。")
            }
        }
    }

    private func startBox() {
        if asking.boxing { asking.boxing = false; return }
        guard ready() else { return }
        reader.view?.clearSelection()
        asking.boxing = true
    }

    /// Whether the computer can be sent a passage or a picture now: one of an earlier build is said to need updating.
    private func ready() -> Bool {
        if model.takes != nil { return true }
        if model.hello == nil { said = String(localized: "电脑还没有回话，稍后再试。") } else { tooOld = true }
        return false
    }

    /// The box drawn over the pages (in the view's points) cut out of the page under its middle.
    private func cut(_ rect: CGRect, file: String) {
        asking.boxing = false
        guard let view = reader.view, let takes = model.takes, let page = view.page(for: CGPoint(x: rect.midX, y: rect.midY), nearest: true) else { return }
        let held = model.quoting.chips(library: target.library, paper: target.paper).cuts.reduce(0) { $0 + $1.data.count }
        guard let cut = PDFCutter.cut(page, region: view.convert(rect, to: page), budget: max(takes.pictureBytes - held, 0)) else {
            said = String(localized: "这个框太小了，或者图太大了：再框一次。")
            return
        }
        put(.cut(cut))
    }

    /// A passage or a piece put at the paper's box, and the paper's conversation shown.
    private func put(_ kind: Quoting.Chip.Kind) {
        guard ready(), let takes = model.takes else { return }
        if let why = model.quoting.add(kind, library: target.library, paper: target.paper, takes: takes) { said = why; return }
        openPaperTalk(router, library: target.library, paper: target.paper, title: target.title)
    }

    private func fetch() async {
        do {
            var file = target.file
            if file.isEmpty {
                // A citation without a file: the paper's first PDF.
                let record = try await peer.call("get_paper", ["library": .string(target.library), "id": .string(target.paper)]).json
                guard let pdf = record["files"].array.first(where: { $0["format"].text == "pdf" }) else {
                    state = .failed(PeerError(code: .notFound, message: String(localized: "这篇文献没有 PDF。")))
                    return
                }
                file = pdf["id"].text
            }
            state = .fetching(held: 0, total: 0)
            let url = try await PDFCache.shared.fetch(file, library: target.library, paper: target.paper, peer: peer) { held, total in
                Task { @MainActor in state = .fetching(held: held, total: total) }
            }
            state = .ready(url, file: file)
        } catch let error as PeerError {
            state = .failed(error)
        } catch is CancellationError {
        } catch {
            state = .failed(PeerError(code: .failed, message: error.localizedDescription))
        }
    }
}

struct PDFKitView: UIViewRepresentable {
    let url: URL
    let page: Int
    let quote: String
    let reader: PDFReader
    let asking: PDFAsk
    @Binding var found: Bool?
    @Binding var current: Int
    @Binding var count: Int

    func makeUIView(context: Context) -> PDFView {
        let view = LaidOutPDFView()
        view.asking = asking
        view.autoScales = true
        view.displayMode = .singlePageContinuous
        view.displayDirection = .vertical
        view.backgroundColor = .secondarySystemBackground
        view.pageShadowsEnabled = true
        NotificationCenter.default.addObserver(context.coordinator, selector: #selector(Coordinator.pageChanged(_:)), name: .PDFViewPageChanged, object: view)
        guard let document = PDFDocument(url: url) else { return view }
        view.document = document
        context.coordinator.view = view
        DispatchQueue.main.async {
            count = document.pageCount
            current = 1
            reader.attach(view)
        }
        guard page > 0, let target = document.page(at: min(page, document.pageCount) - 1) else { return view }
        let selection = quote.isEmpty ? nil : Self.find(quote, on: target, in: document)
        // Where it is, read before the view is given it (once shown, a selection may no longer say).
        let bounds = selection?.bounds(for: target)
        if let selection {
            selection.color = UIColor.systemYellow.withAlphaComponent(0.45)
            view.highlightedSelections = [selection]
        }
        // A view not yet laid out goes nowhere (and lays out at page 1 after): it goes once it has a size.
        view.once = { [page, quote] view in
            if let bounds, bounds.minY.isFinite { view.go(to: Self.destination(of: bounds, on: target, in: view)) } else { view.go(to: target) }
            current = page
            if !quote.isEmpty { found = selection != nil }
        }
        return view
    }

    func updateUIView(_ view: PDFView, context: Context) {
        (view as? LaidOutPDFView)?.asking = asking
    }

    /// Where to stand for a quotation found on a page: its first line a quarter of the way down the part of the
    /// view not under the bars. `go(to: PDFSelection)` puts the selection at the scroll view's top edge, under the
    /// navigation bar (and the demo's banner), so a sentence above a figure ended out of sight.
    static func destination(of selection: PDFSelection, on page: PDFPage, in view: PDFView) -> PDFDestination {
        destination(of: selection.bounds(for: page), on: page, in: view)
    }

    /// The same for a place on a page, in the page's space.
    static func destination(of bounds: CGRect, on page: PDFPage, in view: PDFView) -> PDFDestination {
        let scale = max(view.scaleFactor, 0.01)
        let insets = view.safeAreaInsets
        let visible = max(view.bounds.height - insets.top - insets.bottom, 1)
        // Page space runs upwards: the destination's point is the view's top left, so it stands above the line.
        let above = (insets.top + visible / 4) / scale
        let box = page.bounds(for: view.displayBox)
        let top = min(bounds.maxY + above, box.maxY + insets.top / scale)
        return PDFDestination(page: page, at: CGPoint(x: box.minX, y: top))
    }

    func makeCoordinator() -> Coordinator { Coordinator(current: $current) }

    /// The quotation on its page, read as the page's text runs: across lines, with a word broken at a line's
    /// end by a hyphen joined again, case and diacritics aside. Failing the whole of it, the longest beginning
    /// of it that is there, so a quotation changed at its end is still shown.
    static func find(_ quote: String, on page: PDFPage, in document: PDFDocument) -> PDFSelection? {
        guard let text = page.string, let range = Self.range(of: quote, in: text) else { return nil }
        return page.selection(for: range)
    }

    /// Where a quotation is in a page's text, as a range of UTF-16 units of that text.
    static func range(of quote: String, in text: String) -> NSRange? {
        // The page's text with every run of white space made one space; `map` keeps where each unit came from.
        let units = Array(text.utf16)
        var flat: [unichar] = []
        var map: [Int] = []
        var i = 0
        func white(_ u: unichar) -> Bool { u == 0x20 || u == 0x0A || u == 0x0D || u == 0x09 || u == 0xA0 }
        while i < units.count {
            if white(units[i]) {
                var j = i
                var broken = false
                while j < units.count && white(units[j]) { if units[j] == 0x0A || units[j] == 0x0D { broken = true }; j += 1 }
                // "stem-\ncell" is "stem-cell"; elsewhere a run of white space is one space.
                if !(broken && flat.last == 0x2D) && !flat.isEmpty { flat.append(0x20); map.append(i) }
                i = j
                continue
            }
            flat.append(units[i]); map.append(i)
            i += 1
        }
        let haystack = String(utf16CodeUnits: flat, count: flat.count) as NSString
        let words = quote.split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return nil }
        var length = words.count
        while length >= min(4, words.count) {
            let phrase = words.prefix(length).joined(separator: " ")
            let found = haystack.range(of: phrase, options: [.caseInsensitive, .diacriticInsensitive])
            if found.location != NSNotFound {
                let from = map[found.location]
                let to = map[found.location + found.length - 1] + 1
                return NSRange(location: from, length: to - from)
            }
            length -= length > 12 ? 3 : 1
        }
        return nil
    }

    /// A PDF view that does `once` after its first layout with a size, and offers 引用给助手 for a selection.
    final class LaidOutPDFView: PDFView {
        var once: (@MainActor (PDFView) -> Void)?
        weak var asking: PDFAsk?

        /// 引用给助手 first in the selection's menu: the passage goes to the paper's question box, nowhere else. Not
        /// while the translation is on the pages, whose words are not the ones selected under them.
        override func buildMenu(with builder: any UIMenuBuilder) {
            super.buildMenu(with: builder)
            guard let asking, asking.quoted != nil, !asking.facing, let selection = currentSelection, !(selection.string ?? "").allSatisfy(\.isWhitespace) else { return }
            let quote = UIAction(title: String(localized: "引用给助手"), image: UIImage(systemName: "text.quote")) { [weak self] _ in
                guard let self, let selection = self.currentSelection else { return }
                self.asking?.quoted?(selection)
                self.clearSelection()
            }
            builder.insertChild(UIMenu(options: .displayInline, children: [quote]), atStartOfMenu: .root)
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            guard bounds.width > 0, bounds.height > 0, let once else { return }
            self.once = nil
            DispatchQueue.main.async { once(self) }
        }
    }

    final class Coordinator: NSObject {
        weak var view: PDFView?
        let current: Binding<Int>
        init(current: Binding<Int>) { self.current = current }

        @MainActor @objc func pageChanged(_ note: Notification) {
            guard let view, let page = view.currentPage, let document = view.document else { return }
            current.wrappedValue = document.index(for: page) + 1
        }
    }
}

/// A figure of the 图片库, as `view_figure` gives it: the picture with its label and legend.
struct FigureView: View {
    let library: String
    let figure: String
    @Environment(\.peer) private var peer
    @State private var load: Load<CallAnswer> = .loading

    var body: some View {
        Loaded(load: load, retry: reload) { answer in
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if let data = answer.image, let image = UIImage(data: data) {
                        Image(uiImage: image).resizable().scaledToFit()
                            .accessibilityLabel(Text(verbatim: answer.json["label"].text))
                    }
                    Text(verbatim: answer.json["label"].text).font(.headline)
                    Text(verbatim: answer.json["legend"].text).font(.callout).foregroundStyle(.secondary)
                }
                .padding()
            }
        }
        .navigationTitle(Text("图"))
        .navigationBarTitleDisplayMode(.inline)
        .task { await reload() }
    }

    private func reload() async {
        let fresh = await Load.of { try await peer.call("view_figure", ["library": .string(library), "figure": .string(figure)]) }
        if case .loading = fresh { return }
        load = fresh
    }
}
