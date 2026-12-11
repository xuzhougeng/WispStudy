import AVFoundation
import XCTest
@testable import WispStudy

/// 播客 on the phone: the turn heard, where a podcast goes on, the sound's length, the sound fetched in parts while
/// AVPlayer reads it through the loader, and the demo without podcasts.
final class PodcastTests: XCTestCase {
    /// A computer that serves one file in parts of `part` bytes; `breakAfter` parts into the first request it stops
    /// answering, and `garbleFirst` makes the first whole delivery a byte wrong.
    final class Serving: Peer, @unchecked Sendable {
        let data: Data
        let part: Int
        var breakAfter: Int?
        var garbleFirst = false
        /// A pause before each part, so that two fetches go side by side.
        var pause = 0
        private let lock = NSLock()
        private var _asked: [Int] = []
        var asked: [Int] { lock.withLock { _asked } }
        var isDemo: Bool { false }

        init(data: Data, part: Int) {
            self.data = data
            self.part = part
        }

        func hello() async throws -> Hello { Hello([:]) }
        func call(_ tool: String, _ args: [String: JSON]) async throws -> CallAnswer { throw PeerError(code: .refused, message: "") }
        func ask(_ question: Question) -> Asking { Asking(id: "", events: AsyncStream { $0.finish() }) }
        func stop(ask: String) async {}
        func add(library: String, text: String, id: String, article: ReadArticle?, keeping: Keeping?) async throws -> Added { throw PeerError(code: .refused, message: "") }
        func put(_ part: PutPart) async throws -> PutAnswer { throw PeerError(code: .refused, message: "") }
        func seenNow() async -> Presence { .here }
        func makePodcast(library: String, paper: String) -> AsyncStream<PodcastEvent> { AsyncStream { $0.finish() } }
        func presence() -> AsyncStream<Presence> { AsyncStream { $0.finish() } }
        func unpair() async {}

        func file(library: String, paper: String, file: String, from: Int) -> AsyncThrowingStream<FilePart, Error> {
            let (n, garble, breaking) = lock.withLock { () -> (Int, Bool, Int?) in
                _asked.append(from)
                let garble = garbleFirst
                garbleFirst = false
                // Only the beginning's fetch breaks, not the tail's.
                let breaking = from == 0 ? breakAfter : nil
                if from == 0 { breakAfter = nil }
                return (_asked.count, garble, breaking)
            }
            _ = n
            let (data, part, pause) = (self.data, self.part, self.pause)
            let hash = sha256Hex(data)
            return AsyncThrowingStream { continuation in
                let task = Task {
                var at = from
                var sent = 0
                repeat {
                    if pause > 0 { try? await Task.sleep(for: .milliseconds(pause)) }
                    if let breaking, sent == breaking {
                        continuation.finish(throwing: PeerError.away())
                        return
                    }
                    let size = min(part, data.count - at)
                    var bytes = data.subdata(in: at..<at + size)
                    if garble, at == 0, !bytes.isEmpty { bytes[bytes.startIndex] ^= 0xFF }
                    continuation.yield(FilePart(from: at, size: size, total: data.count, sha256: hash, last: at + size >= data.count, bytes: bytes))
                    at += size
                    sent += 1
                } while at < data.count
                continuation.finish()
                }
                continuation.onTermination = { _ in task.cancel() }
            }
        }
    }

    private func folder() throws -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("podcast-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: url) }
        return url
    }

    /// `seconds` of a quiet tone as the computer keeps a podcast.
    private func sound(seconds: Double) -> Data {
        let count = Int(seconds * Double(Wav.rate))
        return Wav.make((0..<count).map { Int16(sin(Double($0) * 2 * .pi * 220 / Double(Wav.rate)) * 3000) })
    }

    private func podcast(bytes: Int, sound: String = "R-sound") -> Podcast {
        Podcast(["paperId": "P1", "title": "A paper", "sound": ["file": .string(sound), "bytes": .number(Double(bytes)), "seconds": .number(Wav.seconds(bytes: bytes)), "at": "2026-12-08T11:59:48.034Z"], "script": "R-script"], library: "L1", libraryName: "Lib")!
    }

    func testTheTurnHeardIsTheLastBegun() {
        let turns = [PodcastTurn(id: 0, host: 0, text: "a", start: 0, end: 4), PodcastTurn(id: 1, host: 1, text: "b", start: 4.2, end: 9), PodcastTurn(id: 2, host: 0, text: "c", start: 9.3, end: 20)]
        XCTAssertNil(PodcastTurn.heard([], at: 3))
        XCTAssertEqual([-1, 0, 4.1, 4.2, 9.29, 9.3, 500].map { PodcastTurn.heard(turns, at: $0) }, [0, 0, 0, 1, 1, 2, 2])
        XCTAssertEqual(PodcastTurn.of(["turns": [["host": 1, "name": "阿潮", "text": "嗯", "start": 0, "end": .number(1.5)]]]), [PodcastTurn(id: 0, host: 1, text: "嗯", start: 0, end: 1.5)])
    }

    func testAPodcastGoesOnAMomentBeforeItWasLeft() throws {
        // The desktop's rule (`playback::resume_at`).
        XCTAssertEqual(PodcastPlaces.resume(at: 60, length: 300), 58)
        XCTAssertEqual(PodcastPlaces.resume(at: 1, length: 300), 0)
        XCTAssertEqual(PodcastPlaces.resume(at: 299, length: 300), 0)
        XCTAssertEqual(PodcastPlaces.resume(at: 400, length: 300), 0)
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "podcast-tests-\(UUID().uuidString)"))
        let places = PodcastPlaces(defaults: defaults)
        let one = podcast(bytes: 44 + 48_000 * 300)
        XCTAssertEqual(places.start(one), 0)
        places.keep(one, at: 120)
        XCTAssertEqual(places.start(one), 118)
        XCTAssertEqual(places.start(podcast(bytes: 44 + 48_000 * 300, sound: "R-other")), 0)
        places.keep(one, at: one.seconds)
        XCTAssertEqual(places.start(one), 0)
    }

    func testTheSoundsLengthIsItsBytesAfterTheHeader() {
        let data = sound(seconds: 2)
        XCTAssertEqual(data.count, 44 + 2 * 48_000)
        XCTAssertEqual(Array(data.prefix(4)), Array("RIFF".utf8))
        XCTAssertEqual(Wav.seconds(bytes: data.count), 2)
        XCTAssertEqual(Wav.seconds(bytes: 10), 0)
        XCTAssertEqual(Wav.heard(held: 44 + 24_000, total: data.count), 0.5)
        XCTAssertEqual(podcast(bytes: 44 + 48_000 * 90).length, String(localized: "\(2) 分钟"))
        XCTAssertEqual(Clock.text(75), "1:15")
        XCTAssertEqual(Clock.text(3725), "1:02:05")
        XCTAssertEqual(Clock.speed(1.25), "1.25×")
        XCTAssertEqual(Clock.speed(2), "2×")
    }

    func testARangeIsAnsweredWithWhatCame() {
        XCTAssertEqual(PodcastLoader.end(offset: 0, length: 2, toEnd: false, total: 100), 2)
        XCTAssertEqual(PodcastLoader.end(offset: 50, length: 100, toEnd: false, total: 100), 100)
        XCTAssertEqual(PodcastLoader.end(offset: 50, length: 2, toEnd: true, total: 100), 100)
        // What is there, up to the most at once; nothing before it came, or once all asked for was given.
        XCTAssertEqual(PodcastLoader.next(current: 0, end: 100, held: 40, most: 16), 0..<16)
        XCTAssertEqual(PodcastLoader.next(current: 32, end: 100, held: 40, most: 16), 32..<40)
        XCTAssertNil(PodcastLoader.next(current: 40, end: 100, held: 40, most: 16))
        XCTAssertNil(PodcastLoader.next(current: 60, end: 100, held: 40, most: 16))
        XCTAssertNil(PodcastLoader.next(current: 100, end: 100, held: 100, most: 16))
    }

    func testAGrowingFileGivesWhatItHolds() throws {
        let file = try GrowingFile(url: folder().appendingPathComponent("a.part"))
        XCTAssertEqual(file.held, 0)
        XCTAssertNil(file.read(0..<10))
        try file.append(Data([1, 2, 3, 4]), at: 0)
        XCTAssertEqual(file.read(0..<10), Data([1, 2, 3, 4]))
        XCTAssertEqual(file.read(2..<3), Data([3]))
        XCTAssertNil(file.read(4..<8))
        // Only where it ends, or from its start again.
        XCTAssertThrowsError(try file.append(Data([9]), at: 7))
        try file.append(Data([5, 6]), at: 4)
        XCTAssertEqual(file.read(3..<6), Data([4, 5, 6]))
        try file.append(Data([7]), at: 0)
        XCTAssertEqual(file.held, 1)
        XCTAssertEqual(file.read(0..<6), Data([7]))
        // Its tail, fetched apart, is read where it is; a read between the two gives nothing.
        file.setTail(Data([8, 9]), from: 10)
        XCTAssertEqual(file.read(10..<20), Data([8, 9]))
        XCTAssertEqual(file.read(11..<12), Data([9]))
        XCTAssertNil(file.read(5..<10))
        XCTAssertNil(file.read(12..<14))
        XCTAssertEqual([0, 1, 5, 10, 11, 12].map { file.end(from: $0) }, [1, nil, nil, 12, 12, nil])
        // Opened again, it goes on from what it holds.
        try file.close()
        let again = try GrowingFile(url: file.url)
        XCTAssertEqual(again.held, 1)
    }

    /// A sound broken off goes on from the bytes kept, and the whole is kept in the cache once its hash is right.
    func testAFetchGoesOnAfterABreakAndKeepsTheWhole() async throws {
        let data = sound(seconds: 3)
        let peer = Serving(data: data, part: 32 * 1024)
        peer.breakAfter = 2
        let cache = PodcastCache(folder: try folder())
        let fetch = try PodcastFetch(podcast: podcast(bytes: data.count), peer: peer, cache: cache)
        let whole = expectation(description: "whole")
        fetch.observe { if $0.state == .whole { whole.fulfill() } }
        fetch.start()
        await fulfillment(of: [whole], timeout: 10)
        // The beginning from 0, and again from the two parts kept; the tail beside it.
        let tail = data.count - PodcastFetch.tail
        XCTAssertEqual(peer.asked.filter { $0 != tail }, [0, 64 * 1024])
        let kept = try XCTUnwrap(cache.cached("R-sound", scope: ""))
        XCTAssertEqual(try Data(contentsOf: kept), data)
        XCTAssertFalse(FileManager.default.fileExists(atPath: cache.part("R-sound", scope: "").path))
        // The reader still reads it where it went.
        XCTAssertEqual(fetch.file.read(0..<4), Data("RIFF".utf8))
    }

    /// The last part is asked for beside the beginning, and read from before the beginning reaches it.
    func testTheTailIsFetchedApart() async throws {
        let data = sound(seconds: 20)
        let peer = Serving(data: data, part: 32 * 1024)
        peer.pause = 30
        let cache = PodcastCache(folder: try folder())
        let fetch = try PodcastFetch(podcast: podcast(bytes: data.count), peer: peer, cache: cache)
        let whole = expectation(description: "whole")
        let tailFirst = expectation(description: "the tail before the beginning reached it")
        tailFirst.assertForOverFulfill = false
        fetch.observe { fetch in
            if fetch.file.hasTail, fetch.file.held < data.count - PodcastFetch.tail { tailFirst.fulfill() }
            if fetch.state == .whole { whole.fulfill() }
        }
        fetch.start()
        await fulfillment(of: [tailFirst, whole], timeout: 10)
        XCTAssertEqual(Set(peer.asked), [0, data.count - PodcastFetch.tail])
        XCTAssertEqual(fetch.file.read(data.count - 10..<data.count), data.suffix(10))
        XCTAssertEqual(try Data(contentsOf: XCTUnwrap(cache.cached("R-sound", scope: ""))), data)
    }

    func testAWrongSoundIsFetchedAgainFromItsStart() async throws {
        let data = sound(seconds: 1)
        let peer = Serving(data: data, part: 16 * 1024)
        peer.garbleFirst = true
        let cache = PodcastCache(folder: try folder())
        let fetch = try PodcastFetch(podcast: podcast(bytes: data.count), peer: peer, cache: cache)
        let whole = expectation(description: "whole")
        fetch.observe { if $0.state == .whole { whole.fulfill() } }
        fetch.start()
        await fulfillment(of: [whole], timeout: 10)
        XCTAssertEqual(peer.asked, [0, 0])
        XCTAssertEqual(try Data(contentsOf: XCTUnwrap(cache.cached("R-sound", scope: ""))), data)
    }

    /// AVPlayer reads a sound through the loader before most of it came: it knows the whole length at once, is ready
    /// to play with the first second and the tail there, and reads on as the rest comes.
    @MainActor
    func testThePlayerReadsTheSoundWhileItComes() async throws {
        let data = sound(seconds: 8)
        let file = try GrowingFile(url: folder().appendingPathComponent("s.part"))
        file.total = data.count
        try file.append(data.prefix(44 + 48_000), at: 0)
        let tail = data.count - PodcastFetch.tail
        file.setTail(data.suffix(from: tail), from: tail)
        let loader = PodcastLoader(file: file)
        let asset = loader.asset("s")
        let duration = try await asset.load(.duration)
        XCTAssertEqual(duration.seconds, 8, accuracy: 0.05)
        let item = AVPlayerItem(asset: asset)
        let player = AVPlayer(playerItem: item)
        let deadline = Date().addingTimeInterval(10)
        while item.status != .readyToPlay, Date() < deadline { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertEqual(item.status, .readyToPlay)
        XCTAssertLessThan(file.held, data.count)
        try file.append(data.suffix(from: 44 + 48_000), at: file.held)
        loader.arrived()
        // Read to its end: what is loaded reaches the whole length.
        player.volume = 0
        await player.seek(to: CMTime(seconds: 4, preferredTimescale: 1000), toleranceBefore: .zero, toleranceAfter: .zero)
        let loaded = Date().addingTimeInterval(10)
        func end() -> Double { item.loadedTimeRanges.map { $0.timeRangeValue.end.seconds }.max() ?? 0 }
        while end() < 7.9, Date() < loaded { try await Task.sleep(for: .milliseconds(50)) }
        XCTAssertGreaterThan(end(), 7.9)
    }

    @MainActor
    func testTheDemoWithoutPodcastsHasNone() async throws {
        let demo = DemoPeer(pace: 0)
        let library = try XCTUnwrap(DemoFixtures.bundled.libraries.first?["id"].text)
        let kept = DemoFixtures.bundled.answer("list_podcasts", ["library": .string(library)])?["podcasts"].array.isEmpty == false
        let total = await Podcast.count(peer: demo, libraries: [library])
        if kept {
            XCTAssertGreaterThan(total, 0)
        } else {
            XCTAssertEqual(total, 0)
            let listed = try await Podcast.load(peer: demo, libraries: [(id: library, name: "")])
            XCTAssertTrue(listed.isEmpty)
            do {
                _ = try await demo.call("read_podcast", ["library": .string(library), "paperId": "P-none"])
                XCTFail("a podcast where there is none")
            } catch let error as PeerError {
                XCTAssertEqual(error.code, .notFound)
            }
        }
    }

    /// A computer of a build before podcasts refuses the tool: no podcasts, and no error.
    @MainActor
    func testAnOlderComputerHasNoPodcasts() async throws {
        let older = Serving(data: Data(), part: 1)
        let total = await Podcast.count(peer: older, libraries: ["L1", "L2"])
        XCTAssertEqual(total, 0)
        let listed = try await Podcast.load(peer: older, libraries: [(id: "L1", name: "")])
        XCTAssertTrue(listed.isEmpty)
    }
}
