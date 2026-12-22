import PDFKit
import SwiftUI

/// The page each PDF was left at, kept on the phone (never told to the computer) by library, paper and file, so a
/// PDF opened again without a page of its own (a citation's) opens where it was left. The demo's are kept apart.
struct PDFPlaces {
    /// The most kept: the PDFs left longest ago go first.
    static let cap = 500

    let defaults: UserDefaults
    private let pagesKey = "pdfPlaces"
    private let orderKey = "pdfPlacesOrder"

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    static func key(library: String, paper: String, file: String, demo: Bool) -> String {
        (demo ? "demo/" : "") + [library, paper, file].joined(separator: "/")
    }

    /// The page (from 1) the PDF was left at.
    func page(library: String, paper: String, file: String, demo: Bool) -> Int? {
        (defaults.dictionary(forKey: pagesKey) as? [String: Int])?[Self.key(library: library, paper: paper, file: file, demo: demo)]
    }

    func keep(_ page: Int, library: String, paper: String, file: String, demo: Bool) {
        guard page > 0, !file.isEmpty else { return }
        let key = Self.key(library: library, paper: paper, file: file, demo: demo)
        var pages = (defaults.dictionary(forKey: pagesKey) as? [String: Int]) ?? [:]
        var order = defaults.stringArray(forKey: orderKey) ?? []
        if pages[key] == page, order.last == key { return }
        pages[key] = page
        order.removeAll { $0 == key }
        order.append(key)
        while order.count > Self.cap { pages[order.removeFirst()] = nil }
        defaults.set(pages, forKey: pagesKey)
        defaults.set(order, forKey: orderKey)
    }
}

/// A heading of a PDF's outline (its bookmarks), flattened in reading order with how deep it stands.
struct OutlineEntry: Identifiable {
    let id: Int
    let title: String
    let depth: Int
    /// The page it goes to, from 0.
    let page: Int
    let destination: PDFDestination?

    /// The outline of `document`, every level: an entry that goes nowhere is kept when entries under it go somewhere
    /// (a part's heading), and left out otherwise. Empty when the PDF has none.
    static func read(_ document: PDFDocument) -> [OutlineEntry] {
        guard let root = document.outlineRoot else { return [] }
        var entries: [OutlineEntry] = []
        func walk(_ node: PDFOutline, depth: Int) {
            guard depth < 8 else { return }
            for i in 0..<node.numberOfChildren {
                guard let child = node.child(at: i) else { continue }
                let title = (child.label ?? "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
                let destination = child.destination ?? (child.action as? PDFActionGoTo)?.destination
                let page = destination?.page.map { document.index(for: $0) }
                let at = entries.count
                walk(child, depth: depth + 1)
                // An entry with no page of its own goes where its first child goes.
                guard let page = page ?? (entries.count > at ? entries[at].page : nil), !title.isEmpty else { continue }
                entries.insert(OutlineEntry(id: at, title: title, depth: depth, page: page, destination: destination), at: at)
            }
        }
        walk(root, depth: 0)
        return entries.enumerated().map { OutlineEntry(id: $0.offset, title: $0.element.title, depth: $0.element.depth, page: $0.element.page, destination: $0.element.destination) }
    }

    /// The entry the page (from 0) is under: the last that starts on it or before.
    static func current(_ entries: [OutlineEntry], page: Int) -> Int? {
        entries.lastIndex { $0.page <= page }
    }
}

/// Which of a search's matches is shown, by the pages (from 0) they are on, in document order.
struct Finds: Equatable {
    var pages: [Int] = []
    var index: Int?

    /// The matches of a new search, the first shown being the first on the page being read or after it (else the
    /// first of all): a search does not take the reader back to page 1.
    init(pages: [Int] = [], from page: Int = 0) {
        self.pages = pages
        index = pages.isEmpty ? nil : (pages.firstIndex { $0 >= page } ?? 0)
    }

    /// The next (1) or previous (-1) match, round the end.
    mutating func step(_ by: Int) {
        guard let index, !pages.isEmpty else { return }
        self.index = ((index + by) % pages.count + pages.count) % pages.count
    }
}

/// What the reader's bar does to the PDF on show: the outline, a search through it, and where to go.
@MainActor
@Observable
final class PDFReader {
    @ObservationIgnored weak var view: PDFView?
    private(set) var outline: [OutlineEntry] = []
    var query = ""
    var searching = false
    private(set) var finds = Finds()
    /// The query `finds` are of; a search runs only when the query changed.
    private(set) var found = ""
    @ObservationIgnored private var matches: [PDFSelection] = []
    /// Where each match is, read as it was found: on iOS a selection shown in the view no longer gives its bounds.
    @ObservationIgnored private(set) var spots: [(page: PDFPage, bounds: CGRect)] = []
    /// The highlights before a search (a citation's quotation), given back when it ends.
    @ObservationIgnored private var before: [PDFSelection]?

    func attach(_ view: PDFView) {
        self.view = view
        outline = view.document.map(OutlineEntry.read) ?? []
    }

    /// The page on show, from 0.
    var page: Int {
        guard let view, let page = view.currentPage, let document = view.document else { return 0 }
        return document.index(for: page)
    }

    func go(to entry: OutlineEntry) {
        guard let view, let document = view.document, let page = document.page(at: entry.page) else { return }
        // A destination with no point (`/XYZ null null`, `/Fit`) is the top of its page.
        if let destination = entry.destination, destination.point.y < kPDFDestinationUnspecifiedValue / 2 {
            // The point is the view's top left, under the navigation bar: it is raised by the bar and a line.
            let scale = max(view.scaleFactor, 0.01)
            let box = page.bounds(for: view.displayBox)
            let top = min(destination.point.y + (view.safeAreaInsets.top + 12) / scale, box.maxY + view.safeAreaInsets.top / scale)
            view.go(to: PDFDestination(page: page, at: CGPoint(x: box.minX, y: top)))
        } else {
            view.go(to: page)
        }
    }

    /// A page (from 0) at a point of it in points from its top left, the point a little under the bars.
    func go(page index: Int, at point: CGPoint) {
        guard let view, let document = view.document, let page = document.page(at: index) else { return }
        let crop = page.bounds(for: .cropBox)
        let spot = CGRect(x: crop.minX + point.x, y: crop.maxY - point.y - 1, width: 1, height: 1)
        let scale = max(view.scaleFactor, 0.01)
        let box = page.bounds(for: view.displayBox)
        let top = min(spot.maxY + (view.safeAreaInsets.top + 12) / scale, box.maxY + view.safeAreaInsets.top / scale)
        view.go(to: PDFDestination(page: page, at: CGPoint(x: box.minX, y: top)))
    }

    /// Looks for the query through the whole PDF, case and diacritics aside.
    func search() {
        let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard query != found else { return }
        found = query
        guard let view, let document = view.document else { return }
        if before == nil { before = view.highlightedSelections ?? [] }
        matches = (query.isEmpty ? [] : document.findString(query, withOptions: [.caseInsensitive, .diacriticInsensitive])).filter { !$0.pages.isEmpty }
        spots = matches.map { ($0.pages[0], $0.bounds(for: $0.pages[0])) }
        for match in matches { match.color = UIColor.systemYellow.withAlphaComponent(0.4) }
        finds = Finds(pages: spots.map { document.index(for: $0.page) }, from: page)
        show()
    }

    func step(_ by: Int) {
        if query.trimmingCharacters(in: .whitespacesAndNewlines) != found { search(); return }
        finds.step(by)
        show()
    }

    /// The search closed: its marks go, the citation's come back.
    func end() {
        searching = false
        query = ""
        found = ""
        matches = []
        spots = []
        finds = Finds()
        view?.highlightedSelections = before
        view?.clearSelection()
        before = nil
    }

    /// Every match in yellow, the one shown in orange, and the view standing at it. The one shown is a copy: the
    /// view draws a selection again only when it is another one.
    private func show() {
        guard let view else { return }
        guard let index = finds.index else {
            view.highlightedSelections = nil
            return
        }
        var marks = matches
        if let current = matches[index].copy() as? PDFSelection {
            current.color = UIColor.systemOrange.withAlphaComponent(0.55)
            marks[index] = current
        }
        view.highlightedSelections = marks
        let spot = spots[index]
        guard spot.bounds.minX.isFinite, spot.bounds.minY.isFinite else { view.go(to: spot.page); return }
        view.go(to: PDFKitView.destination(of: spot.bounds, on: spot.page, in: view))
    }
}

/// The search over a PDF, at the bottom as Safari's find on page is: the words, which match of how many, the
/// previous and next, done.
struct PDFSearchBar: View {
    @Bindable var reader: PDFReader
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                TextField("在 PDF 里找", text: $reader.query)
                    .focused($focused)
                    .submitLabel(.search)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
                    .onSubmit { reader.step(1) }
                    .accessibilityIdentifier("pdf-search")
                if !reader.found.isEmpty, reader.found == reader.query.trimmingCharacters(in: .whitespacesAndNewlines) {
                    Group {
                        if let index = reader.finds.index {
                            Text(verbatim: "\(index + 1) / \(reader.finds.pages.count)")
                        } else {
                            Text("没有找到")
                        }
                    }
                    .font(.footnote.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .fixedSize()
                    .accessibilityIdentifier("pdf-search-count")
                }
            }
            .padding(.horizontal, 10).padding(.vertical, 8)
            .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 10))
            Button { reader.step(-1) } label: { Image(systemName: "chevron.up") }
                .disabled(reader.finds.pages.count < 2)
                .accessibilityLabel(Text("上一个"))
            Button { reader.step(1) } label: { Image(systemName: "chevron.down") }
                .disabled(reader.finds.pages.count < 2)
                .accessibilityLabel(Text("下一个"))
            Button("完成") { reader.end() }
                .accessibilityIdentifier("pdf-search-done")
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(.bar)
        .overlay(alignment: .top) { Divider() }
        .onAppear { focused = true }
        // Searched as it is typed, once the typing pauses.
        .task(id: reader.query) {
            try? await Task.sleep(for: .milliseconds(350))
            guard !Task.isCancelled else { return }
            reader.search()
        }
    }
}

/// The contents of what is read, a PDF's outline or a book's: the headings, indented by level, each with its page; the
/// one being read stands out.
struct ContentsSheet: View {
    struct Row: Identifiable {
        let id: Int
        let title: String
        let depth: Int
        /// The page's number as the PDF itself says it.
        let label: String
        /// The page, from 1.
        let page: Int
    }

    let rows: [Row]
    let current: Int?
    let go: (Int) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollViewReader { scroller in
                List(rows) { entry in
                    Button {
                        go(entry.id)
                        dismiss()
                    } label: {
                        HStack(alignment: .firstTextBaseline, spacing: 12) {
                            Text(verbatim: entry.title)
                                .font(entry.depth == 0 ? .body : .subheadline)
                                .fontWeight(entry.id == current ? .semibold : .regular)
                                .foregroundStyle(entry.id == current ? Color.accentColor : Color.primary)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            Text(verbatim: entry.label)
                                .font(.footnote.monospacedDigit())
                                .foregroundStyle(.secondary)
                        }
                        .padding(.leading, CGFloat(min(entry.depth, 4)) * 16)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text(verbatim: entry.title))
                    .accessibilityValue(Text("第 \(entry.page) 页"))
                    .id(entry.id)
                }
                .listStyle(.plain)
                .onAppear { if let current { scroller.scrollTo(current, anchor: .center) } }
            }
            .navigationTitle(Text("目录"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("完成") { dismiss() }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }
}
