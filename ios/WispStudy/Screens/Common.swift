import SwiftUI
import UniformTypeIdentifiers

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

    /// A screen that parts itself at a fold across it, what is looked at above and what is touched below (`Crossed`):
    /// on a phone half open and upright it has both halves, the list out of the way.
    var halves: Bool {
        switch self {
        case .podcast, .screening: true
        default: false
        }
    }
}

/// The hinge of a screen that folds, as the system says it (`UIHingeInteraction`): no angle, no place.
enum Hinge: Equatable {
    /// One glass, an earlier system, or the phone closed.
    case none, half, open
}

/// How the window stands on a screen that folds (design.md 132: what can stand beside a fold is not drawn across it).
enum Fold: Equatable {
    /// One glass, the phone closed, or open flat and upright (a page of a PDF nearly the whole screen).
    case none
    /// The fold runs from top to bottom, `at` across the window: two columns meet there.
    case columns(at: CGFloat)
    /// The phone half open and upright, one half standing and one lying, the fold `at` down the window: two layers
    /// meet there, what is looked at above and what is touched below.
    case layers(at: CGFloat)

    /// `frame` is what is laid out, in the window; `trailing` and `bottom` what the window has beyond it (the bars a
    /// folding phone has at its side; the home indicator, and the keyboard while it is up, which is why the way the
    /// fold runs is read off the window and not off what is laid out). The fold is the middle of the screen; where
    /// it stands is said in the window's own space (`.global`), the one a screen inside a navigation stack can
    /// measure itself in (a named space of the shell's does not reach in there).
    static func of(_ hinge: Hinge, frame: CGRect, trailing: CGFloat, bottom: CGFloat) -> Fold {
        let window = CGSize(width: frame.maxX + trailing, height: frame.maxY + bottom)
        switch hinge {
        case .none: return .none
        case .half, .open:
            if window.width > window.height { return .columns(at: window.width / 2) }
            return hinge == .half ? .layers(at: window.height / 2) : .none
        }
    }

    var layered: Bool { if case .layers = self { true } else { false } }
    var inColumns: Bool { if case .columns = self { true } else { false } }
}

/// How many panes the window gives the stack: a phone's one, a list and what it opened, or that with room to spare
/// for a PDF beside the conversation that opened it.
enum Panes {
    case one, two, wide

    /// A large screen: regular both ways (an iPad, not an iPad's narrow window beside another app, which is compact
    /// across, nor an iPhone on its side, compact up and down even where it is regular across) and 700 points wide or
    /// more. Not the height: the keyboard takes about half of an iPad's on its side, and a height measured under it
    /// made the panes one stack whenever the person typed a question.
    /// A screen that folds, open on its side, is wide whatever is left of its width beside the bars at its side (866 of
    /// an iPhone Duo's 951 points): its two halves are two columns, a conversation and its PDF as well as a list and
    /// a paper. Half open and upright its halves are two layers, however wide.
    static func of(width: CGFloat, regular: Bool, fold: Fold = .none) -> Panes {
        if fold.layered { return .wide }
        guard regular, width >= 700 else { return .one }
        return width < 900 && fold == .none ? .two : .wide
    }

    /// How wide the list, and a PDF beside what opened it, stand in a window `width` wide; the column between them has
    /// what is left. On a screen that folds (`hinge`: where its fold stands, from the left edge of that width) two
    /// columns meet at the fold, each as wide as the phone closed; an iPad has one glass, and gives a PDF the more:
    /// 55% of the window, or, with the list there too (`three`), of what the list leaves.
    static func widths(of width: CGFloat, hinge: CGFloat?, three: Bool = false) -> (list: CGFloat, sight: CGFloat) {
        if let hinge, hinge > 0, hinge < width { return (hinge, width - hinge) }
        let list = min(max(width * 0.36, 320), 400)
        return (list, (three ? width - list : width) * 0.55)
    }

    /// The least width three columns stand side by side at: each then no narrower than a phone (an iPad mini or an
    /// 11-inch on its side, not a 13-inch upright).
    static let threeWide: CGFloat = 1100

    /// How many columns the window has room for: three on one glass wide enough, else two. A screen that folds has
    /// two halves, however wide.
    static func room(_ panes: Panes, width: CGFloat, fold: Fold) -> Int {
        panes == .wide && fold == .none && width >= threeWide ? 3 : 2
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
    /// For a paper: it has a PDF, which comes with it where a PDF was being read beside the list (`Router.push`).
    var pdf = false
    @ViewBuilder let label: () -> Label
    @Environment(\.inList) private var inList
    @Environment(Router.self) private var router

    init(_ route: Route, pdf: Bool = false, @ViewBuilder label: @escaping () -> Label) {
        self.route = route
        self.pdf = pdf
        self.label = label
    }

    var body: some View {
        if inList && route.opened {
            let open = router.isOpen(route)
            Button { router.push(route, fromList: true, pdf: pdf) } label: {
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

/// A column of a large screen, from the left: the list, what it opened, and the PDF or figure a conversation opened,
/// beside it.
enum Column: Int, Hashable {
    case list, opened, sight
}

/// A column's sign: the window in its columns (`cells`), the one meant filled. In the column's own bar it puts the
/// column away; put away (`hidden`), it stands in the bar of the column next to it, on the side it comes back on, and
/// brings it back.
struct PaneSign: Equatable, Identifiable {
    let column: Column
    let cells: Int
    let hidden: Bool
    /// The columns stand one over the other, the first lowest (`Fold.layers`).
    var layered = false
    var id: Column { column }

    var label: LocalizedStringKey {
        switch (column, layered) {
        case (.list, _): hidden ? "显示列表" : "收起列表"
        case (.opened, false): hidden ? "显示左边一栏" : "收起这一栏"
        case (.sight, false): hidden ? "显示右边一栏" : "收起这一栏"
        case (.opened, true): hidden ? "显示下面一层" : "收起这一层"
        case (.sight, true): hidden ? "显示上面一层" : "收起这一层"
        }
    }

    /// The window in its columns or its layers, this one filled: the system's own drawings of it.
    var symbol: String {
        switch (cells, column, layered) {
        case (3, .list, false): "rectangle.leadingthird.inset.filled"
        case (3, .opened, _): "rectangle.center.inset.filled"
        case (3, .sight, false): "rectangle.trailingthird.inset.filled"
        case (_, .list, false): "rectangle.leadinghalf.inset.filled"
        case (_, _, false): "rectangle.trailinghalf.inset.filled"
        case (3, .list, true): "rectangle.bottomthird.inset.filled"
        case (3, .sight, true): "rectangle.topthird.inset.filled"
        case (_, .list, true): "rectangle.bottomhalf.inset.filled"
        case (_, _, true): "rectangle.tophalf.inset.filled"
        }
    }

    var tag: String {
        switch column {
        case .list: "toggle-list"
        case .opened: "toggle-under"
        case .sight: "toggle-sight"
        }
    }
}

/// The signs in the bar of a column of a large screen (design.md, 131): no cross, one kind of button, a sign for each
/// column. Nothing put away is closed: it stays on the stack and comes back as it was.
struct PaneSigns: ViewModifier {
    let column: Column
    @Environment(Router.self) private var router

    init(_ column: Column) { self.column = column }

    func body(content: Content) -> some View {
        let signs = router.signs(of: column, in: router.panes)
        // An item each, as a bar's own buttons are: a folding phone stands those in the column at its side, where they
        // stay while the page is read; a group of them was left beside the title and went away with it.
        content.toolbar {
            if let sign = signs.leading.first {
                ToolbarItem(placement: .topBarLeading) { button(sign) }
            }
            if signs.leading.count > 1 {
                ToolbarItem(placement: .topBarLeading) { button(signs.leading[1]) }
            }
            if let sign = signs.trailing.first {
                ToolbarItem(placement: .topBarTrailing) { button(sign) }
            }
        }
    }

    private func button(_ sign: PaneSign) -> some View {
        Button { withAnimation(.snappy(duration: 0.25)) { router.toggle(sign.column, in: router.panes) } } label: { Image(systemName: sign.symbol) }
            .accessibilityLabel(Text(sign.label))
            .accessibilityIdentifier(sign.tag)
    }
}

/// A screen that parts itself at the fold of a phone half open and upright: `content` is given how far down the
/// screen the fold crosses it, or nil when it does not (one glass, the phone open flat, or the screen wholly in one
/// half). Above the fold stands what is looked at, below it what is touched.
struct Crossed<Content: View>: View {
    @ViewBuilder let content: (CGFloat?) -> Content
    @Environment(Router.self) private var router
    @State private var frame = CGRect.zero

    var body: some View {
        content(line)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame = $0 }
    }

    /// Not when the fold only just touches the screen: neither part would have room.
    private var line: CGFloat? {
        guard case .layers(let fold) = router.fold, fold - frame.minY > 120, frame.maxY - fold > 120 else { return nil }
        return fold - frame.minY
    }
}

/// What a screen keeps for as long as its route is on the stack, however the stack is drawn (`Router.keep`): an answer
/// coming in, the PDF open and the line read. A phone that folds draws the same stack in one pane closed and in several
/// open, in views made anew each time, and a column put away is not drawn at all; what is kept here is there after.
@MainActor
protocol Stacked: AnyObject {
    /// The route left the stack: what runs for it stops.
    func left()
}

/// A screen drawn with what the stack keeps for its route. The view holds on to it once it has it, so that a screen on
/// its way out (its route already off the stack) still shows what it showed.
struct OnStack<Value: Stacked, Content: View>: View {
    let route: Route
    let make: @MainActor () -> Value
    @ViewBuilder let content: (Value) -> Content
    @Environment(Router.self) private var router
    @State private var held: Value?

    init(_ route: Route, make: @escaping @MainActor () -> Value, @ViewBuilder content: @escaping (Value) -> Content) {
        self.route = route
        self.make = make
        self.content = content
    }

    var body: some View {
        let value = held ?? router.keep(route, make)
        content(value).onAppear { if held == nil { held = value } }
    }
}

/// The paper's main text among the files `get_paper` lists, as the desk has it: the first full text that is a PDF or
/// an EPUB, the one its citations count pages by; without one the first PDF, then the first EPUB.
func mainFile(_ record: JSON) -> JSON? {
    let files = record["files"].array
    let isPDF: (JSON) -> Bool = { $0["format"].text == "pdf" }
    return files.first { $0["kind"].text == "fulltext" && (isPDF($0) || isEPUB($0)) } ?? files.first(where: isPDF) ?? files.first(where: isEPUB)
}

func isEPUB(_ file: JSON) -> Bool { file["format"].text == "epub" }

/// A PDF or an EPUB to open: a file of a paper, at a page, with a quotation to find on it.
struct PDFTarget: Hashable {
    var library: String
    var paper: String
    var file: String
    var title: String = ""
    var page: Int = 0
    var quote: String = ""
    /// `file` is an EPUB. Where `file` is empty the screen finds out which it is.
    var epub = false
}

/// The one stack of the shelf. On a large screen it is drawn as two stacks side by side ([Panes]): the routes before
/// the first `opened` one are the list on the left, and from that one on the pane on the right.
@MainActor
@Observable
final class Router {
    var path: [Route] = [] {
        didSet {
            // Nothing open on the right: the list put away comes back, for the next paper opened as well.
            if listHidden && split >= path.count { listHidden = false }
            // Asked for beside one screen, not beside the next: a screen that parts itself at the fold opens with both halves.
            if oldValue.last != path.last { listCalled = false }
            if !paired { openedHidden = false; sightHidden = false }
            if split < path.count, case .pdf = path[path.count - 1] {} else if split < path.count, case .paper = path[path.count - 1] {} else { reading = false }
            for (route, held) in kept where !path.contains(route) {
                kept[route] = nil
                held.left()
            }
        }
    }
    /// Set by the shell from the window's size.
    var panes = Panes.one
    /// Set by the shell: the hinge of the screen the window is on, and how the window stands to its fold.
    var hinge = Hinge.none
    var fold = Fold.none
    /// The list asked for by its sign while a screen that parts itself at the fold has both halves (`Route.halves`).
    private var listCalled = false
    /// Set by the shell: how many columns the window has room for (`Panes.room`).
    var room = 2
    /// A PDF was read beside the list when it last opened a paper: the next paper with one brings its own (`push`).
    @ObservationIgnored private var reading = false
    /// The list on the left put away by the person, so what it opened (a PDF most of all) has the width. It comes back
    /// by the same sign, and whenever nothing is open on the right.
    var listHidden = false
    /// Of a conversation and the PDF or figure beside it, the one put away by the person, so the other has its room.
    /// It stays on the stack and comes back by the same sign; one of the two always stays.
    private(set) var openedHidden = false
    private(set) var sightHidden = false
    /// What the screens keep, by their routes, while these are on the stack.
    @ObservationIgnored private var kept: [Route: any Stacked] = [:]

    /// What the screen of `route` keeps, made the first time it is asked for.
    func keep<Value: Stacked>(_ route: Route, _ make: @MainActor () -> Value) -> Value {
        if let held = kept[route] as? Value { return held }
        let made = make()
        // A screen on its way out asks too: what is made for it then is not kept.
        if path.contains(route) { kept[route] = made }
        return made
    }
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

    /// The stack ends in a PDF or a figure and the screen that opened it, whether or not the window has the room to
    /// draw them side by side. With room for two columns that screen is a conversation, the one thing read with its
    /// PDF in view; with room for three it is whatever opened it, a paper as well, since the list stays beside them.
    private var paired: Bool {
        path.count >= split + 2 && path[path.count - 1].sight && (room >= 3 || path[path.count - 2].talk)
    }

    /// A PDF or a figure a column of its own beside what opened it, when the window is wide.
    func beside(in panes: Panes) -> Bool { panes == .wide && paired }

    /// The columns drawn, from the left. A window with room for two (`room`): with a conversation and its PDF both
    /// there the list gives its room up, and has it again when one of them is put away, unless the person put the
    /// list away too. With room for three all three stand, each until the person puts it away.
    func shown(in panes: Panes) -> [Column] {
        guard split < path.count else { return [.list] }
        guard beside(in: panes) else {
            // Half open and upright, a screen that parts itself at the fold has both halves until the list is asked for.
            let whole = fold.layered && path.last?.halves == true && !listCalled
            return listHidden || whole ? [.opened] : [.list, .opened]
        }
        let pair: [Column] = openedHidden ? [.sight] : sightHidden ? [.opened] : [.opened, .sight]
        return listHidden || pair.count + 1 > room ? pair : [.list] + pair
    }

    /// The sign of `column` touched: the column put away, or brought back. A list brought back where two columns
    /// already stand comes in on its side and the far one, the PDF, goes off on the other, as a window two columns
    /// wide moved over the three.
    func toggle(_ column: Column, in panes: Panes) {
        guard split < path.count else { return }
        let shown = shown(in: panes)
        switch column {
        case .list:
            listHidden = shown.contains(.list)
            listCalled = !listHidden
            if !listHidden, shown.count + 1 > room { sightHidden = true }
        case .opened:
            guard beside(in: panes) else { return }
            openedHidden.toggle()
            if openedHidden { sightHidden = false }
        case .sight:
            guard beside(in: panes) else { return }
            sightHidden.toggle()
            if sightHidden { openedHidden = false }
        }
    }

    /// `column` of a conversation and its PDF brought back if it was put away (something was put into it).
    func bring(_ column: Column) {
        if column == .opened, openedHidden { openedHidden = false }
        if column == .sight, sightHidden { sightHidden = false }
    }

    /// The signs in the bar of `column`: its own, which puts it away, while another column could take its room; and
    /// those of the columns away next to it, each on the side it comes back on. The list's sign stands in the bar of
    /// the column next to the list whether the list is there or away, so it is touched at one place both ways, and the
    /// list's own bar, no wider than a phone's and full of the list's own buttons, keeps its title whole.
    func signs(of column: Column, in panes: Panes) -> (leading: [PaneSign], trailing: [PaneSign]) {
        guard split < path.count else { return ([], []) }
        let shown = shown(in: panes)
        let beside = beside(in: panes)
        let cells = beside ? 3 : 2
        func sign(_ column: Column) -> PaneSign { PaneSign(column: column, cells: cells, hidden: !shown.contains(column), layered: fold.layered) }
        switch column {
        case .list:
            return ([], [])
        case .opened:
            guard beside else { return ([sign(.list)], []) }
            return shown.contains(.sight) ? ([sign(.list), sign(.opened)], []) : ([sign(.list)], [sign(.sight)])
        case .sight:
            return shown.contains(.opened) ? ([sign(.sight)], []) : ([sign(.list), sign(.opened)], [])
        }
    }

    /// `route` opened from a screen. On one pane, or from the right pane, it goes on top. From the list of a large
    /// screen a list goes on the left (what was open on the right stays), and what a list opens takes the place of
    /// what was open on the right.
    ///
    /// With room for three columns what is opened changes what the columns show, not how they stand (design.md 131):
    /// beside a PDF, another paper of the list brings its own PDF (`pdf`: it has one).
    func push(_ route: Route, fromList: Bool, pdf: Bool = false) {
        guard panes != .one, fromList else {
            // With room for three the PDF's column stays the PDF's: what a screen opens goes over the screen beside
            // it (a question asked, a cited paper), another PDF or figure in the place of the one there.
            if room >= 3, beside(in: panes) {
                if route.sight { path[path.count - 1] = route } else { path.insert(route, at: path.count - 1) }
                bring(route.sight ? .sight : .opened)
            } else {
                path.append(route)
            }
            return
        }
        if route.opened {
            path = Array(path[..<split]) + (room >= 3 ? beside(route, pdf: pdf) : [route])
        } else {
            path.insert(route, at: split)
        }
    }

    /// What the list opens with room for three columns, as the right side of the stack.
    private func beside(_ route: Route, pdf: Bool) -> [Route] {
        let shown: PDFTarget? = if split < path.count, case .pdf(let target) = path[path.count - 1] { target } else { nil }
        let onPaper = if split < path.count, case .paper = path[path.count - 1] { true } else { false }
        reading = shown != nil || (reading && onPaper)
        switch route {
        case .paper(let library, let paper, let title):
            // The paper whose PDF is open: its record comes back beside the PDF, which stays where it is read.
            if let shown, shown.library == library, shown.paper == paper {
                if openedHidden { openedHidden = false }
                return [route, .pdf(shown)]
            }
            return reading && pdf ? [route, .pdf(PDFTarget(library: library, paper: paper, file: "", title: title))] : [route]
        case .pdf(let target):
            // A mark in a list of notes, with a PDF beside: its PDF takes the PDF's place and its paper the paper's.
            return shown != nil && paired ? [.paper(library: target.library, paper: target.paper, title: target.title), route] : [route]
        default:
            return [route]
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

    /// The right stack going back or opening something. With room for two columns the PDF beside goes with the
    /// change. With room for three it stays beside whatever the column next to it shows now, unless that column opened
    /// another PDF or figure, which takes its place.
    func setRest(_ rest: [Route]) {
        guard split < path.count else { return }
        let stays = room >= 3 && panes == .wide && paired && rest.last?.sight != true
        path = Array(path[...split]) + rest + (stays ? [path[path.count - 1]] : [])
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

    /// A citation that names a page and no file: the paper's main text, asked for before leaving the answer,
    /// so a paper with none is said where the citation was touched. When the asking fails the PDF's screen
    /// tries again and says why.
    func openFirstPDF(_ link: OpenLink, fromList: Bool = false) async {
        guard !resolving else { return }
        resolving = true
        defer { resolving = false }
        var target = PDFTarget(library: link.library, paper: link.paper, file: "", page: link.page, quote: link.quote)
        if let peer, let record = try? await peer.call("get_paper", ["library": .string(link.library), "paperId": .string(link.paper)]).json {
            guard let main = mainFile(record) else {
                withoutPDF = link
                return
            }
            target.file = main["id"].text
            target.epub = isEPUB(main)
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

/// What the system's paste button hands over, as text. A link may come as an address alone with no text beside it (as
/// some apps copy one), and a `PasteButton` of `String` is then greyed out: the address is taken too.
enum Pasted {
    static let types: [UTType] = [.url, .plainText, .text]

    /// The text of the first item pasted, handed to `then` on the main thread; nothing when it holds none.
    @MainActor static func text(_ providers: [NSItemProvider], then: @escaping @MainActor @Sendable (String) -> Void) {
        guard let provider = providers.first else { return }
        let hand: @Sendable (String?) -> Void = { text in
            guard let text, !text.isEmpty else { return }
            Task { @MainActor in then(text) }
        }
        if provider.canLoadObject(ofClass: String.self) {
            _ = provider.loadObject(ofClass: String.self) { text, _ in hand(text) }
        } else if provider.canLoadObject(ofClass: URL.self) {
            _ = provider.loadObject(ofClass: URL.self) { url, _ in hand(url?.absoluteString) }
        }
    }
}
