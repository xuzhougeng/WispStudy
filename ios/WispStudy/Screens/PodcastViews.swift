import AVKit
import SwiftUI

/// 播客: the podcasts of one library, or of every library on the shelf, the latest made first. A row opens the player.
struct PodcastsView: View {
    /// The library listed; every library on the shelf when nil.
    let library: String?
    let title: String
    @Environment(\.peer) private var peer
    @Environment(AppModel.self) private var model
    @State private var load: Load<[Podcast]> = .loading

    var body: some View {
        Loaded(load: load, retry: reload) { podcasts in
            if podcasts.isEmpty {
                ContentUnavailableView("还没有播客", systemImage: "headphones", description: Text("在电脑上打开一篇文献的 PDF，点工具栏的「播客」，做好的播客会列在这里。"))
            } else {
                List {
                    ForEach(podcasts) { podcast in
                        NavigationLink(value: Route.podcast(podcast)) {
                            PodcastRow(podcast: podcast, showsLibrary: library == nil)
                        }
                    }
                }
                .listStyle(.plain)
                .accessibilityIdentifier("podcasts")
            }
        }
        .task { await reload() }
        .refreshable { await reload() }
        .navigationTitle(Text("播客"))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if !title.isEmpty {
                ToolbarItem(placement: .principal) {
                    VStack(spacing: 0) {
                        Text("播客").font(.headline)
                        Text(verbatim: title).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    private func reload() async {
        let libraries: [(id: String, name: String)] = library.map { [(id: $0, name: title)] } ?? (model.hello?.libraries.array ?? []).map { (id: $0["id"].text, name: $0["name"].text) }
        let fresh = await Load.of { try await Podcast.load(peer: peer, libraries: libraries) }
        if case .loading = fresh { return }
        load = fresh
    }
}

struct PodcastRow: View {
    let podcast: Podcast
    let showsLibrary: Bool
    @Environment(AppModel.self) private var model
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let current = model.player.podcast?.id == podcast.id
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: podcast.title.isEmpty ? String(localized: "（无题）") : podcast.title)
                .font(.body)
                .lineLimit(typeSize.isAccessibilitySize ? 8 : 3)
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                if current {
                    Image(systemName: model.player.playing ? "waveform" : "pause.fill")
                        .foregroundStyle(Palette.accent)
                        .symbolEffect(.variableColor.iterative, isActive: model.player.playing)
                        .accessibilityHidden(true)
                    Text(model.player.playing ? "正在播放" : "已暂停")
                        .foregroundStyle(Palette.accent)
                }
                Text(verbatim: byline)
                    .foregroundStyle(.secondary)
                    .lineLimit(typeSize.isAccessibilitySize ? 4 : 1)
            }
            .font(.footnote)
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
    }

    private var byline: String {
        let made = podcast.at.shownDay
        return [showsLibrary ? podcast.libraryName : "", podcast.length, made].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// The player of a podcast: its title, the controls and where it is, and under them its script, the turn being heard
/// marked and kept in view while it plays (unless the person scrolled away). It plays as it opens; leaving it, the
/// podcast plays on (`PodcastPlayer`, the app's).
struct PodcastScreen: View {
    let podcast: Podcast
    @Environment(\.peer) private var peer
    @Environment(AppModel.self) private var model

    var body: some View {
        let player = model.player
        let current = player.podcast?.id == podcast.id
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 14) {
                VStack(alignment: .leading, spacing: 4) {
                    Text(verbatim: podcast.title.isEmpty ? String(localized: "（无题）") : podcast.title)
                        .font(.headline)
                        .lineLimit(3)
                        .accessibilityAddTraits(.isHeader)
                    if !byline.isEmpty {
                        Text(verbatim: byline)
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                if current {
                    PlayerControls(player: player, retry: { player.stop(); player.open(podcast, peer: peer) })
                } else {
                    Button { player.open(podcast, peer: peer) } label: { Label("播放", systemImage: "play.fill").frame(maxWidth: .infinity) }
                        .buttonStyle(.borderedProminent)
                }
            }
            .padding(.horizontal, 20)
            .padding(.top, 12)
            .padding(.bottom, 14)
            // On a large screen the controls keep a hand's width, not the pane's.
            .frame(maxWidth: PodcastScreen.column)
            Divider()
            if current {
                ScriptView(player: player)
            } else {
                Spacer()
            }
        }
        .background(Palette.paper)
        .navigationTitle(Text("播客"))
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { player.open(podcast, peer: peer) }
    }

    /// How wide the player and its script are at most.
    static let column: CGFloat = 640

    private var byline: String {
        [podcast.authors, podcast.year.map(String.init) ?? "", podcast.journal].filter { !$0.isEmpty }.joined(separator: " · ")
    }
}

/// The seek bar, the times, and the buttons; before the first sound, how much of it came.
private struct PlayerControls: View {
    let player: PodcastPlayer
    let retry: () -> Void

    var body: some View {
        VStack(spacing: 10) {
            if let failure = player.failure {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Image(systemName: "exclamationmark.triangle").foregroundStyle(.orange).accessibilityHidden(true)
                    Text(verbatim: failure.message).font(.footnote).foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button("再试一次", action: retry).font(.footnote)
                }
            } else if !player.ready {
                Fetching(player: player)
            }
            SeekBar(time: player.time, duration: player.duration, arrived: player.arrived, waiting: player.buffering) { player.seek(to: $0) }
            HStack {
                Text(verbatim: Clock.text(player.time))
                Spacer()
                if player.buffering {
                    Text("等声音传过来…").foregroundStyle(.secondary)
                }
                Spacer()
                Text(verbatim: Clock.text(player.duration))
            }
            .font(.caption.monospacedDigit())
            .foregroundStyle(.secondary)
            HStack {
                SpeedMenu(player: player)
                    .frame(width: 56, alignment: .leading)
                Spacer()
                Button { player.skip(by: -PodcastPlayer.skip) } label: { Image(systemName: "gobackward.15").font(.title2) }
                    .accessibilityLabel(Text("后退 15 秒"))
                Spacer()
                Button { player.toggle() } label: {
                    ZStack {
                        Image(systemName: player.playing ? "pause.circle.fill" : "play.circle.fill")
                            .font(.system(size: 52))
                            .symbolRenderingMode(.hierarchical)
                        if player.playing && (player.buffering || !player.ready) {
                            ProgressView().controlSize(.small).offset(y: 34)
                        }
                    }
                }
                .accessibilityLabel(player.playing ? Text("暂停") : Text("播放"))
                .accessibilityIdentifier("play-pause")
                Spacer()
                Button { player.skip(by: PodcastPlayer.skip) } label: { Image(systemName: "goforward.15").font(.title2) }
                    .accessibilityLabel(Text("前进 15 秒"))
                Spacer()
                RoutePicker()
                    .frame(width: 56, height: 32, alignment: .trailing)
            }
            .buttonStyle(.plain)
            .foregroundStyle(Palette.accent)
        }
    }
}

/// 「正在取声音…」 with how much came: before the player has the sound's head, and while the computer is away.
private struct Fetching: View {
    let player: PodcastPlayer

    var body: some View {
        HStack(spacing: 10) {
            ProgressView().controlSize(.small)
            Group {
                if case .waiting = player.fetching {
                    Text("电脑不在，等它回来再接着取…")
                } else if player.held > 0 && player.total > 0 {
                    Text("正在取声音… \(ByteCountFormatter.string(fromByteCount: Int64(player.held), countStyle: .file)) / \(ByteCountFormatter.string(fromByteCount: Int64(player.total), countStyle: .file))")
                } else {
                    Text("正在取声音…")
                }
            }
            .font(.footnote.monospacedDigit())
            .foregroundStyle(.secondary)
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("podcast-fetching")
    }
}

/// Where it is in the whole, with how much of the sound came; dragged or tapped, it goes there (past what came, it
/// waits there for it).
private struct SeekBar: View {
    let time: Double
    let duration: Double
    let arrived: Double
    let waiting: Bool
    let seek: (Double) -> Void
    @State private var dragged: Double?

    var body: some View {
        GeometryReader { geometry in
            let width = max(geometry.size.width, 1)
            let shown = dragged ?? time
            let played = duration > 0 ? min(max(shown / duration, 0), 1) : 0
            let came = duration > 0 ? min(max(arrived / duration, 0), 1) : 0
            ZStack(alignment: .leading) {
                Capsule().fill(Color(uiColor: .systemFill)).frame(height: 4)
                Capsule().fill(Palette.accent.opacity(0.3)).frame(width: width * came, height: 4)
                // Heard up to what came; a place past it shows the gap still to come.
                Capsule().fill(Palette.accent).frame(width: width * min(played, came), height: 4)
                Circle().fill(Palette.accent)
                    .frame(width: dragged == nil ? 12 : 18, height: dragged == nil ? 12 : 18)
                    .offset(x: width * played - (dragged == nil ? 6 : 9))
                    .opacity(waiting ? 0.5 : 1)
            }
            .frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0)
                .onChanged { dragged = min(max($0.location.x / width, 0), 1) * duration }
                .onEnded {
                    seek(min(max($0.location.x / width, 0), 1) * duration)
                    dragged = nil
                })
            .animation(.easeOut(duration: 0.15), value: dragged == nil)
        }
        .frame(height: 24)
        .accessibilityElement()
        .accessibilityLabel(Text("进度"))
        .accessibilityValue(Text(verbatim: "\(Clock.text(time)) / \(Clock.text(duration))"))
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: seek(time + PodcastPlayer.skip)
            case .decrement: seek(time - PodcastPlayer.skip)
            @unknown default: break
            }
        }
    }
}

private struct SpeedMenu: View {
    let player: PodcastPlayer

    var body: some View {
        Menu {
            Picker(selection: Binding { player.speed } set: { player.set(speed: $0) }) {
                ForEach(PodcastPlayer.speeds, id: \.self) { speed in
                    Text(verbatim: Clock.speed(speed)).tag(speed)
                }
            } label: { Text("速度") }
        } label: {
            Text(verbatim: Clock.speed(player.speed))
                .font(.subheadline.weight(.semibold).monospacedDigit())
                .padding(.horizontal, 8).padding(.vertical, 4)
                .background(Capsule().strokeBorder(Palette.accent.opacity(0.5)))
        }
        .accessibilityLabel(Text("速度"))
        .accessibilityValue(Text(verbatim: Clock.speed(player.speed)))
        .accessibilityIdentifier("speed")
    }
}

/// The system's way to send the sound elsewhere (AirPlay, a speaker).
private struct RoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let view = AVRoutePickerView()
        view.prioritizesVideoDevices = false
        view.activeTintColor = UIColor(named: "AccentColor")
        view.tintColor = UIColor(named: "AccentColor")
        return view
    }

    func updateUIView(_ view: AVRoutePickerView, context: Context) {}
}

/// The script under the player: each turn with its host, the one heard marked and followed; a tap goes to a turn.
private struct ScriptView: View {
    let player: PodcastPlayer
    /// Whether the turn heard is kept in view: until the person scrolls, and again from 回到正在说的 or a tapped turn.
    @State private var following = true

    var body: some View {
        switch player.script {
        case .loading:
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        case .failed(let error):
            FailedView(error: error) { await player.reloadScript() }
        case .loaded(let turns) where turns.isEmpty:
            Text("这一档没有对话稿。")
                .font(.callout)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .loaded(let turns):
            let heard = PodcastTurn.heard(turns, at: player.time)
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 6) {
                        ForEach(turns) { turn in
                            TurnRow(turn: turn, heard: turn.id == heard)
                                .id(turn.id)
                                .onTapGesture {
                                    following = true
                                    player.seek(to: turn.start)
                                    if !player.playing { player.play() }
                                }
                        }
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 12)
                    .frame(maxWidth: PodcastScreen.column)
                    .frame(maxWidth: .infinity)
                }
                .simultaneousGesture(DragGesture(minimumDistance: 12).onChanged { _ in following = false })
                .onChange(of: heard) { _, heard in
                    guard following, let heard else { return }
                    withAnimation(.easeInOut(duration: 0.35)) { proxy.scrollTo(heard, anchor: UnitPoint(x: 0.5, y: 0.3)) }
                }
                .onAppear {
                    if let heard { proxy.scrollTo(heard, anchor: UnitPoint(x: 0.5, y: 0.3)) }
                }
                .overlay(alignment: .bottom) {
                    if !following, let heard {
                        Button {
                            following = true
                            withAnimation { proxy.scrollTo(heard, anchor: UnitPoint(x: 0.5, y: 0.3)) }
                        } label: {
                            Label("回到正在说的", systemImage: "text.line.first.and.arrowtriangle.forward")
                                .font(.footnote.weight(.medium))
                                .padding(.horizontal, 14).padding(.vertical, 8)
                                .background(.regularMaterial, in: Capsule())
                        }
                        .buttonStyle(.plain)
                        .padding(.bottom, 16)
                        .transition(.opacity)
                    }
                }
            }
            .accessibilityIdentifier("podcast-script")
        }
    }
}

private struct TurnRow: View {
    let turn: PodcastTurn
    let heard: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(verbatim: turn.name)
                .font(.caption.weight(.semibold))
                .foregroundStyle(turn.host == 1 ? Color.teal : Palette.accent)
            Text(verbatim: turn.text)
                .font(.callout)
                .foregroundStyle(heard ? .primary : .secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 10).padding(.vertical, 8)
        .background(RoundedRectangle(cornerRadius: 10, style: .continuous).fill(heard ? Palette.accent.opacity(0.12) : Color.clear))
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(heard ? [.isButton, .isSelected] : .isButton)
    }
}

/// Times and speeds as the player shows them.
enum Clock {
    /// `m:ss`, or `h:mm:ss` past an hour.
    static func text(_ seconds: Double) -> String {
        let whole = seconds.isFinite ? max(Int(seconds), 0) : 0
        let (h, m, s) = (whole / 3600, whole / 60 % 60, whole % 60)
        return h > 0 ? String(format: "%d:%02d:%02d", h, m, s) : String(format: "%d:%02d", m, s)
    }

    static func speed(_ speed: Float) -> String {
        speed == speed.rounded() ? "\(Int(speed))×" : "\(String(format: "%g", speed))×"
    }
}

extension String {
    /// A date of the tools as a day.
    var shownDay: String {
        let parser = ISO8601DateFormatter()
        parser.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        guard let date = parser.date(from: self) ?? ISO8601DateFormatter().date(from: self) else { return self }
        return date.formatted(date: .abbreviated, time: .omitted)
    }
}
