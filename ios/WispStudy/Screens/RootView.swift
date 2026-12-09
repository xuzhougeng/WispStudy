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
            stack
        }
        .environment(\.peer, peer)
        .environment(router)
        // 接力: a notice tapped opens where it leads, over whatever was open; the conversation on screen is known so
        // that a notice about it is not shown.
        .onAppear { openNotice() }
        .onChange(of: model.notices.toOpen) { openNotice() }
        .onChange(of: router.path) { _, path in model.notices.showing = Self.conversation(on: path) }
        .alert("这篇文献没有 PDF", isPresented: Binding { router.withoutPDF != nil } set: { if !$0 { router.withoutPDF = nil } }, presenting: router.withoutPDF) { link in
            Button("看这篇文献") { router.path.append(.paper(library: link.library, paper: link.paper, title: "")) }
            Button("好", role: .cancel) {}
        } message: { _ in
            Text("电脑上的这篇文献没有附 PDF，翻不到引用的那一页。")
        }
    }

    private func openNotice() {
        guard let notice = model.notices.toOpen else { return }
        model.notices.toOpen = nil
        router.path = Notices.routes(notice)
    }

    /// The conversation the top of `path` shows, read or asked in.
    static func conversation(on path: [Route]) -> String? {
        switch path.last {
        case .conversation(_, let id, _): id
        case .assistant(_, _, let conversation, _, _): conversation
        default: nil
        }
    }

    private var stack: some View {
        NavigationStack(path: $router.path) {
            ShelfView()
                .navigationDestination(for: Route.self) { route in
                    switch route {
                    case .library(let id, let name): LibraryView(library: id, name: name)
                    case .paper(let library, let paper, let title): PaperView(library: library, paper: paper, title: title)
                    case .pdf(let target): PDFScreen(target: target)
                    case .assistant(let library, let paper, let conversation, let title, let ask): AssistantView(library: library, paper: paper, conversation: conversation, title: title, ask: ask)
                    case .history(let library, let paper, let title): HistoryView(library: library, paper: paper, title: title)
                    case .conversation(let library, let id, let paper): ConversationView(library: library, id: id, paper: paper)
                    case .figure(let library, let figure): FigureView(library: library, figure: figure)
                    case .notes(let scope): NotesView(scope: scope)
                    }
                }
        }
    }
}
