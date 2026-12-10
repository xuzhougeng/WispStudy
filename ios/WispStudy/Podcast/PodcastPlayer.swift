import AVFoundation
import MediaPlayer
import UIKit

/// The one podcast playing, owned by the app's state and not by a screen: it plays on when its screen is left, the app
/// goes to the background or the phone is locked, and answers the lock screen's controls. Its sound plays while it is
/// still coming (`PodcastFetch` into a `GrowingFile`, read by AVPlayer through `PodcastLoader`); a sound heard whole
/// before plays from the cache with no request. Where it is left is kept on the phone (`PodcastPlaces`).
@MainActor
@Observable
final class PodcastPlayer {
    static let speeds: [Float] = [1, 1.25, 1.5, 2]
    /// How far 后退 and 前进 go.
    static let skip = 15.0

    private(set) var podcast: Podcast?
    /// The person wants it playing (it may be waiting for its sound: `buffering`).
    private(set) var playing = false
    /// Playing is wanted and the sound at the place is not there yet: the player waits for it, or a place gone to
    /// past what came is waited at.
    var buffering: Bool { playing && (stalled || holding || (!whole && time > arrived)) }
    /// The player waits for sound to go on.
    private var stalled = false
    /// The player is held still until a seek lands: the place where it was is not heard on meanwhile (a place past
    /// what came, or where it was left, gone to as it opens).
    private var holding = false
    /// All of the sound is on the phone.
    private var whole: Bool { total > 0 && held >= total }
    /// The player has read the sound's head and can play: before that, 「正在取声音…」.
    private(set) var ready = false
    /// Where it is, in seconds.
    private(set) var time: Double = 0
    /// The bytes of the sound held on the phone, of `total`.
    private(set) var held = 0
    private(set) var total = 0
    /// How the fetch stands; nil for a sound kept whole.
    private(set) var fetching: PodcastFetch.State?
    /// Why it cannot play, when it cannot.
    private(set) var failure: PeerError?
    /// The script, as `read_podcast` gives it; empty when the podcast has none.
    private(set) var script: Load<[PodcastTurn]> = .loading
    private(set) var speed: Float

    @ObservationIgnored private var peer: (any Peer)?
    @ObservationIgnored private var player: AVPlayer?
    @ObservationIgnored private var fetch: PodcastFetch?
    @ObservationIgnored private var loader: PodcastLoader?
    @ObservationIgnored private var observers: [NSObjectProtocol] = []
    @ObservationIgnored private var watching: [NSKeyValueObservation] = []
    @ObservationIgnored private var ticking: Any?
    @ObservationIgnored private var commands = false
    @ObservationIgnored private var interrupted = false
    @ObservationIgnored private var keptAt = Date.distantPast
    /// A place gone to before the player could: gone to once it can.
    @ObservationIgnored private var pendingSeek: Double?
    /// The seeks asked for, so that only the last one's end counts.
    @ObservationIgnored private var seeks = 0
    /// A seek on its way: the time the player reports meanwhile is of the place it leaves, and is not shown.
    @ObservationIgnored private var seeking = false
    @ObservationIgnored private var scriptTask: Task<Void, Never>?
    @ObservationIgnored private let places: PodcastPlaces
    @ObservationIgnored private let cache: PodcastCache
    @ObservationIgnored private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard, cache: PodcastCache = .shared) {
        self.defaults = defaults
        self.cache = cache
        places = PodcastPlaces(defaults: defaults)
        let kept = defaults.float(forKey: "podcastSpeed")
        speed = Self.speeds.contains(kept) ? kept : 1
    }

    /// The length: what the list said, or the player once it knows.
    var duration: Double {
        if let seconds = player?.currentItem?.duration.seconds, seconds.isFinite, seconds > 0 { return seconds }
        return podcast?.seconds ?? 0
    }

    /// How much of the sound is on the phone, in seconds.
    var arrived: Double {
        total > 0 && held >= total ? duration : min(Wav.heard(held: held, total: max(total, held)), duration)
    }

    /// The files the playing sound is read from, which clearing the cache leaves.
    var inUse: Set<URL> {
        guard let podcast, let peer else { return [] }
        return [cache.whole(podcast.sound, scope: peer.cacheScope).standardizedFileURL, cache.part(podcast.sound, scope: peer.cacheScope).standardizedFileURL]
    }

    func isPlaying(_ podcast: Podcast) -> Bool { self.podcast?.id == podcast.id && playing }

    /// `podcast` opened: played from where it was left. The one playing goes on when it is this one; another stops.
    func open(_ podcast: Podcast, peer: any Peer) {
        if self.podcast?.id == podcast.id, self.peer === peer, player?.currentItem != nil, failure == nil {
            return
        }
        stop()
        self.podcast = podcast
        self.peer = peer
        total = podcast.bytes
        let player = self.player ?? makePlayer()
        let item: AVPlayerItem
        let name = cache.name(podcast.sound, scope: peer.cacheScope)
        if let url = cache.cached(podcast.sound, scope: peer.cacheScope) {
            held = (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? Int) ?? podcast.bytes
            total = held
            fetching = nil
            item = AVPlayerItem(url: url)
        } else {
            do {
                let fetch = try PodcastFetch(podcast: podcast, peer: peer, cache: cache)
                let loader = PodcastLoader(file: fetch.file)
                held = fetch.file.held
                fetching = .going
                fetch.observe { [weak loader, weak self] fetch in
                    loader?.arrived()
                    let (held, total, state) = (fetch.file.held, fetch.file.total ?? 0, fetch.state)
                    Task { @MainActor in self?.fetched(fetch, held: held, total: total, state: state) }
                }
                self.fetch = fetch
                self.loader = loader
                fetch.start()
                item = AVPlayerItem(asset: loader.asset(name))
            } catch {
                failure = PeerError(code: .failed, message: error.localizedDescription)
                return
            }
        }
        item.audioTimePitchAlgorithm = .timeDomain
        watch(item)
        player.replaceCurrentItem(with: item)
        let start = places.start(podcast)
        time = start
        if start > 0 {
            pendingSeek = start
            holding = true
        }
        loadScript(podcast, peer: peer)
        commandsOnce()
        play()
    }

    func play() {
        guard let player, podcast != nil else { return }
        let session = AVAudioSession.sharedInstance()
        try? session.setCategory(.playback, mode: .spokenAudio)
        try? session.setActive(true)
        // Played to its end: from the start again.
        if duration > 0, time >= duration - 0.25 { seek(to: 0) }
        interrupted = false
        playing = true
        // Waiting at a place gone to: it plays from there once its sound came (`sought`).
        if !holding { player.playImmediately(atRate: speed) }
        nowPlaying()
    }

    func pause() {
        guard let player else { return }
        playing = false
        player.pause()
        keep()
        nowPlaying()
    }

    func toggle() {
        playing ? pause() : play()
    }

    func skip(by seconds: Double) {
        seek(to: time + seconds)
    }

    /// To `seconds`, whether or not the sound there has come: past what has, it waits there until it does.
    func seek(to seconds: Double) {
        guard let player else { return }
        let to = min(max(seconds, 0), max(duration - 0.1, 0))
        time = to
        // An item not ready cannot be sought in yet.
        guard ready else {
            pendingSeek = to
            holding = true
            player.pause()
            return
        }
        seeks += 1
        let n = seeks
        seeking = true
        // Past what came, the place left is not heard on while the player waits for the sound there.
        holding = holding || (!whole && to > arrived - 0.5)
        if holding { player.pause() }
        player.seek(to: CMTime(seconds: to, preferredTimescale: 1000), toleranceBefore: .zero, toleranceAfter: .zero) { [weak self] done in
            Task { @MainActor in self?.sought(n, to: to, done: done) }
        }
        keep()
        nowPlaying()
    }

    /// A seek ended: the last one asked for goes on playing from its place when playing is wanted.
    private func sought(_ n: Int, to: Double, done: Bool) {
        guard n == seeks, podcast != nil else { return }
        seeking = false
        let held = holding
        holding = false
        if done { time = to }
        if held, playing { player?.playImmediately(atRate: speed) }
        nowPlaying()
    }

    func set(speed: Float) {
        self.speed = speed
        defaults.set(speed, forKey: "podcastSpeed")
        player?.defaultRate = speed
        if playing { player?.rate = speed }
        nowPlaying()
    }

    /// Nothing plays: the place kept, the fetch broken off (what came stays, to go on from), the lock screen cleared.
    func stop() {
        keep()
        player?.pause()
        player?.replaceCurrentItem(with: nil)
        watching = []
        fetch?.cancel()
        fetch = nil
        loader = nil
        scriptTask?.cancel()
        podcast = nil
        peer = nil
        playing = false
        stalled = false
        holding = false
        seeking = false
        seeks += 1
        ready = false
        pendingSeek = nil
        time = 0
        held = 0
        total = 0
        fetching = nil
        failure = nil
        script = .loading
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    /// The script asked for again (再试一次).
    func reloadScript() async {
        guard let podcast, let peer else { return }
        loadScript(podcast, peer: peer)
        await scriptTask?.value
    }

    // MARK: - Inside

    private func makePlayer() -> AVPlayer {
        let player = AVPlayer()
        player.defaultRate = speed
        player.automaticallyWaitsToMinimizeStalling = true
        self.player = player
        ticking = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.25, preferredTimescale: 1000), queue: .main) { [weak self] time in
            MainActor.assumeIsolated { self?.tick(time.seconds) }
        }
        let center = NotificationCenter.default
        observers.append(center.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: .main) { [weak self] note in
            let kind = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt).flatMap(AVAudioSession.InterruptionType.init)
            let options = AVAudioSession.InterruptionOptions(rawValue: note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0)
            MainActor.assumeIsolated { self?.interruption(kind, resume: options.contains(.shouldResume)) }
        })
        observers.append(center.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main) { [weak self] note in
            let reason = (note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt).flatMap(AVAudioSession.RouteChangeReason.init)
            // Headphones taken out: it stops, as every player does, rather than going on out loud.
            if reason == .oldDeviceUnavailable { MainActor.assumeIsolated { self?.pause() } }
        })
        observers.append(center.addObserver(forName: AVPlayerItem.didPlayToEndTimeNotification, object: nil, queue: .main) { [weak self] note in
            // Told by identity: the item itself is not handed across.
            let item = (note.object as AnyObject?).map(ObjectIdentifier.init)
            MainActor.assumeIsolated { if let self, let current = self.player?.currentItem, item == ObjectIdentifier(current) { self.ended() } }
        })
        let status = player.observe(\.timeControlStatus, options: [.new]) { [weak self] player, _ in
            let waiting = player.timeControlStatus == .waitingToPlayAtSpecifiedRate
            Task { @MainActor in self?.waiting(waiting) }
        }
        observers.append(status as NSObjectProtocol)
        return player
    }

    private func watch(_ item: AVPlayerItem) {
        watching = [item.observe(\.status, options: [.new]) { [weak self] item, _ in
            let status = item.status
            let error = item.error?.localizedDescription
            Task { @MainActor in self?.status(status, error: error) }
        }]
    }

    private func status(_ status: AVPlayerItem.Status, error: String?) {
        switch status {
        case .readyToPlay:
            ready = true
            if let to = pendingSeek {
                pendingSeek = nil
                seek(to: to)
            }
            nowPlaying()
        case .failed:
            // A sound the fetch says is broken is said by the fetch; otherwise the player's own reason.
            if failure == nil { failure = PeerError(code: .broken, message: error ?? PeerError.broken().message) }
            playing = false
        default: break
        }
    }

    private func waiting(_ waiting: Bool) {
        stalled = waiting
    }

    private func tick(_ seconds: Double) {
        guard podcast != nil, seconds.isFinite, !seeking else { return }
        time = seconds
        if playing, Date().timeIntervalSince(keptAt) > 5 { keep() }
    }

    private func ended() {
        playing = false
        time = duration
        keep()
        nowPlaying()
    }

    private func interruption(_ kind: AVAudioSession.InterruptionType?, resume: Bool) {
        switch kind {
        case .began:
            if playing {
                interrupted = true
                pause()
            }
        case .ended:
            // Taken up again only when the system says so (a call ended), never by itself.
            if interrupted, resume { play() }
            interrupted = false
        default: break
        }
    }

    private func fetched(_ fetch: PodcastFetch, held: Int, total: Int, state: PodcastFetch.State) {
        guard fetch === self.fetch else { return }
        self.held = max(held, 0)
        if total > 0 { self.total = total }
        fetching = state
        if case .failed(let error) = state {
            failure = error
            if !ready { playing = false }
        }
    }

    private func keep() {
        guard let podcast, ready || time > 0 else { return }
        keptAt = Date()
        places.keep(podcast, at: time)
    }

    private func loadScript(_ podcast: Podcast, peer: any Peer) {
        scriptTask?.cancel()
        guard podcast.script != nil else {
            script = .loaded([])
            return
        }
        script = .loading
        scriptTask = Task {
            let fresh = await Load.of { PodcastTurn.of(try await peer.call("read_podcast", ["library": .string(podcast.library), "paperId": .string(podcast.paper)]).json) }
            guard self.podcast?.id == podcast.id, !Task.isCancelled else { return }
            if case .loading = fresh { return }
            script = fresh
        }
    }

    // MARK: - The lock screen

    private func nowPlaying() {
        guard let podcast else { return }
        var info: [String: Any] = [
            MPMediaItemPropertyTitle: podcast.title.isEmpty ? String(localized: "播客") : podcast.title,
            MPMediaItemPropertyArtist: "Wisp Study",
            MPMediaItemPropertyAlbumTitle: String(localized: "播客"),
            MPMediaItemPropertyPlaybackDuration: duration,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: time,
            MPNowPlayingInfoPropertyPlaybackRate: playing && !buffering ? Double(speed) : 0,
            MPNowPlayingInfoPropertyDefaultPlaybackRate: Double(speed),
            MPNowPlayingInfoPropertyMediaType: MPNowPlayingInfoMediaType.audio.rawValue,
        ]
        if let artwork = Self.artwork() { info[MPMediaItemPropertyArtwork] = artwork }
        MPNowPlayingInfoCenter.default().nowPlayingInfo = info
        MPNowPlayingInfoCenter.default().playbackState = playing ? .playing : .paused
    }

    /// The app's mark on the lock screen. Made outside the main actor: the system asks for the picture on a queue of its own.
    nonisolated private static func artwork() -> MPMediaItemArtwork? {
        guard let mark = UIImage(named: "Mark") else { return nil }
        return MPMediaItemArtwork(boundsSize: mark.size) { @Sendable _ in mark }
    }

    private func commandsOnce() {
        guard !commands else { return }
        commands = true
        let center = MPRemoteCommandCenter.shared()
        // What a command carries is read where it comes; what it does is done on the main actor.
        func on(_ command: MPRemoteCommand, _ act: @escaping @Sendable (MPRemoteCommandEvent) -> (@MainActor (PodcastPlayer) -> Void)?) {
            command.isEnabled = true
            command.addTarget { [weak self] event in
                guard let work = act(event) else { return .commandFailed }
                Task { @MainActor in if let self, self.podcast != nil { work(self) } }
                return .success
            }
        }
        on(center.playCommand) { _ in { $0.play() } }
        on(center.pauseCommand) { _ in { $0.pause() } }
        on(center.togglePlayPauseCommand) { _ in { $0.toggle() } }
        center.skipBackwardCommand.preferredIntervals = [NSNumber(value: Self.skip)]
        center.skipForwardCommand.preferredIntervals = [NSNumber(value: Self.skip)]
        on(center.skipBackwardCommand) { _ in { $0.skip(by: -PodcastPlayer.skip) } }
        on(center.skipForwardCommand) { _ in { $0.skip(by: PodcastPlayer.skip) } }
        on(center.changePlaybackPositionCommand) { event in
            guard let at = (event as? MPChangePlaybackPositionCommandEvent)?.positionTime else { return nil }
            return { $0.seek(to: at) }
        }
        center.changePlaybackRateCommand.supportedPlaybackRates = Self.speeds.map { NSNumber(value: $0) }
        on(center.changePlaybackRateCommand) { event in
            guard let rate = (event as? MPChangePlaybackRateCommandEvent)?.playbackRate else { return nil }
            return { $0.set(speed: rate) }
        }
    }
}
