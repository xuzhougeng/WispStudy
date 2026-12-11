import SwiftUI

struct RootView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Group {
            if let peer = model.peer, model.mode != .welcome {
                ShellView(peer: peer)
                    .id(ObjectIdentifier(peer))
            } else {
                WelcomeView()
            }
        }
        .alert("和这台电脑配对？", isPresented: offered, presenting: model.offeredLink) { link in
            Button("配对") { model.pair(link); model.offeredLink = nil }
            Button("取消", role: .cancel) { model.offeredLink = nil }
        } message: { link in
            Text("配对之后，这部手机可以读「\(link.name.isEmpty ? link.relay.host() ?? "" : link.name)」上的文献库，也可以向那里的助手提问。")
        }
    }

    private var offered: Binding<Bool> {
        Binding { model.offeredLink != nil } set: { if !$0 { model.offeredLink = nil } }
    }
}

/// The app with a computer, or with the demo: the shelf and everything under it, one stack.
struct ShellView: View {
    let peer: any Peer
    @Environment(AppModel.self) private var model
    @State private var router: Router

    init(peer: any Peer) {
        self.peer = peer
        _router = State(initialValue: Router(peer: peer))
    }

    var body: some View {
        // The banner stands above the stack, so the stack's bar and its buttons are laid out under it.
        VStack(spacing: 0) {
            if peer.isDemo { DemoBanner { model.leaveDemo() } }
            OfflineBanner(peer: peer)
            stack
        }
        .environment(\.peer, peer)
        .environment(router)
        // 接力: a notice tapped opens where it leads, over whatever was open; the conversation on screen is known so
        // that a notice about it is not shown.
        .onAppear { openNotice() }
        .onChange(of: model.notices.toOpen) { openNotice() }
        .onAppear { openSearched() }
        .onChange(of: model.searched) { openSearched() }
        // 待发箱's notification tapped.
        .onAppear { openOutbox() }
        .onChange(of: model.showOutbox) { openOutbox() }
        // A file opened in the app, the clipboard's link: the add sheet, with a choice of library.
        .sheet(item: Binding { model.incoming } set: { model.incoming = $0 }) { incoming in
            AddPaperSheet(peer: peer, library: nil, initialText: incoming.text ?? "", initialFile: incoming.file, changed: { _ in }) { route in
                model.incoming = nil
                router.path = [route]
            }
            .environment(model)
        }
        .onChange(of: router.path) { _, path in
            model.notices.showing = Self.conversation(on: path)
            model.notices.showingPaper = Self.paper(on: path)
        }
        .alert("这篇文献没有 PDF", isPresented: Binding { router.withoutPDF != nil } set: { if !$0 { router.withoutPDF = nil } }, presenting: router.withoutPDF) { link in
            Button("看这篇文献") { router.path.append(.paper(library: link.library, paper: link.paper, title: "")) }
            Button("好", role: .cancel) {}
        } message: { _ in
            Text("电脑上的这篇文献没有附 PDF，翻不到引用的那一页。")
        }
    }

    private func openOutbox() {
        guard model.showOutbox else { return }
        model.showOutbox = false
        router.path = [.outbox]
    }

    private func openNotice() {
        guard let notice = model.notices.toOpen else { return }
        model.notices.toOpen = nil
        router.path = Notices.routes(notice)
    }

    /// The paper the top of `path` shows, as `Notices.paperKey` names it.
    static func paper(on path: [Route]) -> String? {
        guard case .paper(let library, let paper, _) = path.last else { return nil }
        return Notices.paperKey(library: library, paper: paper)
    }

    /// A paper found in the system's search: opened over whatever was open, as a notice is. The demo has none.
    private func openSearched() {
        guard let link = model.searched else { return }
        model.searched = nil
        guard !peer.isDemo else { return }
        router.path = [.paper(library: link.library, paper: link.paper, title: "")]
    }

    /// The conversation the top of `path` shows, read or asked in.
    static func conversation(on path: [Route]) -> String? {
        switch path.last {
        case .conversation(_, let id, _): id
        case .assistant(_, _, let conversation, _, _): conversation
        default: nil
        }
    }

    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.verticalSizeClass) private var heightClass

    /// One stack on a phone; on a large screen the list on the left and what it opened on the right, or, when wide
    /// enough, a conversation and the PDF it opened side by side with the list out of the way until the PDF is closed.
    /// The right pane's stack stands at the same place in both, so a conversation keeps its answer when a PDF comes.
    private var stack: some View {
        GeometryReader { geometry in
            let panes = Panes.of(width: geometry.size.width, regular: sizeClass == .regular && heightClass == .regular)
            Group {
                if panes == .one {
                    NavigationStack(path: $router.path) {
                        ShelfView()
                            .navigationDestination(for: Route.self) { Self.screen($0) }
                    }
                } else {
                    panesView(panes, width: geometry.size.width)
                }
            }
            .onAppear { router.panes = panes }
            .onChange(of: panes) { _, now in router.panes = now }
        }
    }

    @ViewBuilder
    private func panesView(_ panes: Panes, width: CGFloat) -> some View {
        let beside = router.beside(in: panes)
        let split = router.split
        let listShown = !beside && !(router.listHidden && split < router.path.count)
        HStack(spacing: 0) {
            if listShown {
                NavigationStack(path: Binding { router.list } set: { router.list = $0 }) {
                    ShelfView()
                        .navigationDestination(for: Route.self) { Self.screen($0) }
                }
                .environment(\.inList, true)
                .frame(width: min(max(width * 0.36, 320), 400))
                .transition(.move(edge: .leading))
                Divider()
            }
            Group {
                if split < router.path.count {
                    let root = router.path[split]
                    NavigationStack(path: Binding { router.rest(in: panes) } set: { router.setRest($0) }) {
                        Self.screen(root)
                            .modifier(ListToggle(shown: !beside))
                            .navigationDestination(for: Route.self) { Self.screen($0).modifier(ListToggle(shown: !beside)) }
                    }
                    .id(root)
                } else {
                    Unopened()
                }
            }
            .frame(maxWidth: .infinity)
            if beside, let sight = router.path.last {
                Divider()
                NavigationStack {
                    Self.screen(sight)
                        .toolbar {
                            ToolbarItem(placement: .topBarLeading) {
                                Button { router.path.removeLast() } label: { Image(systemName: "xmark") }
                                    .accessibilityLabel(Text("关闭"))
                                    .accessibilityIdentifier("close-beside")
                            }
                        }
                }
                .id(sight)
                .frame(width: width * 0.55)
            }
        }
    }

    @ViewBuilder
    static func screen(_ route: Route) -> some View {
        switch route {
        case .library(let id, let name): LibraryView(library: id, name: name)
        case .paper(let library, let paper, let title): PaperView(library: library, paper: paper, title: title)
        case .pdf(let target): PDFScreen(target: target)
        case .assistant(let library, let paper, let conversation, let title, let ask): AssistantView(library: library, paper: paper, conversation: conversation, title: title, ask: ask)
        case .history(let library, let paper, let title): HistoryView(library: library, paper: paper, title: title)
        case .conversation(let library, let id, let paper): ConversationView(library: library, id: id, paper: paper)
        case .figure(let library, let figure): FigureView(library: library, figure: figure)
        case .notes(let scope): NotesView(scope: scope)
        case .podcasts(let library, let title): PodcastsView(library: library, title: title)
        case .podcast(let podcast): PodcastScreen(podcast: podcast)
        case .outbox: OutboxView()
        case .screening(let library, let title): ScreeningView(library: library, title: title)
        }
    }
}

/// The right pane of a large screen with nothing open yet: a quiet line, no more.
private struct Unopened: View {
    var body: some View {
        Text("在左边选一篇文献，它会在这里打开。")
            .font(.callout)
            .foregroundStyle(.secondary)
            .multilineTextAlignment(.center)
            .padding(32)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Palette.paper)
    }
}
