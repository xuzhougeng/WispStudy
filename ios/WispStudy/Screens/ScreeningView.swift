import SwiftUI

/// 筛选 on the phone (docs/dev/mobile.md, "筛选 on the phone"): the computer's queue, one paper at a time, decided by a
/// tap or a swipe. A decision shows the next paper at once and goes to the computer behind it, in order; one that
/// does not arrive brings its paper back with the reason. The decisions of a visit are one write of 筛选记录 on the
/// computer (the face 手机), so 撤销 takes the last back, here or in the window.
@MainActor
@Observable
final class Screening {
    /// A decision made here: the paper as it was shown, and what it became.
    struct Decided {
        var paper: JSON
        var status: String
    }

    let library: String
    @ObservationIgnored private let peer: any Peer
    var goal = ""
    /// The papers still to decide that the phone holds, the one on show first.
    var queue: [JSON] = []
    /// How many papers wait on the computer, this visit's unsent decisions taken off.
    var total = 0
    /// The parts of the queue (`screening::group`) with their counts, as the computer last said them.
    var counts: [String: Int] = [:]
    /// The part shown; empty for all.
    var group = ""
    var load: Load<Void> = .loading
    /// What this visit decided, the last last: what 撤销 takes back and the end sums up.
    var decided: [Decided] = []
    /// Why the last decision did not arrive, shown over the card until the next one.
    var failure: String?
    /// A decision or its taking back is on its way: 撤销 waits for it.
    var sending: Bool { inFlight || !waiting.isEmpty }
    @ObservationIgnored private var write: Int?
    /// Decisions still to send, in the order made.
    @ObservationIgnored private var waiting: [Decided] = []
    private var inFlight = false
    /// The computer has no more papers than the phone holds.
    private var exhausted = false
    @ObservationIgnored private var fetching = false

    init(library: String, peer: any Peer) {
        self.library = library
        self.peer = peer
    }

    var current: JSON? { queue.first }
    /// Nothing left to show: not a page still on its way.
    var ended: Bool { queue.isEmpty && (exhausted || total == 0) }

    /// The first page of the queue, of the part chosen.
    func start() async {
        exhausted = false
        let fresh = await Load.of { try await self.page(offset: 0) }
        switch fresh {
        case .loaded(let answer):
            queue = answer["papers"].array
            take(answer)
            exhausted = queue.count >= answer["matching"].int ?? 0
            load = .loaded(())
        case .failed(let error): load = .failed(error)
        case .loading: break
        }
    }

    func show(group: String) async {
        guard group != self.group else { return }
        self.group = group
        load = .loading
        await start()
    }

    /// The person decided on the paper on show.
    func decide(_ status: String) {
        guard let paper = queue.first else { return }
        failure = nil
        queue.removeFirst()
        let made = Decided(paper: paper, status: status)
        decided.append(made)
        waiting.append(made)
        total = max(total - 1, 0)
        let part = paper["group"].text
        if let count = counts[part] { counts[part] = max(count - 1, 0) }
        Task { await send() }
    }

    /// 撤销: the last decision of this visit taken back on the computer, its paper on show again.
    func undo() async {
        guard !sending, let write, let last = decided.last else { return }
        inFlight = true
        defer { inFlight = false }
        do {
            let taken = try await peer.unscreen(library: library, write: write)
            guard let paper = taken.paper else { decided.removeAll(); return }
            let index = decided.lastIndex { $0.paper["id"].text == paper }
            let back = index.map { decided.remove(at: $0).paper } ?? last.paper
            queue.removeAll { $0["id"].text == paper }
            queue.insert(back, at: 0)
            if let left = taken.left { total = left }
            if let part = back["group"].string { counts[part, default: 0] += 1 }
            failure = taken.back ? nil : String(localized: "这一篇之后在电脑上又改过判断，保持现在的样子。")
        } catch let error as PeerError {
            failure = error.message
        } catch {}
    }

    /// The decisions made, sent one at a time in the order made: each names the write the first went into.
    private func send() async {
        guard !inFlight else { return }
        inFlight = true
        defer { inFlight = false }
        while let next = waiting.first {
            do {
                let screened = try await peer.screen(library: library, paper: next.paper["id"].text, status: next.status, write: write)
                write = screened.write ?? write
                waiting.removeFirst()
                if let left = screened.left { total = max(left - waiting.count, 0) }
            } catch {
                // What did not arrive comes back, in the order it was decided, with the reason.
                let unsent = waiting
                waiting.removeAll()
                let ids = Set(unsent.map { $0.paper["id"].text })
                decided.removeAll { ids.contains($0.paper["id"].text) }
                queue.removeAll { ids.contains($0["id"].text) }
                queue.insert(contentsOf: unsent.map(\.paper), at: 0)
                total += unsent.count
                for made in unsent { if let part = made.paper["group"].string { counts[part, default: 0] += 1 } }
                failure = (error as? PeerError)?.message ?? PeerError.away().message
                return
            }
        }
        if queue.count < 6 { Task { await more() } }
    }

    /// The next page, when the phone holds few and every decision has arrived: the computer's queue then begins with
    /// the papers the phone holds. It starts a few papers early, for decisions that arrive while it is on its way (each
    /// takes one out of the computer's queue); what comes twice is passed over by its id.
    private func more() async {
        guard !exhausted, !fetching, waiting.isEmpty, case .loaded = load else { return }
        fetching = true
        defer { fetching = false }
        guard let answer = try? await page(offset: max(queue.count - 3, 0)) else { return }
        let held = Set(queue.map { $0["id"].text } + decided.map { $0.paper["id"].text })
        let fresh = answer["papers"].array.filter { !held.contains($0["id"].text) }
        queue += fresh
        if answer["papers"].array.count < 20 { exhausted = true }
    }

    private func page(offset: Int) async throws -> JSON {
        var args: [String: JSON] = ["library": .string(library), "offset": .number(Double(offset)), "limit": 20]
        if !group.isEmpty { args["group"] = .string(group) }
        return try await peer.call("screening_queue", args).json
    }

    private func take(_ answer: JSON) {
        goal = answer["goal"].text.isEmpty ? answer["topic"].text : answer["goal"].text
        total = answer["total"].int ?? queue.count
        counts = answer["counts"].object.compactMapValues(\.int)
    }

    /// The parts of the queue the menu offers, in the window's order.
    static let groups: [(key: String, label: LocalizedStringKey)] = [("", "全部"), ("included", "建议纳入"), ("uncertain", "建议不确定"), ("irrelevant", "建议排除"), ("differs", "与你的判断不同"), ("stale", "按旧目标的建议"), ("none", "还没有建议")]
}

struct ScreeningView: View {
    let library: String
    let title: String
    @Environment(\.peer) private var peer
    @Environment(Router.self) private var router
    @Environment(\.inList) private var inList
    @State private var screening: Screening?
    /// How far the card was dragged across; a swipe past `reach` decides.
    @State private var drag: CGFloat = 0
    private let reach: CGFloat = 110

    var body: some View {
        Group {
            if let screening {
                Loaded(load: screening.load, retry: { await screening.start() }) { _ in content(screening) }
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task {
            guard screening == nil else { return }
            let made = Screening(library: library, peer: peer)
            screening = made
            await made.start()
        }
        .navigationTitle(Text("筛选"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if let screening {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    Button { Task { await screening.undo() } } label: { Image(systemName: "arrow.uturn.backward") }
                        .disabled(screening.decided.isEmpty || screening.sending)
                        .accessibilityLabel(Text("撤销上一个判断"))
                        .accessibilityIdentifier("screen-undo")
                    Menu {
                        Picker(selection: Binding { screening.group } set: { group in Task { await screening.show(group: group) } }) {
                            ForEach(Screening.groups.filter { $0.key.isEmpty || (screening.counts[$0.key] ?? 0) > 0 || $0.key == screening.group }, id: \.key) { part in
                                if part.key.isEmpty {
                                    Text(part.label).tag(part.key)
                                } else {
                                    Text("\(Text(part.label)) \(screening.counts[part.key] ?? 0)").tag(part.key)
                                }
                            }
                        } label: { EmptyView() }
                    } label: {
                        Image(systemName: screening.group.isEmpty ? "line.3.horizontal.decrease.circle" : "line.3.horizontal.decrease.circle.fill")
                    }
                    .accessibilityLabel(Text("只看一部分"))
                    .accessibilityIdentifier("screen-filter")
                }
            }
        }
        .sensoryFeedback(.selection, trigger: screening?.decided.count ?? 0)
    }

    @ViewBuilder
    private func content(_ screening: Screening) -> some View {
        VStack(spacing: 0) {
            header(screening)
            if let paper = screening.current {
                card(paper, screening)
                    .id(paper["id"].text)
                    .transition(.asymmetric(insertion: .opacity, removal: .opacity))
                buttons(paper, screening)
            } else if screening.ended {
                finished(screening)
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .background(Color(uiColor: .systemGroupedBackground))
    }

    private func header(_ screening: Screening) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                if screening.group.isEmpty {
                    Text("还剩 \(screening.total) 篇").font(.subheadline.weight(.medium))
                } else {
                    Text("这部分还剩 \(screening.counts[screening.group] ?? 0) 篇，共 \(screening.total) 篇").font(.subheadline.weight(.medium))
                }
                if !screening.decided.isEmpty {
                    Text("· 这次判断了 \(screening.decided.count) 篇").font(.subheadline).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
                if screening.sending { ProgressView().controlSize(.mini) }
            }
            if !screening.goal.isEmpty {
                Text("目标：\(screening.goal)").font(.footnote).foregroundStyle(.secondary).lineLimit(2)
            }
            if let failure = screening.failure {
                Label { Text(verbatim: failure) } icon: { Image(systemName: "exclamationmark.triangle.fill") }
                    .font(.footnote)
                    .foregroundStyle(.orange)
                    .accessibilityIdentifier("screen-failure")
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func card(_ paper: JSON, _ screening: Screening) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                suggestion(paper)
                VStack(alignment: .leading, spacing: 6) {
                    Text(verbatim: paper["title"].text.isEmpty ? String(localized: "（无题）") : paper["title"].text)
                        .font(.title3.weight(.semibold))
                        .textSelection(.enabled)
                        .accessibilityIdentifier("screen-title")
                    let byline = [paper["journal"].text, paper["year"].int.map(String.init) ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
                    if !paper["authors"].text.isEmpty {
                        Text(verbatim: paper["authors"].text).font(.footnote).foregroundStyle(.secondary).lineLimit(3)
                    }
                    if !byline.isEmpty { Text(verbatim: byline).font(.footnote).foregroundStyle(.secondary) }
                }
                if paper["abstract"].text.isEmpty {
                    Text("没有摘要。").font(.callout).foregroundStyle(.secondary)
                } else {
                    Text(verbatim: paper["abstract"].text)
                        .font(.callout)
                        .lineSpacing(3)
                        .textSelection(.enabled)
                }
                Button {
                    router.push(.paper(library: library, paper: paper["id"].text, title: paper["title"].text), fromList: inList)
                } label: {
                    Label(paper["fulltext"].text == "stored" ? "打开文献和 PDF" : "打开这篇文献", systemImage: "arrow.up.right.square")
                        .font(.footnote)
                }
                .accessibilityIdentifier("screen-open")
            }
            .padding(16)
            .frame(maxWidth: 640, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .background(Palette.paper, in: RoundedRectangle(cornerRadius: 14))
        .overlay { swipeMark }
        .padding(.horizontal, 12)
        .offset(x: drag)
        .rotationEffect(.degrees(Double(drag / 40)), anchor: .bottom)
        .simultaneousGesture(
            DragGesture(minimumDistance: 24)
                .onChanged { value in
                    // Across, not along: a scroll through the abstract is not a decision.
                    guard abs(value.translation.width) > abs(value.translation.height) * 1.6 else { return }
                    drag = value.translation.width
                }
                .onEnded { value in
                    let across = drag
                    if across > reach || across < -reach {
                        withAnimation(.easeIn(duration: 0.15)) { drag = across > 0 ? 600 : -600 }
                        Task {
                            try? await Task.sleep(for: .milliseconds(150))
                            screening.decide(across > 0 ? "included" : "irrelevant")
                            drag = 0
                        }
                    } else {
                        withAnimation(.spring(duration: 0.25)) { drag = 0 }
                    }
                }
        )
    }

    /// What letting go will decide, drawn over the card as it is dragged.
    @ViewBuilder
    private var swipeMark: some View {
        let right = drag > 0
        let strength = min(abs(drag) / reach, 1)
        if strength > 0.05 {
            RoundedRectangle(cornerRadius: 14)
                .stroke(Self.tint(right ? "included" : "irrelevant"), lineWidth: 3)
                .opacity(strength)
                .overlay(alignment: right ? .topLeading : .topTrailing) {
                    Text(right ? "纳入" : "排除")
                        .font(.headline)
                        .padding(.horizontal, 10).padding(.vertical, 4)
                        .foregroundStyle(.white)
                        .background(Self.tint(right ? "included" : "irrelevant"), in: Capsule())
                        .padding(12)
                        .opacity(strength)
                }
                .allowsHitTesting(false)
        }
    }

    @ViewBuilder
    private func suggestion(_ paper: JSON) -> some View {
        let s = paper["suggestion"]
        let group = paper["group"].text
        if s.isNull {
            Text("助手还没有判断这一篇。").font(.footnote).foregroundStyle(.secondary)
        } else {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Image(systemName: "sparkles").foregroundStyle(Palette.accent)
                    if let label = Labels.screening(s["verdict"].text) {
                        Text(label)
                            .font(.footnote.weight(.semibold))
                            .padding(.horizontal, 8).padding(.vertical, 2)
                            .foregroundStyle(Self.tint(s["verdict"].text))
                            .background(Self.tint(s["verdict"].text).opacity(0.14), in: Capsule())
                    }
                    Text(verbatim: Self.facts(s)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                if group == "differs", let mine = Labels.screening(paper["screening"].text) {
                    Text("你判断过「\(Text(mine))」，助手按现在的目标看法不同。").font(.caption).foregroundStyle(.orange)
                } else if group == "stale" {
                    Text("这条建议是按以前的筛选目标给的。").font(.caption).foregroundStyle(.secondary)
                }
                if !s["reason"].text.isEmpty {
                    Text(verbatim: s["reason"].text).font(.callout).textSelection(.enabled)
                }
                if !s["excerpt"].text.isEmpty {
                    Text(verbatim: s["excerpt"].text)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                        .padding(.leading, 10)
                        .overlay(alignment: .leading) { Rectangle().fill(.quaternary).frame(width: 3) }
                }
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Palette.bubble.opacity(0.6), in: RoundedRectangle(cornerRadius: 10))
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("screen-suggestion")
        }
    }

    /// 把握 90% · 读了全文: what the suggestion says of itself.
    static func facts(_ s: JSON) -> String {
        var parts: [String] = []
        if let sure = s["confidence"].double { parts.append(String(localized: "把握 \(Int((sure * 100).rounded()))%")) }
        switch s["basis"].text {
        case "fulltext": parts.append(String(localized: "读了全文"))
        case "abstract": parts.append(String(localized: "读了摘要"))
        default: break
        }
        if !s["author"].text.isEmpty { parts.append(s["author"].text) }
        return parts.joined(separator: " · ")
    }

    static func tint(_ status: String) -> Color {
        switch status {
        case "included": .green
        case "uncertain": .orange
        case "irrelevant": .red
        default: .secondary
        }
    }

    private func buttons(_ paper: JSON, _ screening: Screening) -> some View {
        let suggested = paper["suggestion"]["verdict"].text
        return HStack(spacing: 10) {
            ForEach([("included", "纳入", "checkmark"), ("uncertain", "不确定", "questionmark"), ("irrelevant", "排除", "xmark")], id: \.0) { status, label, symbol in
                let chosen = status == suggested
                Button {
                    withAnimation(.easeOut(duration: 0.15)) { screening.decide(status) }
                } label: {
                    VStack(spacing: 3) {
                        Image(systemName: symbol).font(.title3.weight(.semibold))
                        HStack(spacing: 2) {
                            if chosen { Image(systemName: "sparkles").font(.caption2) }
                            Text(LocalizedStringKey(label)).font(.subheadline.weight(.medium))
                        }
                    }
                    .frame(maxWidth: .infinity, minHeight: 56)
                    .foregroundStyle(chosen ? .white : Self.tint(status))
                    .background(chosen ? Self.tint(status) : Self.tint(status).opacity(0.12), in: RoundedRectangle(cornerRadius: 12))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(chosen ? Text("\(Text(LocalizedStringKey(label)))（助手的建议）") : Text(LocalizedStringKey(label)))
                .accessibilityIdentifier("screen-\(status)")
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 10)
        .padding(.bottom, 8)
        .frame(maxWidth: 664)
    }

    private func finished(_ screening: Screening) -> some View {
        let tally = Dictionary(grouping: screening.decided, by: \.status).mapValues(\.count)
        return ContentUnavailableView {
            Label(screening.group.isEmpty ? "都判断完了" : "这一部分判断完了", systemImage: "checkmark.circle")
        } description: {
            if screening.decided.isEmpty {
                Text("现在没有等你判断的文献。")
            } else {
                Text("这次判断了 \(screening.decided.count) 篇：纳入 \(tally["included"] ?? 0)，不确定 \(tally["uncertain"] ?? 0)，排除 \(tally["irrelevant"] ?? 0)。在电脑的「筛选记录」里也能撤销。")
            }
        } actions: {
            if !screening.group.isEmpty, screening.total > 0 {
                Button("看其余 \(screening.total) 篇") { Task { await screening.show(group: "") } }
            }
        }
        .accessibilityIdentifier("screen-finished")
    }
}
