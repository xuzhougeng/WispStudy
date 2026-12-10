import SwiftUI

/// The line over every screen while the computer cannot be reached and what is shown is what the phone saw last; and,
/// while 留着离线看 runs, how far it is. Nothing while the computer is there and nothing is being kept. When the computer
/// comes back, the shelf is asked again, so that the fresh libraries take the kept ones' place.
struct OfflineBanner: View {
    let peer: any Peer
    @Environment(AppModel.self) private var model
    @State private var keptShown = false
    private let keeper = OfflineKeeper.shared

    var body: some View {
        VStack(spacing: 0) {
            if away && (keptShown || model.hello != nil) {
                line(symbol: "clock.arrow.circlepath", text: Text("电脑不在，这是上次看到的"))
                    .accessibilityIdentifier("offline-banner")
            }
            switch keeper.state {
            case .idle: EmptyView()
            case .keeping(let done, let of):
                line(symbol: "arrow.down.circle", text: of > 0 ? Text("正在存下来离线看 · \(done) / \(of) 篇") : Text("正在存下来离线看…")) {
                    Button("停止") { keeper.stop() }
                        .font(.footnote.weight(.medium))
                }
                .accessibilityIdentifier("keeping")
            case .finished(let count):
                line(symbol: "checkmark.circle", text: Text("存好了 \(count) 篇，电脑不在时也能看"))
            case .needsWiFi:
                line(symbol: "wifi.slash", text: Text("连着 Wi‑Fi 时才存，现在没有 Wi‑Fi"))
            case .stopped(let why):
                line(symbol: "exclamationmark.circle", text: Text("没有存完：\(why)"))
            }
        }
        .animation(.default, value: keeper.state)
        .animation(.default, value: away)
        .onReceive(NotificationCenter.default.publisher(for: OfflineShelf.served)) { note in
            if let shelf = note.object as? OfflineShelf, shelf === peer.offlineShelf { keptShown = true }
        }
        .onChange(of: model.presence) { _, now in
            guard now == .here, keptShown else { return }
            keptShown = false
            Task { await model.sayHello() }
        }
    }

    private var away: Bool { !peer.isDemo && (model.presence == .away || model.presence == .offline) }

    private func line(symbol: String, text: Text, @ViewBuilder trailing: () -> some View = { EmptyView() }) -> some View {
        HStack(spacing: 8) {
            Image(systemName: symbol)
                .font(.footnote)
                .foregroundStyle(.secondary)
                .accessibilityHidden(true)
            text
                .font(.footnote)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
            trailing()
        }
        // As the demo's banner: it grows with the text size only so far.
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .padding(.horizontal, 16).padding(.vertical, 6)
        .background(.bar)
        .overlay(alignment: .bottom) { Divider() }
        .accessibilityElement(children: .combine)
    }
}

/// 留着离线看 in a paper's or a library's long-press menu, and 不再留着离线看 once it is kept: a paper offers one or
/// the other; a library kept offers both, since keeping it again fetches what came since. Not in the demo, which has
/// everything on the phone already.
struct KeepOfflineButton: View {
    let library: String
    var paper: String? = nil
    @Environment(\.peer) private var peer
    private let keeper = OfflineKeeper.shared

    var body: some View {
        if !peer.isDemo {
            let kept = keeper.isKept(library: library, paper: paper, peer: peer)
            if !kept || paper == nil {
                Button {
                    if let paper { keeper.keep(library: library, paperId: paper, peer: peer) } else { keeper.keep(library: library, peer: peer) }
                } label: { Label("留着离线看", systemImage: "arrow.down.circle") }
            }
            if kept {
                Button { keeper.letGo(library: library, paper: paper, peer: peer) } label: { Label("不再留着离线看", systemImage: "icloud.slash") }
            }
        }
    }
}
