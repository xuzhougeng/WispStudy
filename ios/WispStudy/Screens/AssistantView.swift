import SwiftUI

/// One turn of a conversation as the phone draws it.
struct Turn: Identifiable, Equatable {
    struct Tool: Equatable, Identifiable {
        var id: String
        var name: String
        var title: String
        var state: ToolState
    }
    let id = UUID()
    var question: String
    /// What went with the question: passages quoted and pieces cut out of the paper's PDF.
    var passages: [Passage] = []
    var cuts: [Cut] = []
    var tools: [Tool] = []
    var answer: String = ""
    var done = false
    var stopped = false
    var failure: String?
}

/// The assistant of a library or of a paper: the question in a grey bubble, tool lines folded, the answer
/// drawn from Markdown, one composer at the bottom. Runs on the computer; the phone shows it.
struct AssistantView: View {
    let library: String
    let paper: String?
    let title: String
    @State private var conversation: String?
    @Environment(\.peer) private var peer
    @Environment(Router.self) private var router
    @Environment(AppModel.self) private var model
    @State private var turns: [Turn] = []
    @State private var text = ""
    @State private var asking: Asking?
    @State private var running: Task<Void, Never>?
    @State private var outside: URL?
    @State private var earlier: Load<[Turn]>?
    @FocusState private var focused: Bool
    /// Counts the questions sent, so the list goes to the newest once the keyboard has gone down.
    @State private var sent = 0
    /// A question to send as soon as the conversation opens; sent once, not again on coming back to it.
    @State private var pending: String?

    init(library: String, paper: String?, conversation: String?, title: String, ask: String? = nil) {
        self.library = library
        self.paper = paper
        self.title = title
        _pending = State(initialValue: ask)
        _conversation = State(initialValue: conversation)
        _earlier = State(initialValue: conversation == nil ? nil : .loading)
    }

    var body: some View {
        ScrollViewReader { scroller in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 18) {
                    if case .failed(let error) = earlier {
                        Text(verbatim: error.message).font(.footnote).foregroundStyle(.secondary)
                    }
                    if turns.isEmpty && earlier == nil {
                        Opening(paper: paper != nil, demo: peer.isDemo) { ask($0) }
                    }
                    ForEach(turns) { turn in
                        TurnView(turn: turn) { url in follow(url, router: router) { outside = $0 } }
                            .id(turn.id)
                    }
                    Color.clear.frame(height: 1).id("end")
                }
                .padding(.horizontal, 16)
                .padding(.top, 12)
            }
            .scrollDismissesKeyboard(.interactively)
            .defaultScrollAnchor(.bottom)
            // The newest turn is kept above the composer: when it is added (a question sent), as it grows (tool
            // lines, then the answer) and when the keyboard comes up over the list. A scroll asked for in the same
            // update as the row it goes to finds the lazy stack without it, so it waits for the next layout.
            .onChange(of: turns.count) { toEnd(scroller, animated: true) }
            .onChange(of: turns.last) { toEnd(scroller, animated: false) }
            .onChange(of: focused) { if focused { toEnd(scroller, animated: true, after: .milliseconds(300)) } }
            .onChange(of: sent) { toEnd(scroller, animated: true, after: .milliseconds(400)) }
        }
        .safeAreaInset(edge: .bottom) {
            Composer(text: $text, focused: $focused, answering: asking != nil, away: model.presence == .away && !peer.isDemo, given: !chips.isEmpty, send: { ask(text) }, stop: stop) {
                if !chips.isEmpty, let paper {
                    QuoteChips(chips: chips) { model.quoting.remove($0, library: library, paper: paper) }
                }
            }
        }
        .navigationTitle(Text(paper == nil ? "助手" : "问这篇文献"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                VStack(spacing: 0) {
                    Text(paper == nil ? "助手" : "问这篇文献").font(.headline)
                    Text(verbatim: title).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                .accessibilityElement(children: .combine)
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button { newConversation() } label: { Image(systemName: "square.and.pencil") }
                    .accessibilityLabel(Text("新对话"))
                    .disabled(turns.isEmpty || asking != nil)
            }
        }
        .alert("打开这个网址？", isPresented: Binding { outside != nil } set: { if !$0 { outside = nil } }, presenting: outside) { url in
            Button("打开") { UIApplication.shared.open(url) }
            Button("取消", role: .cancel) {}
        } message: { url in
            Text(verbatim: url.absoluteString)
        }
        .task {
            await loadEarlier()
            if let question = pending {
                pending = nil
                ask(question)
            }
        }
        .onDisappear { running?.cancel() }
    }

    /// A conversation gone on with: its earlier turns, as `read_conversation` gives them.
    private func loadEarlier() async {
        guard let conversation, earlier != nil, turns.isEmpty else { return }
        earlier = await Load.of {
            let answer = try await peer.call("read_conversation", ["library": .string(library), "id": .string(conversation), "maxChars": 100000]).json
            return ConversationView.turns(of: answer)
        }
        if let old = earlier?.value { turns = old }
    }

    private func toEnd(_ scroller: ScrollViewProxy, animated: Bool, after delay: Duration = .milliseconds(30)) {
        Task { @MainActor in
            try? await Task.sleep(for: delay)
            if animated { withAnimation { scroller.scrollTo("end", anchor: .bottom) } } else { scroller.scrollTo("end", anchor: .bottom) }
        }
    }

    /// What waits at this paper's box, put there from its PDF.
    private var chips: [Quoting.Chip] {
        guard let paper else { return [] }
        return model.quoting.chips(library: library, paper: paper)
    }

    private func ask(_ question: String) {
        let question = question.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !question.isEmpty || !chips.isEmpty, asking == nil else { return }
        // A computer of an earlier build would pass the passages and pictures over without a word: they stay at the box.
        if !chips.isEmpty, model.takes == nil {
            turns.append(Turn(question: question, done: true, failure: model.hello == nil ? String(localized: "电脑还没有回话，稍后再试。") : String(localized: "把电脑上的 Wisp Study 更新到最新版本，才收得到引用的原文和框出的图。")))
            return
        }
        let given = paper.map { model.quoting.take(library: library, paper: $0) } ?? []
        text = ""
        // As in the chats of the system's apps for an assistant: the keyboard goes once the question is sent,
        // so the answer has the screen.
        focused = false
        sent += 1
        turns.append(Turn(question: question, passages: given.passages, cuts: given.cuts))
        let index = turns.count - 1
        let asking = peer.ask(Question(library: library, paper: paper, conversation: conversation, text: question, quotes: given.passages, pictures: given.cuts))
        self.asking = asking
        running = Task {
            for await event in asking.events {
                guard turns.indices.contains(index) else { break }
                switch event {
                case .started(let id, _):
                    if !id.isEmpty { conversation = id; model.notices.showing = id }
                case .text(let add):
                    turns[index].answer += add
                case .tool(let call, let name, let title, let state):
                    if let at = turns[index].tools.firstIndex(where: { $0.id == call }) {
                        turns[index].tools[at].state = state
                    } else {
                        turns[index].tools.append(Turn.Tool(id: call, name: name, title: title, state: state))
                    }
                case .done(let id, let stopped, let shown):
                    if !id.isEmpty { conversation = id }
                    if !shown.isEmpty || stopped { turns[index].answer = shown.isEmpty ? turns[index].answer : shown }
                    turns[index].stopped = stopped
                    turns[index].done = true
                case .failed(let message):
                    turns[index].failure = message
                    turns[index].done = true
                }
            }
            if turns.indices.contains(index), !turns[index].done {
                turns[index].done = true
                if turns[index].answer.isEmpty { turns[index].failure = PeerError.away().message }
            }
            self.asking = nil
        }
    }

    private func stop() {
        guard let asking else { return }
        Task { await peer.stop(ask: asking.id) }
    }

    private func newConversation() {
        turns = []
        conversation = nil
        earlier = nil
    }
}

/// What an empty conversation says, and in the demo the questions it knows.
private struct Opening: View {
    let paper: Bool
    let demo: Bool
    let ask: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(paper ? "问题由电脑上的助手回答，它读得到这篇文献的全文。" : "问题由电脑上的助手回答，它读得到这个文献库的文献和全文。")
                .font(.callout)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if demo {
                ForEach(DemoScript.suggestions, id: \.self) { question in
                    Button { ask(question) } label: {
                        Text(verbatim: question)
                            .font(.callout)
                            .multilineTextAlignment(.leading)
                            .padding(.horizontal, 12).padding(.vertical, 8)
                            .background(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(.separator))
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("suggestion")
                }
            }
        }
        .padding(.top, 8)
    }
}

struct TurnView: View {
    let turn: Turn
    let onLink: (URL) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Spacer(minLength: 48)
                VStack(alignment: .trailing, spacing: 8) {
                    if !turn.passages.isEmpty || !turn.cuts.isEmpty { GivenView(passages: turn.passages, cuts: turn.cuts) }
                    if !turn.question.isEmpty {
                        Text(verbatim: turn.question)
                            .textSelection(.enabled)
                            .accessibilityLabel(Text("问：\(turn.question)"))
                    }
                }
                .padding(.horizontal, 14).padding(.vertical, 9)
                .background(RoundedRectangle(cornerRadius: 18, style: .continuous).fill(Palette.bubble))
            }
            if !turn.tools.isEmpty { ToolLines(tools: turn.tools) }
            if !turn.answer.isEmpty {
                AnswerView(markdown: turn.answer, coming: !turn.done, onLink: onLink)
                    .accessibilityIdentifier("answer")
            } else if !turn.done {
                ProgressView().padding(.vertical, 4).accessibilityLabel(Text("正在回答"))
            }
            if turn.stopped {
                Text("已停止").font(.footnote).foregroundStyle(.secondary)
            }
            if let failure = turn.failure {
                Label { Text(verbatim: failure) } icon: { Image(systemName: "exclamationmark.triangle") }
                    .font(.footnote)
                    .foregroundStyle(.red)
            }
        }
    }
}

/// The tool calls of an answer, folded into one line; opened, a line each.
struct ToolLines: View {
    let tools: [Turn.Tool]
    @State private var open = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button { withAnimation(.snappy) { open.toggle() } } label: {
                HStack(spacing: 6) {
                    icon(for: summaryState)
                    Text(verbatim: summary)
                        .lineLimit(1)
                    Image(systemName: "chevron.right")
                        .font(.caption2.weight(.semibold))
                        .rotationEffect(.degrees(open ? 90 : 0))
                        .accessibilityHidden(true)
                }
                .font(.footnote)
                .foregroundStyle(.secondary)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint(Text(open ? "收起工具调用" : "展开工具调用"))
            .accessibilityIdentifier("tool-lines")
            if open {
                ForEach(tools) { tool in
                    HStack(spacing: 6) {
                        icon(for: tool.state)
                        Text(verbatim: tool.title.isEmpty ? tool.name : tool.title)
                        if tool.state == .refused {
                            Text("要在电脑上同意").foregroundStyle(.orange)
                        }
                    }
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .padding(.leading, 18)
                }
            }
        }
    }

    private var summaryState: ToolState {
        if tools.contains(where: { $0.state == .running }) { return .running }
        if tools.contains(where: { $0.state == .failed }) { return .failed }
        if tools.contains(where: { $0.state == .refused }) { return .refused }
        return .done
    }

    private var summary: String {
        let last = tools.last.map { $0.title.isEmpty ? $0.name : $0.title } ?? ""
        return tools.count == 1 ? last : String(localized: "\(last) 等 \(tools.count) 步")
    }

    @ViewBuilder private func icon(for state: ToolState) -> some View {
        switch state {
        case .running: ProgressView().controlSize(.mini)
        case .done: Image(systemName: "checkmark").accessibilityLabel(Text("完成"))
        case .failed: Image(systemName: "xmark").foregroundStyle(.red).accessibilityLabel(Text("失败"))
        case .refused: Image(systemName: "hand.raised").foregroundStyle(.orange).accessibilityLabel(Text("没有同意"))
        }
    }
}

/// The one composer card at the bottom: what goes with the question (`chips`), the question, and send or stop.
struct Composer<Chips: View>: View {
    @Binding var text: String
    var focused: FocusState<Bool>.Binding
    let answering: Bool
    let away: Bool
    /// Something waits at the box to go with the question: it can be sent without words.
    var given = false
    let send: () -> Void
    let stop: () -> Void
    @ViewBuilder var chips: () -> Chips

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if away {
                Text("电脑现在不在，问题要等它回来才有回答。")
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
            chips()
            HStack(alignment: .bottom, spacing: 8) {
                TextField("问点什么…", text: $text, axis: .vertical)
                    .lineLimit(1...6)
                    .focused(focused)
                    .padding(.vertical, 8)
                    .accessibilityIdentifier("question")
                    .onSubmit { if !answering { send() } }
                if answering {
                    Button(action: stop) {
                        Image(systemName: "stop.fill")
                            .font(.body.weight(.semibold))
                            .frame(width: 34, height: 34)
                            .background(Circle().fill(Color.primary))
                            .foregroundStyle(Color(uiColor: .systemBackground))
                    }
                    .accessibilityLabel(Text("停止"))
                    .accessibilityIdentifier("stop")
                } else {
                    Button(action: send) {
                        Image(systemName: "arrow.up")
                            .font(.body.weight(.semibold))
                            .frame(width: 34, height: 34)
                            .background(Circle().fill(blank ? Color.secondary.opacity(0.3) : Palette.accent))
                            .foregroundStyle(.white)
                    }
                    .disabled(blank)
                    .accessibilityLabel(Text("发送"))
                    .accessibilityIdentifier("send")
                }
            }
            .padding(.leading, 14).padding(.trailing, 6).padding(.vertical, 4)
            .background(RoundedRectangle(cornerRadius: 22, style: .continuous).fill(Color(uiColor: .secondarySystemBackground)))
            .overlay(RoundedRectangle(cornerRadius: 22, style: .continuous).strokeBorder(.separator, lineWidth: 0.5))
        }
        .padding(.horizontal, 12)
        .padding(.top, 6)
        .padding(.bottom, 8)
        .background(.bar)
    }

    private var blank: Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !given }
}

