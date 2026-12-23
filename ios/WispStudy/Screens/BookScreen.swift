import SwiftUI
import UniformTypeIdentifiers
import WebKit

// A paper's EPUB (docs/dev/mobile.md, "The EPUB reader"): the computer reads the book into pieces and pages
// (`read_book`), so a citation's page is the same here as at the desk, and the app's own page (`Web/book.html`) draws
// them; the pictures are read out of the file, kept on the phone as a PDF is.

/// A heading of the book's contents, and the piece it leads to.
struct BookHeading: Identifiable, Equatable {
    let id: Int
    let title: String
    let depth: Int
    let piece: Int
    /// The page it is on, from 1.
    let page: Int

    static func read(_ book: JSON) -> [BookHeading] {
        let pages = book["pages"].array.compactMap(\.int)
        return book["contents"].array.enumerated().map { n, entry in
            let piece = entry["piece"].int ?? 0
            return BookHeading(id: n, title: entry["title"].text, depth: entry["depth"].int ?? 0, piece: piece, page: max(pages.lastIndex { $0 <= piece } ?? 0, 0) + 1)
        }
    }

    /// The heading the piece is under: the last that starts at it or before.
    static func current(_ headings: [BookHeading], piece: Int) -> Int? {
        headings.lastIndex { $0.piece <= piece }
    }
}

/// The line a book is read at: a piece, and how far through it the top of the view stands.
struct BookPlace: Equatable {
    var piece: Int
    var through: Double
}

/// A book open on the stack: its text, its page and where it is read. The web view is kept here and not by the view
/// that shows it, so that a phone folded or opened, or a column put away, does not draw the book anew.
@MainActor
@Observable
final class BookSession {
    enum State {
        case starting
        case ready
        case failed(PeerError)
    }

    let file: String
    var state = State.starting
    /// The page says the book is drawn.
    var drawn = false
    var source: URL?
    var contents: [BookHeading] = []
    var piece = 0
    var page = 0
    var pages = 0
    /// Whether a citation's sentence was found; nil when none was looked for, or that was said.
    var foundQuote: Bool?
    @ObservationIgnored let web = BookPage()
    @ObservationIgnored private var fetching: Task<Void, Never>?

    init(file: String) {
        self.file = file
    }

    func fetch(_ target: PDFTarget, peer: any Peer, places: PDFPlaces) async {
        if case .ready = state { return }
        state = .starting
        do {
            let book = try await peer.call("read_book", ["library": .string(target.library), "paperId": .string(target.paper), "resourceId": .string(file)]).json
            guard !book["pieces"].array.isEmpty else { throw PeerError.broken() }
            contents = BookHeading.read(book)
            pages = book["pages"].array.count
            web.heard = { [weak self] message in self?.hear(message, target: target, peer: peer, places: places) }
            let left = target.page > 0 ? nil : places.page(library: target.library, paper: target.paper, file: file, demo: peer.isDemo).map { BookPlace(piece: $0 - 1, through: 0) }
            web.open(book.data(), at: left, page: target.page, quote: target.quote)
            state = .ready
            // The words are there to read while the pictures come.
            fetching = Task { [weak self, file] in
                let url = try? await PDFCache.shared.fetch(file, library: target.library, paper: target.paper, peer: peer) { _, _ in }
                self?.source = url
                self?.web.pictures(url.flatMap(EPUBFile.init(url:)))
            }
        } catch let error as PeerError {
            // A computer of a build before the tool refuses it by its name, which says nothing to the reader.
            state = .failed(error.code == .refused ? PeerError(code: .refused, message: String(localized: "这台电脑上的 Wisp Study 还不能把 EPUB 送到手机：请把它升级到最新版本。")) : error)
        } catch is CancellationError {
        } catch {
            state = .failed(PeerError(code: .failed, message: error.localizedDescription))
        }
    }

    private func hear(_ message: JSON, target: PDFTarget, peer: any Peer, places: PDFPlaces) {
        switch message["kind"].text {
        case "open": drawn = true
        case "place":
            (piece, page) = (message["piece"].int ?? 0, message["page"].int ?? 0)
            web.place = BookPlace(piece: piece, through: message["through"].double ?? 0)
            // The place of a book is the piece (from 1), where a PDF's is its page.
            places.keep(piece + 1, library: target.library, paper: target.paper, file: file, demo: peer.isDemo)
        case "cited": foundQuote = message["found"].bool
        case "link":
            if let url = URL(string: message["to"].text), ["http", "https"].contains(url.scheme?.lowercased()) { UIApplication.shared.open(url) }
        case "failed": state = .failed(PeerError(code: .broken, message: PeerError.broken().message))
        default: break
        }
    }

    func left() {
        fetching?.cancel()
        web.close()
    }
}

/// The page a book is drawn in (`Web/book.html`): it loads the app's own files, the book's text and its pictures, all
/// served here under a scheme of the app's own, and nothing from anywhere else.
@MainActor
final class BookPage: NSObject, WKURLSchemeHandler, WKScriptMessageHandler, WKNavigationDelegate {
    private static let scheme = "wisp-book"
    private static let page = URL(string: "wisp-book://book/book.html")!

    private(set) lazy var view: BookWebView = {
        let configuration = WKWebViewConfiguration()
        configuration.setURLSchemeHandler(self, forURLScheme: Self.scheme)
        configuration.userContentController.add(Weak(self), name: "book")
        configuration.websiteDataStore = .nonPersistent()
        configuration.dataDetectorTypes = []
        let view = BookWebView(frame: .zero, configuration: configuration)
        view.isOpaque = false
        view.navigationDelegate = self
        view.isFindInteractionEnabled = true
        view.allowsLinkPreview = false
        view.accessibilityIdentifier = "book"
        return view
    }()
    var heard: (JSON) -> Void = { _ in }
    /// Where the book is read, told by the page; a page loaded again opens there.
    var place: BookPlace?
    private var text = Data()
    private var cited: (page: Int, quote: String) = (0, "")
    private var look = "light"
    private var size = 1.0
    private var ready = false
    /// The file, once it is here; the pictures asked for before wait for it.
    private var file: EPUBFile?
    private var fetched = false
    private var tasks: [ObjectIdentifier: any WKURLSchemeTask] = [:]
    private var waiting: [(ObjectIdentifier, String)] = []

    /// The user content controller holds its handler for good: it is given one that holds this weakly.
    private final class Weak: NSObject, WKScriptMessageHandler {
        weak var page: BookPage?
        init(_ page: BookPage) { self.page = page }
        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) { page?.userContentController(controller, didReceive: message) }
    }

    func open(_ text: Data, at place: BookPlace?, page: Int, quote: String) {
        (self.text, self.place, cited) = (text, place, (page, quote))
        view.load(URLRequest(url: Self.page))
    }

    /// The page loaded again: its process was ended by the system, or the system's text size is another.
    func reload() {
        guard !text.isEmpty else { return }
        ready = false
        view.load(URLRequest(url: Self.page))
    }

    func pictures(_ file: EPUBFile?) {
        self.file = file
        fetched = true
        let asked = waiting
        waiting = []
        for (id, name) in asked { if let task = tasks[id] { picture(name, task) } }
    }

    func show(look: String, size: Double) {
        guard look != self.look || size != self.size else { return }
        let sized = size != self.size
        (self.look, self.size) = (look, size)
        guard ready else { return }
        run("wispBook.look(\(Self.literal(look)))" + (sized ? "; wispBook.size(\(size))" : ""))
    }

    func go(_ piece: Int) { run("wispBook.go(\(piece))") }

    func find() { view.findInteraction?.presentFindNavigator(showingReplace: false) }

    /// The words selected, and the pages they begin and end on.
    func selected() async -> (text: String, page: Int, last: Int)? {
        guard let found = try? await view.evaluateJavaScript("JSON.stringify(wispBook.selected())") as? String, let json = try? JSON(data: Data(found.utf8)), !json["text"].text.isEmpty else { return nil }
        run("wispBook.unselect()")
        let page = json["page"].int ?? 1
        return (json["text"].text, page, json["last"].int ?? page)
    }

    func close() {
        view.stopLoading()
        view.configuration.userContentController.removeScriptMessageHandler(forName: "book")
        heard = { _ in }
    }

    private func run(_ script: String) { view.evaluateJavaScript(script + "; null") }

    private static func literal(_ text: String) -> String {
        String(String(decoding: JSON.array([.string(text)]).data(), as: UTF8.self).dropFirst().dropLast())
    }

    // MARK: what the page says

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let text = message.body as? String, let json = try? JSON(data: Data(text.utf8)) else { return }
        if json["kind"].text == "ready" {
            ready = true
            var options: [String: JSON] = [
                "look": .string(look), "size": .number(size), "page": .number(Double(cited.page)), "quote": .string(cited.quote),
                "words": ["back": .string(String(localized: "回到第 %@ 页").replacingOccurrences(of: "%@", with: "%d"))],
            ]
            if let place { options["at"] = ["piece": .number(Double(place.piece)), "through": .number(place.through)] }
            run("wispBook.open(\(String(decoding: JSON.object(options).data(), as: UTF8.self)))")
        }
        heard(json)
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
        decisionHandler(action.request.url == Self.page ? .allow : .cancel)
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { reload() }

    // MARK: what the page loads

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        let id = ObjectIdentifier(task)
        tasks[id] = task
        let path = String((task.request.url?.path(percentEncoded: false) ?? "").drop { $0 == "/" })
        if path == "book-data/text.json" {
            answer(task, text, type: "application/json")
        } else if path.hasPrefix("book-data/picture/") {
            let name = String(path.dropFirst("book-data/picture/".count))
            if fetched { picture(name, task) } else { waiting.append((id, name)) }
        } else if !path.contains(".."), let web = Bundle.main.url(forResource: "Web", withExtension: nil), let data = try? Data(contentsOf: web.appending(path: path)) {
            answer(task, data, type: UTType(filenameExtension: (path as NSString).pathExtension)?.preferredMIMEType ?? "application/octet-stream")
        } else {
            answer(task, nil, type: "text/plain")
        }
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {
        let id = ObjectIdentifier(task)
        tasks[id] = nil
        waiting.removeAll { $0.0 == id }
    }

    private func picture(_ name: String, _ task: any WKURLSchemeTask) {
        guard let file else { answer(task, nil, type: "text/plain"); return }
        let id = ObjectIdentifier(task)
        Task {
            let data = await Task.detached(priority: .userInitiated) { file.file(name) }.value
            // A page that wants it no more has stopped the task: to answer one is an error.
            if let task = tasks[id] { answer(task, data, type: EPUBFile.type(name)) }
        }
    }

    private func answer(_ task: any WKURLSchemeTask, _ data: Data?, type: String) {
        tasks[ObjectIdentifier(task)] = nil
        guard let url = task.request.url, let response = HTTPURLResponse(url: url, statusCode: data == nil ? 404 : 200, httpVersion: "HTTP/1.1", headerFields: ["Content-Type": type, "Content-Length": "\(data?.count ?? 0)"]) else { return }
        task.didReceive(response)
        task.didReceive(data ?? Data())
        task.didFinish()
    }
}

/// The web view with 引用给助手 first in its selection's menu.
final class BookWebView: WKWebView {
    var quoted: (() -> Void)?

    override func buildMenu(with builder: any UIMenuBuilder) {
        super.buildMenu(with: builder)
        guard quoted != nil else { return }
        let quote = UIAction(title: String(localized: "引用给助手"), image: UIImage(systemName: "text.quote")) { [weak self] _ in self?.quoted?() }
        builder.insertChild(UIMenu(options: .displayInline, children: [quote]), atStartOfMenu: .root)
    }
}

/// The session's web view where the screen is now.
private struct BookWeb: UIViewRepresentable {
    let page: BookPage

    func makeUIView(context: Context) -> UIView {
        let holder = UIView()
        hold(in: holder)
        return holder
    }

    func updateUIView(_ holder: UIView, context: Context) {}

    private func hold(in holder: UIView) {
        let view = page.view
        view.frame = holder.bounds
        view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        holder.addSubview(view)
    }
}

/// An EPUB of a paper, read down its whole length: its contents, the system's search, the size of its words and the
/// page's colour, and a selection quoted to the assistant.
struct BookOpen: View {
    let target: PDFTarget
    let session: BookSession
    @Environment(\.peer) private var peer
    @Environment(Router.self) private var router
    @Environment(AppModel.self) private var model
    @Environment(\.colorScheme) private var scheme
    @Environment(\.dynamicTypeSize) private var typeSize
    @AppStorage(PageTint.key) private var tintKey = PageTint.off.rawValue
    @AppStorage("bookSize") private var size = 1.0
    @State private var contentsShown = false
    @State private var said: String?
    @State private var tooOld = false

    static let sizes = [0.8, 0.9, 1.0, 1.15, 1.3, 1.5, 1.75, 2.0]

    private var tint: PageTint { PageTint(rawValue: tintKey) ?? .off }
    /// The page's colour as the page names it: 原色 is the app's own, light or dark.
    private var look: String { tint == .sepia ? "sepia" : tint == .dark || scheme == .dark ? "dark" : "light" }
    private var ground: Color {
        switch look {
        case "sepia": Color(red: 0.957, green: 0.925, blue: 0.847)
        case "dark": Color(red: 0.110, green: 0.106, blue: 0.098)
        default: .white
        }
    }

    var body: some View {
        Group {
            switch session.state {
            case .starting:
                ProgressView { Text("正在从电脑取这本书").font(.footnote) }.frame(maxWidth: .infinity, maxHeight: .infinity)
            case .ready:
                BookWeb(page: session.web)
                    .ignoresSafeArea(.container, edges: .bottom)
                    .opacity(session.drawn ? 1 : 0)
                    .overlay { if !session.drawn { ProgressView() } }
                    // Not under the bar: its title is in the system's light or dark, whatever the page's colour is.
                    .background(ground.ignoresSafeArea(.container, edges: .bottom))
            case .failed(let error):
                FailedView(error: error) { await fetch() }
            }
        }
        .overlay(alignment: .bottom) {
            if let said = said ?? (session.foundQuote == false ? String(localized: "书里没找到引用的原句") : nil) {
                Text(verbatim: said)
                    .font(.footnote)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 14).padding(.vertical, 8)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .padding(.horizontal, 24).padding(.bottom, 24)
                    .transition(.opacity)
                    .accessibilityIdentifier("book-said")
                    .task(id: said) {
                        try? await Task.sleep(for: .seconds(4))
                        withAnimation { self.said = nil; session.foundQuote = nil }
                    }
            }
        }
        .navigationTitle(session.page > 0 ? Text("第 \(session.page) / \(session.pages) 页") : Text(verbatim: "EPUB"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if case .ready = session.state {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    if !session.contents.isEmpty {
                        Button { contentsShown = true } label: { Image(systemName: "list.bullet.indent") }
                            .accessibilityLabel(Text("目录"))
                            .accessibilityIdentifier("book-contents")
                    }
                    Button { session.web.find() } label: { Image(systemName: "magnifyingglass") }
                        .accessibilityLabel(Text("在书里找"))
                        .accessibilityIdentifier("book-find")
                    Button { openPaperTalk(router, library: target.library, paper: target.paper, title: target.title) } label: { Image(systemName: "sparkles") }
                        .accessibilityLabel(Text("问这篇文献"))
                        .accessibilityIdentifier("book-talk")
                    menu
                }
            }
        }
        .sheet(isPresented: $contentsShown) {
            ContentsSheet(rows: session.contents.map { .init(id: $0.id, title: $0.title, depth: $0.depth, label: "\($0.page)", page: $0.page) }, current: BookHeading.current(session.contents, piece: session.piece)) { id in
                session.web.go(session.contents[id].piece)
            }
        }
        .alert("电脑上的 Wisp Study 需要更新", isPresented: $tooOld) {
            Button("好", role: .cancel) {}
        } message: {
            Text("把电脑上的 Wisp Study 更新到最新版本，才收得到引用的原文和框出的图。")
        }
        .onAppear {
            session.web.show(look: look, size: size)
            // Set each time the reader is shown: coming back from the conversation the screen may be made anew.
            session.web.view.quoted = { Task { await quote() } }
        }
        .onChange(of: look) { _, look in session.web.show(look: look, size: size) }
        .onChange(of: size) { _, size in session.web.show(look: look, size: size) }
        // The system's own text size is measured as the page loads.
        .onChange(of: typeSize) { session.web.reload() }
        .task { await fetch() }
    }

    private var menu: some View {
        Menu {
            if let source = session.source {
                ShareLink(item: SharedEPUB(url: source, title: target.title), preview: SharePreview(target.title)) { Label("分享 EPUB", systemImage: "square.and.arrow.up") }
            }
            ControlGroup {
                Button { step(-1) } label: { Label("缩小文字", systemImage: "textformat.size.smaller") }
                    .disabled(size <= Self.sizes[0])
                    .accessibilityIdentifier("book-smaller")
                Button { step(1) } label: { Label("放大文字", systemImage: "textformat.size.larger") }
                    .disabled(size >= Self.sizes[Self.sizes.count - 1])
                    .accessibilityIdentifier("book-larger")
            }
            // Touched several times over: the menu stays.
            .menuActionDismissBehavior(.disabled)
            Picker(selection: Binding(get: { tint }, set: { tintKey = $0.rawValue })) {
                ForEach(PageTint.allCases, id: \.self) { tint in Text(tint.label).tag(tint) }
            } label: { Label("页面颜色", systemImage: "circle.lefthalf.filled") }
            .pickerStyle(.menu)
        } label: { Image(systemName: "ellipsis.circle") }
            .accessibilityLabel(Text("阅读设置"))
            .accessibilityIdentifier("book-menu")
    }

    private func step(_ by: Int) {
        let at = Self.sizes.lastIndex { $0 <= size + 0.001 } ?? 2
        size = Self.sizes[min(max(at + by, 0), Self.sizes.count - 1)]
    }

    private func fetch() async {
        await session.fetch(target, peer: peer, places: PDFPlaces())
    }

    /// The words selected put at the paper's box, and its conversation shown, as from a PDF.
    private func quote() async {
        guard let picked = await session.web.selected() else { return }
        guard let takes = model.takes else {
            if model.hello == nil { said = String(localized: "电脑还没有回话，稍后再试。") } else { tooOld = true }
            return
        }
        let passage = Passage(text: picked.text, page: picked.page, last: picked.last, file: session.file)
        if let why = model.quoting.add(.passage(passage), library: target.library, paper: target.paper, takes: takes) { said = why; return }
        openPaperTalk(router, library: target.library, paper: target.paper, title: target.title)
    }
}

/// The book shared under the paper's title, not the name the cache keeps it by.
struct SharedEPUB: Transferable {
    let url: URL
    let title: String

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(exportedContentType: .epub) { shared in
            let folder = URL.temporaryDirectory.appending(path: "epub-share", directoryHint: .isDirectory)
            try? FileManager.default.removeItem(at: folder)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let copy = folder.appending(path: String(OutboxStore.safeName(shared.title.isEmpty ? "book" : shared.title).prefix(60)) + ".epub")
            try FileManager.default.copyItem(at: shared.url, to: copy)
            return SentTransferredFile(copy)
        }
    }
}
