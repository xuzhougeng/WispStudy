import SwiftUI

enum Palette {
    static let accent = Color("AccentColor")
    /// The grey of a question's bubble.
    static let bubble = Color(uiColor: .secondarySystemFill)
    static let paper = Color(uiColor: .systemBackground)
}

private struct PeerKey: EnvironmentKey {
    static let defaultValue: any Peer = DemoPeer(pace: 0)
}

extension EnvironmentValues {
    /// The peer every screen talks to.
    var peer: any Peer {
        get { self[PeerKey.self] }
        set { self[PeerKey.self] = newValue }
    }
}

/// Where the shelf's stack can go.
enum Route: Hashable {
    case library(id: String, name: String)
    case paper(library: String, paper: String, title: String)
    case pdf(PDFTarget)
    /// `ask` is a question sent as soon as the conversation opens (a quick question of a long press).
    case assistant(library: String, paper: String?, conversation: String?, title: String, ask: String? = nil)
    case history(library: String, paper: String?, title: String)
    case conversation(library: String, id: String, paper: String?)
    case figure(library: String, figure: String)
    case notes(NotesScope)
    /// 播客: the podcasts of a library, or of every library when `library` is nil.
    case podcasts(library: String?, title: String)
    /// A podcast's player.
    case podcast(Podcast)
    /// 待发箱.
    case outbox
    /// 筛选: a library's queue, a paper at a time.
    case screening(library: String, title: String)
}

extension Route {
    /// What a list leads to: on a large screen it stands in the pane on the right of the list (and so does
    /// everything opened from it); the shelf, a library, 笔记, 历史 and 播客 are lists, on the left.
    var opened: Bool {
        switch self {
        case .paper, .pdf, .assistant, .conversation, .figure, .podcast, .screening: true
        case .library, .history, .notes, .podcasts, .outbox: false
        }
    }

    /// A conversation a PDF or a figure can stand beside.
    var talk: Bool {
        switch self {
        case .assistant, .conversation: true
        default: false
        }
    }

    var sight: Bool {
        switch self {
        case .pdf, .figure: true
        default: false
        }
    }
}

/// How many panes the window gives the stack: a phone's one, a list and what it opened, or that with room to spare
/// for a PDF beside the conversation that opened it.
enum Panes {
    case one, two, wide

    /// A large screen: regular both ways (an iPad, not an iPad's narrow window beside another app, which is compact
    /// across, nor an iPhone on its side, compact up and down even where it is regular across) and 700 points wide or
    /// more. Not the height: the keyboard takes about half of an iPad's on its side, and a height measured under it
    /// made the panes one stack whenever the person typed a question.
    static func of(width: CGFloat, regular: Bool) -> Panes {
        guard regular, width >= 700 else { return .one }
        return width < 900 ? .two : .wide
    }
}

private struct InListKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    /// True for the screens of the list on the left of a large screen: what they open takes the right pane.
    var inList: Bool {
        get { self[InListKey.self] }
        set { self[InListKey.self] = newValue }
    }
}

/// A row that opens `route`. In the list of a large screen a route the right pane shows is a button that sends it
/// there, marked while it is open: a `NavigationLink` there pushed it on the list's own stack first, so the list slid
/// away and back before the right pane changed. Anywhere else it is a `NavigationLink`.
struct RouteLink<Label: View>: View {
    let route: Route
    @ViewBuilder let label: () -> Label
    @Environment(\.inList) private var inList
    @Environment(Router.self) private var router

    init(_ route: Route, @ViewBuilder label: @escaping () -> Label) {
        self.route = route
        self.label = label
    }

    var body: some View {
        if inList && route.opened {
            let open = router.isOpen(route)
            Button { router.push(route, fromList: true) } label: {
                HStack(spacing: 8) {
                    label().frame(maxWidth: .infinity, alignment: .leading)
                    Image(systemName: "chevron.right")
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(.tertiary)
                        .accessibilityHidden(true)
                }
                .contentShape(Rectangle())
            }
            .foregroundStyle(.primary)
            .listRowBackground(open ? Palette.accent.opacity(0.14) : nil)
            .accessibilityAddTraits(open ? .isSelected : [])
        } else {
            NavigationLink(value: route, label: label)
        }
    }
}

/// The button in the right pane's bar of a large screen that puts the list away and brings it back.
/// Not there while a PDF stands beside a conversation, which has put the list away by itself.
struct ListToggle: ViewModifier {
    let shown: Bool
    @Environment(Router.self) private var router

    func body(content: Content) -> some View {
        content.toolbar {
            if shown {
                ToolbarItem(placement: .topBarLeading) {
                    Button { withAnimation(.snappy(duration: 0.25)) { router.listHidden.toggle() } } label: { Image(systemName: "sidebar.left") }
                        .accessibilityLabel(router.listHidden ? Text("显示列表") : Text("收起列表"))
                        .accessibilityIdentifier("toggle-list")
                }
            }
        }
    }
}

/// A PDF to open: a file of a paper, at a page, with a quotation to find on it.
struct PDFTarget: Hashable {
    var library: String
    var paper: String
    var file: String
    var title: String = ""
    var page: Int = 0
    var quote: String = ""
}

/// The one stack of the shelf. On a large screen it is drawn as two stacks side by side ([Panes]): the routes before
/// the first `opened` one are the list on the left, and from that one on the pane on the right.
@MainActor
@Observable
final class Router {
    var path: [Route] = [] {
        // Nothing open on the right: the list put away comes back, for the next paper opened as well.
        didSet { if listHidden && split >= path.count { listHidden = false } }
    }
    /// Set by the shell from the window's size.
    var panes = Panes.one
    /// The list on the left put away by the person, so what it opened (a PDF most of all) has the width. It comes back
    /// by the same button, and whenever nothing is open on the right.
    var listHidden = false
    /// The routes of the list's rows that open something on the right: the one open there is marked in the list.
    func isOpen(_ route: Route) -> Bool { split < path.count && path[split] == route }
    /// A citation into a paper the computer holds no PDF of: said where it was touched, not on a page of its own.
    var withoutPDF: OpenLink?
    @ObservationIgnored private let peer: (any Peer)?
    @ObservationIgnored private var resolving = false

    init(peer: (any Peer)? = nil) {
        self.peer = peer
    }

    /// Where the right pane's routes begin: the first a list opened, or the end when nothing is open.
    var split: Int { path.firstIndex(where: \.opened) ?? path.count }

    /// A PDF or a figure a conversation opened, drawn beside it when the window is wide.
    func beside(in panes: Panes) -> Bool {
        panes == .wide && path.count >= split + 2 && path[path.count - 1].sight && path[path.count - 2].talk
    }

    /// `route` opened from a screen. On one pane, or from the right pane, it goes on top. From the list of a large
    /// screen a list goes on the left (what was open on the right stays), and what a list opens takes the place of
    /// what was open on the right.
    func push(_ route: Route, fromList: Bool) {
        guard panes != .one, fromList else { path.append(route); return }
        if route.opened {
            path = Array(path[..<split]) + [route]
        } else {
            path.insert(route, at: split)
        }
    }

    /// The left stack's path: a link there that opens a paper (or anything `opened`) sends it to the right pane,
    /// in place of what was open there; a list pushed or popped there leaves the right pane as it is.
    var list: [Route] {
        get { Array(path[..<split]) }
        set {
            if newValue.contains(where: \.opened) {
                path = newValue
            } else {
                path = newValue + Array(path[split...])
            }
        }
    }

    /// The right stack's path over its first screen, without the PDF beside the conversation when there is one.
    func rest(in panes: Panes) -> [Route] {
        guard split < path.count else { return [] }
        return Array(path[(split + 1)..<(beside(in: panes) ? path.count - 1 : path.count)])
    }

    /// The right stack going back or opening something: the PDF beside goes with the change.
    func setRest(_ rest: [Route]) {
        guard split < path.count else { return }
        path = Array(path[...split]) + rest
    }

    /// A citation touched in an answer: the paper's PDF at the page, or the paper when it names no page. Beside a
    /// conversation it takes the place of the PDF or figure open there, so closing it is back to the list.
    func open(_ link: OpenLink) {
        if beside(in: panes) { path.removeLast() }
        if !link.figure.isEmpty {
            path.append(.figure(library: link.library, figure: link.figure))
        } else if !link.file.isEmpty {
            path.append(.pdf(PDFTarget(library: link.library, paper: link.paper, file: link.file, page: link.page, quote: link.quote)))
        } else if link.page > 0 {
            Task { await openFirstPDF(link) }
        } else {
            path.append(.paper(library: link.library, paper: link.paper, title: ""))
        }
    }

    /// A citation that names a page and no file: the paper's first PDF, asked for before leaving the answer,
    /// so a paper with none is said where the citation was touched. When the asking fails the PDF's screen
    /// tries again and says why.
    func openFirstPDF(_ link: OpenLink, fromList: Bool = false) async {
        guard !resolving else { return }
        resolving = true
        defer { resolving = false }
        var target = PDFTarget(library: link.library, paper: link.paper, file: "", page: link.page, quote: link.quote)
        if let peer, let record = try? await peer.call("get_paper", ["library": .string(link.library), "id": .string(link.paper)]).json {
            guard let pdf = record["files"].array.first(where: { $0["format"].text == "pdf" }) else {
                withoutPDF = link
                return
            }
            target.file = pdf["id"].text
            target.title = record["title"].text
        }
        push(.pdf(target), fromList: fromList)
    }
}

/// What a screen has from the computer: nothing yet, the answer, or why there is none.
enum Load<Value> {
    case loading
    case loaded(Value)
    case failed(PeerError)

    var value: Value? { if case .loaded(let v) = self { v } else { nil } }
}

extension Load {
    @MainActor static func of(_ work: @MainActor () async throws -> Value) async -> Load<Value> {
        do { return .loaded(try await work()) } catch let error as PeerError { return .failed(error) } catch is CancellationError { return .loading } catch { return .failed(PeerError(code: .failed, message: error.localizedDescription)) }
    }
}

/// The body of a screen that loads: a spinner, the content, or what went wrong with a way to try again.
struct Loaded<Value, Content: View>: View {
    let load: Load<Value>
    let retry: () async -> Void
    @ViewBuilder let content: (Value) -> Content

    var body: some View {
        switch load {
        case .loading:
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        case .loaded(let value):
            content(value)
        case .failed(let error):
            FailedView(error: error, retry: retry)
        }
    }
}

struct FailedView: View {
    let error: PeerError
    let retry: () async -> Void

    var body: some View {
        ContentUnavailableView {
            Label(title, systemImage: symbol)
        } description: {
            Text(verbatim: error.message)
        } actions: {
            if error.mayPass {
                Button("再试一次") { Task { await retry() } }
                    .buttonStyle(.bordered)
            }
        }
    }

    private var title: LocalizedStringKey {
        switch error.code {
        case .away: "电脑不在"
        case .offline: "连不上"
        case .notFound: "找不到了"
        case .refused: "电脑没有答应"
        case .busy: "电脑正忙"
        case .appTooOld: "需要更新应用"
        case .unpaired: "已取消配对"
        default: "没能读到"
        }
    }

    private var symbol: String {
        switch error.code {
        case .away: "desktopcomputer.trianglebadge.exclamationmark"
        case .offline: "network.slash"
        case .notFound: "questionmark.folder"
        case .appTooOld: "arrow.down.app"
        default: "exclamationmark.triangle"
        }
    }
}

/// A dot and a word for whether the computer is there.
struct PresenceBadge: View {
    let presence: Presence
    let name: String

    var body: some View {
        HStack(spacing: 6) {
            Circle().fill(color).frame(width: 7, height: 7)
            Text(verbatim: name.isEmpty ? String(localized: "电脑") : name)
                .lineLimit(1)
            Text(word).foregroundStyle(.secondary)
        }
        .font(.footnote)
        .accessibilityElement(children: .combine)
    }

    private var color: Color {
        switch presence {
        case .here: .green
        case .connecting: .gray
        case .away: .orange
        case .offline, .unpaired: .red
        }
    }

    private var word: LocalizedStringKey {
        switch presence {
        case .here: "在线"
        case .connecting: "连接中"
        case .away: "不在"
        case .offline: "连不上"
        case .unpaired: "已取消配对"
        }
    }
}

/// The 演示 banner over every screen of the demo, with the way out.
struct DemoBanner: View {
    let leave: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Text("演示")
                .font(.footnote.weight(.semibold))
                .padding(.horizontal, 7).padding(.vertical, 2)
                .background(Capsule().fill(Palette.accent.opacity(0.18)))
                .foregroundStyle(Palette.accent)
            Text("文献和回答都是示例，没有连着电脑。")
                .font(.footnote)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button("离开", action: leave)
                .font(.footnote.weight(.medium))
                .accessibilityIdentifier("leave-demo")
        }
        // The banner stands over every screen: it grows with the text size only so far, and says all of itself.
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .padding(.horizontal, 16).padding(.vertical, 6)
        .background(.bar)
        .overlay(alignment: .bottom) { Divider() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("demo-banner")
    }
}

/// The labels of stored values, as the desktop shows them (model.rs).
enum Labels {
    static func reading(_ key: String) -> LocalizedStringKey? {
        switch key { case "unread": "未读"; case "skimmed": "已浏览"; case "read": "已精读"; default: nil }
    }
    static func screening(_ key: String) -> LocalizedStringKey? {
        switch key { case "pending": "待判断"; case "included": "纳入"; case "uncertain", "excluded": "不确定"; case "irrelevant": "排除"; default: nil }
    }
    static func publication(_ key: String) -> LocalizedStringKey? {
        switch key { case "preprint": "预印本"; case "published": "正式发表"; case "unpublished": "未发表"; default: nil }
    }
    static func mark(_ kind: String) -> LocalizedStringKey {
        switch kind { case "highlight": "高亮"; case "underline": "下划线"; case "box": "方框"; case "note": "便签"; case "text": "文本框"; case "cut": "截图"; default: "标注" }
    }
    static func markSymbol(_ kind: String) -> String {
        switch kind { case "highlight": "highlighter"; case "underline": "underline"; case "box": "square.dashed"; case "note": "note.text"; case "text": "character.textbox"; case "cut": "scissors"; default: "pencil.tip" }
    }
}

extension String {
    /// A date of the tools (`2026-12-08T11:59:48.034Z`) as the phone shows it.
    var shownDate: String {
        let parser = ISO8601DateFormatter()
        parser.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        guard let date = parser.date(from: self) ?? ISO8601DateFormatter().date(from: self) else { return self }
        return date.formatted(date: .abbreviated, time: .shortened)
    }

    /// The same, as how long ago (「3 分钟前」).
    var shownAgo: String {
        let parser = ISO8601DateFormatter()
        parser.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        guard let date = parser.date(from: self) ?? ISO8601DateFormatter().date(from: self) else { return self }
        return date.formatted(.relative(presentation: .named))
    }
}
