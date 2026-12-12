import PDFKit
import SwiftUI

/// A paper's PDF: fetched in parts with progress, kept in Caches, opened at a page and with the
/// quotation of a citation found and shown, else at the page it was left at. Its bar searches it and
/// shows its outline; a selection is copied or translated by the system's own menu. Its menu tints the
/// pages and, where the computer sent the paper's layout (`read_layout`), reads it a column at a time; a
/// tap on a citation's number or a figure's name shows a card of it.
struct PDFScreen: View {
    let target: PDFTarget
    @Environment(\.peer) private var peer
    @Environment(Router.self) private var router
    @State private var state: Fetch = .starting
    @State private var foundQuote: Bool?
    @State private var page = 0
    @State private var pages = 0
    @State private var reader = PDFReader()
    @State private var outlineShown = false
    @State private var asking = PDFAsk()
    @State private var said: String?
    @State private var tooOld = false
    @State private var source: URL?
    @Environment(AppModel.self) private var model
    @AppStorage(PageTint.key) private var tintKey = PageTint.off.rawValue
    /// What the computer read of the PDF's pages; nil from a computer that sends none, and then nothing of it is offered.
    @State private var layout: PDFLayout?
    /// Column-follow, from the piece it began at; nil while the pages are shown.
    @State private var following: Follow?
    /// The piece at the top of column-follow.
    @State private var top: Int?
    @State private var tapped: PDFLayout.Tap?

    struct Follow: Equatable {
        let index: Int
        let at: CGFloat
    }

    private var tint: PageTint { PageTint(rawValue: tintKey) ?? .off }

    enum Fetch {
        case starting
        case fetching(held: Int, total: Int)
        /// The file opened, and its id (a citation without one is given the paper's first PDF).
        case ready(PDFDocument, file: String)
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
            case .ready(let document, let file):
                // A citation opens at its page; anything else where the PDF was left.
                // Page 1 is where it opens anyway, at the top with its margin.
                let left = target.page > 0 ? 0 : places.page(library: target.library, paper: target.paper, file: file, demo: peer.isDemo) ?? 0
                VStack(spacing: 0) {
                    ZStack {
                        PDFKitView(document: document, page: target.page > 0 ? target.page : (left > 1 ? left : 0), quote: target.page > 0 ? target.quote : "", reader: reader, asking: asking, layout: layout, tint: tint, found: $foundQuote, current: $page, count: $pages, tapped: { tapped = $0 }, follow: follow(page:at:))
                            // Under the home indicator, not under the keyboard or the search: a match is placed in the part seen.
                            .ignoresSafeArea(.container, edges: .bottom)
                            .accessibilityIdentifier("pdf")
                            .overlay { if asking.boxing { BoxOverlay(done: { cut($0, file: file) }, cancel: { asking.boxing = false }) } }
                        if let following, let layout {
                            ColumnReader(document: document, layout: layout, tint: tint, start: (following.index, following.at), top: $top, tapped: { tapped = $0 }, leave: leave(page:at:))
                                .ignoresSafeArea(.container, edges: .bottom)
                                .transition(.opacity)
                        }
                    }
                    .onChange(of: page) { _, page in
                        places.keep(page, library: target.library, paper: target.paper, file: file, demo: peer.isDemo)
                    }
                    .onChange(of: top) { _, top in
                        if following != nil, let top, let layout, layout.reading.indices.contains(top) { page = layout.reading[top].page + 1 }
                    }
                    .onAppear { readyToAsk(file: file) }
                    .task(id: file) { await readTranslation(file: file) }
                    .task(id: file) { await readLayout(file: file, document: document) }
                    .sheet(item: $tapped) { tap in card(tap, document: document) }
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
                    Button { if reader.searching { reader.end() } else { leaveColumns(); reader.searching = true } } label: { Image(systemName: "magnifyingglass") }
                        .accessibilityLabel(Text("在 PDF 里找"))
                        .accessibilityIdentifier("pdf-find")
                    askButtons
                    Menu {
                        if let source {
                            ShareLink(item: SharedPDF(url: source, title: target.title), preview: SharePreview(target.title)) { Label("分享 PDF", systemImage: "square.and.arrow.up") }
                        }
                        Picker(selection: Binding(get: { tint }, set: { tintKey = $0.rawValue })) {
                            ForEach(PageTint.allCases, id: \.self) { tint in Text(tint.label).tag(tint) }
                        } label: { Label("页面颜色", systemImage: "circle.lefthalf.filled") }
                        .pickerStyle(.menu)
                        if layout?.follows == true {
                            Button {
                                if following == nil { followFromPage() } else { leaveColumns() }
                            } label: {
                                following == nil ? Label("按栏阅读", systemImage: "rectangle.split.2x1") : Label("整页阅读", systemImage: "doc")
                            }
                            .accessibilityIdentifier("pdf-columns-toggle")
                        }
                    } label: { Image(systemName: "ellipsis.circle") }
                        .accessibilityLabel(Text("阅读设置"))
                        .accessibilityIdentifier("pdf-menu")
                }
            }
        }
        .sheet(isPresented: $outlineShown, onDismiss: nil) { OutlineSheet(reader: reader) }
        .onChange(of: outlineShown) { _, shown in if shown { leaveColumns() } }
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
            leaveColumns()
            asking.setFacing(!asking.facing, in: reader.view)
            if asking.facing, translation.translated < translation.paragraphs {
                said = String(localized: "电脑上已译 \(translation.translated) / \(translation.paragraphs) 段，其余还是原文。")
            }
        }
    }

    private func startBox() {
        if asking.boxing { asking.boxing = false; return }
        guard ready() else { return }
        leaveColumns()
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

    /// The layout the computer read of the file, asked for once the PDF is open. A computer that does not know the
    /// tool, or a PDF it cannot read, leaves the reader as it was.
    private func readLayout(file: String, document: PDFDocument) async {
        guard layout == nil, let answer = try? await peer.call("read_layout", ["library": .string(target.library), "paperId": .string(target.paper), "resourceId": .string(file)]) else { return }
        guard let read = PDFLayout(answer.json), !Task.isCancelled else { return }
        layout = read
        document.tint(tint, layout: read)
    }

    /// Column-follow from a point of a page (from 0), in points from its top left: the piece there, at that height.
    private func follow(page: Int, at point: CGPoint) {
        guard let layout, layout.follows, let index = layout.piece(at: point, page: page) else { return }
        let box = layout.reading[index].box
        reader.end()
        top = index
        withAnimation(.easeInOut(duration: 0.2)) { following = Follow(index: index, at: min(max((point.y - box.minY) / max(box.height, 1), 0), 1)) }
    }

    /// Column-follow from the page on show: its first piece.
    private func followFromPage() {
        guard let layout, let index = layout.reading.firstIndex(where: { $0.page >= reader.page }) else { return }
        top = index
        withAnimation(.easeInOut(duration: 0.2)) { following = Follow(index: index, at: 0) }
    }

    /// Back to the pages at a point of one, or at the piece column-follow is at.
    private func leave(page: Int, at point: CGPoint) {
        withAnimation(.easeInOut(duration: 0.2)) { following = nil }
        reader.go(page: page, at: point)
    }

    private func leaveColumns() {
        guard following != nil else { return }
        if let top, let piece = layout.flatMap { $0.reading.indices.contains(top) ? $0.reading[top] : nil } {
            leave(page: piece.page, at: CGPoint(x: piece.box.minX, y: piece.box.minY))
        } else {
            following = nil
        }
    }

    @ViewBuilder
    private func card(_ tap: PDFLayout.Tap, document: PDFDocument) -> some View {
        switch tap {
        case .cited(let number, let reference):
            CiteCard(library: target.library, number: number, reference: reference) { paper in
                router.push(.paper(library: target.library, paper: paper, title: ""), fromList: false)
            }
        case .figure(let figure):
            FigureCard(document: document, figure: figure, tint: tint) {
                guard let spot = figure.pieces.first else { return }
                if following != nil, let index = layout?.piece(of: figure) {
                    top = index
                } else {
                    reader.go(page: spot.page, at: spot.box.origin)
                }
            }
        }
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
            guard let document = PDFDocument.tinted(url: url) else {
                state = .failed(PeerError(code: .failed, message: String(localized: "这个 PDF 打不开。")))
                return
            }
            source = url
            state = .ready(document, file: file)
        } catch let error as PeerError {
            state = .failed(error)
        } catch is CancellationError {
        } catch {
            state = .failed(PeerError(code: .failed, message: error.localizedDescription))
        }
    }
}

struct PDFKitView: UIViewRepresentable {
    let document: PDFDocument
    let page: Int
    let quote: String
    let reader: PDFReader
    let asking: PDFAsk
    var layout: PDFLayout?
    var tint: PageTint = .off
    @Binding var found: Bool?
    @Binding var current: Int
    @Binding var count: Int
    /// A citation's number or a figure's name tapped.
    var tapped: (PDFLayout.Tap) -> Void = { _ in }
    /// A double tap on a page with columns: column-follow from there (the page from 0, the point from its top left).
    var follow: (Int, CGPoint) -> Void = { _, _ in }

    func makeUIView(context: Context) -> PDFView {
        let view = LaidOutPDFView()
        view.asking = asking
        view.autoScales = true
        view.displayMode = .singlePageContinuous
        view.displayDirection = .vertical
        view.backgroundColor = tint.ground
        view.pageShadowsEnabled = true
        NotificationCenter.default.addObserver(context.coordinator, selector: #selector(Coordinator.pageChanged(_:)), name: .PDFViewPageChanged, object: view)
        context.coordinator.parent = self
        context.coordinator.tint = tint
        document.tint(tint, layout: layout)
        view.document = document
        context.coordinator.view = view
        context.coordinator.listen(on: view)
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
        let coordinator = context.coordinator
        coordinator.parent = self
        let laid = (layout != nil) != (coordinator.laid)
        guard tint != coordinator.tint || laid else { return }
        coordinator.tint = tint
        coordinator.laid = layout != nil
        document.tint(tint, layout: layout)
        view.backgroundColor = tint.ground
        coordinator.redraw(view)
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

    /// A point of the view as a page (from 0) and a point of it in points from its top left, as the computer's boxes are.
    static func place(of point: CGPoint, in view: PDFView) -> (page: Int, point: CGPoint)? {
        guard let page = view.page(for: point, nearest: false), let document = view.document else { return nil }
        let at = view.convert(point, to: page)
        let crop = page.bounds(for: .cropBox)
        return (document.index(for: page), CGPoint(x: at.x - crop.minX, y: crop.maxY - at.y))
    }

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

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        weak var view: PDFView?
        let current: Binding<Int>
        var parent: PDFKitView?
        var tint = PageTint.off
        var laid = false
        private var single: UITapGestureRecognizer?
        private var double: UITapGestureRecognizer?
        init(current: Binding<Int>) { self.current = current }

        @MainActor @objc func pageChanged(_ note: Notification) {
            guard let view, let page = view.currentPage, let document = view.document else { return }
            current.wrappedValue = document.index(for: page) + 1
        }

        /// A tap on a citation or a figure's name, and a double tap on a page that has columns. Neither takes a tap
        /// that is on nothing of the layout: the view's own (a link, a selection, its zoom) go on as before.
        @MainActor func listen(on view: PDFView) {
            let double = UITapGestureRecognizer(target: self, action: #selector(doubleTapped(_:)))
            double.numberOfTapsRequired = 2
            double.delegate = self
            let single = UITapGestureRecognizer(target: self, action: #selector(tapped(_:)))
            single.require(toFail: double)
            single.delegate = self
            view.addGestureRecognizer(double)
            view.addGestureRecognizer(single)
            self.single = single
            self.double = double
        }

        @MainActor @objc func tapped(_ gesture: UITapGestureRecognizer) {
            guard let view, let parent, let hit = hit(gesture.location(in: view), in: view, layout: parent.layout) else { return }
            parent.tapped(hit)
        }

        @MainActor @objc func doubleTapped(_ gesture: UITapGestureRecognizer) {
            guard let view, let parent, let place = PDFKitView.place(of: gesture.location(in: view), in: view) else { return }
            parent.follow(place.page, place.point)
        }

        @MainActor private func hit(_ point: CGPoint, in view: PDFView, layout: PDFLayout?) -> PDFLayout.Tap? {
            guard let layout, let place = PDFKitView.place(of: point, in: view) else { return nil }
            return layout.tap(at: place.point, page: place.page, slop: 14 / max(view.scaleFactor, 0.01))
        }

        func gestureRecognizerShouldBegin(_ gesture: UIGestureRecognizer) -> Bool {
            MainActor.assumeIsolated {
                guard let view else { return false }
                if gesture === double { return parent?.layout?.follows == true }
                if gesture === single { return hit(gesture.location(in: view), in: view, layout: parent?.layout) != nil }
                return true
            }
        }

        /// The view's own taps wait for ours: a citation that is also a link shows its card instead of leaving the page,
        /// and a double tap on a page with columns follows them instead of zooming.
        func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            MainActor.assumeIsolated {
                guard let tap = other as? UITapGestureRecognizer, other !== single, other !== double else { return false }
                return gesture === single && tap.numberOfTapsRequired == 1 || gesture === double && tap.numberOfTapsRequired == 2
            }
        }

        func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
            !(other is UITapGestureRecognizer)
        }

        /// The pages drawn again in a new tint, the place kept.
        @MainActor func redraw(_ view: PDFView) {
            guard let document = view.document else { return }
            // The view's own scroll view keeps the place to the point; `currentDestination` is a page's corner, and
            // going there moved the reader by a page or two.
            let scroll = view.subviews.compactMap { $0 as? UIScrollView }.first
            let offset = scroll?.contentOffset
            let destination = view.currentDestination
            let scale = view.scaleFactor
            view.document = nil
            view.document = document
            view.scaleFactor = scale
            view.layoutDocumentView()
            if let scroll, let offset { scroll.contentOffset = offset } else if let destination { view.go(to: destination) }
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
