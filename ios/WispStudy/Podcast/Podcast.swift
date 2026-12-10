import Foundation

/// A paper's podcast as `list_podcasts` lists it: two hosts talking the paper over, kept on the computer as two
/// attachments of the paper, a WAV (`sound`) and its script. docs/dev/mobile.md, "The phone".
struct Podcast: Hashable, Sendable, Identifiable {
    var library: String
    /// The library's name, for the list of every library's podcasts.
    var libraryName: String
    var paper: String
    var title: String
    var authors: String
    var journal: String
    var year: Int?
    /// The sound's attachment id: what `file` fetches, and what the place it was left is kept under.
    var sound: String
    var bytes: Int
    var seconds: Double
    /// When it was made, as the tools write a time.
    var at: String
    /// The script's attachment id, nil when there is none.
    var script: String?

    var id: String { "\(library)/\(sound)" }

    /// A row of `list_podcasts`; nil without a paper or a sound.
    init?(_ row: JSON, library: String, libraryName: String) {
        let sound = row["sound"]
        guard let paper = row["paperId"].string, !paper.isEmpty, let file = sound["file"].string, !file.isEmpty else { return nil }
        self.library = library
        self.libraryName = libraryName
        self.paper = paper
        title = row["title"].text
        authors = row["authors"].text
        journal = row["journal"].text
        year = row["year"].int
        self.sound = file
        bytes = sound["bytes"].int ?? 0
        let said = sound["seconds"].double ?? 0
        seconds = said > 0 ? said : Wav.seconds(bytes: bytes)
        at = sound["at"].text
        script = row["script"].string
    }

    /// Its length as a list shows it: minutes, or seconds under one.
    var length: String {
        seconds < 60 ? String(localized: "\(Int(seconds.rounded())) 秒") : String(localized: "\(Int((seconds / 60).rounded())) 分钟")
    }

    /// The podcasts of `libraries`, every one asked at once, the latest made first. One that fails is left out unless
    /// every one did; a computer of a build before podcasts refuses the tool, which is no podcasts.
    @MainActor static func load(peer: any Peer, libraries: [(id: String, name: String)], paper: String? = nil, limit: Int = 500) async throws -> [Podcast] {
        var found: [Podcast] = []
        var failure: Error?
        await withTaskGroup(of: Result<[Podcast], Error>.self) { group in
            for library in libraries {
                group.addTask {
                    do {
                        var args: [String: JSON] = ["library": .string(library.id), "limit": .number(Double(limit))]
                        if let paper { args["paperId"] = .string(paper) }
                        let answer = try await peer.call("list_podcasts", args).json
                        return .success(answer["podcasts"].array.compactMap { Podcast($0, library: library.id, libraryName: library.name) })
                    } catch let error as PeerError where error.code == .refused {
                        return .success([])
                    } catch {
                        return .failure(error)
                    }
                }
            }
            for await result in group {
                switch result {
                case .success(let some): found += some
                case .failure(let error): failure = failure ?? error
                }
            }
        }
        if found.isEmpty, let failure { throw failure }
        return found.sorted { $0.at > $1.at }
    }

    /// How many podcasts `libraries` hold together (`list_podcasts` with `limit: 0`), every library asked at once; 0
    /// when none can say (an older computer, the computer away).
    static func count(peer: any Peer, libraries: [String]) async -> Int {
        await withTaskGroup(of: Int.self) { group in
            for library in libraries {
                group.addTask { (try? await peer.call("list_podcasts", ["library": .string(library), "limit": 0]).json["total"].int) ?? 0 }
            }
            return await group.reduce(0, +)
        }
    }
}

/// One turn of a podcast's script (`read_podcast`): who says it, what, and about when in the sound.
struct PodcastTurn: Hashable, Sendable, Identifiable {
    var id: Int
    var host: Int
    var text: String
    var start: Double
    var end: Double

    static func of(_ answer: JSON) -> [PodcastTurn] {
        answer["turns"].array.enumerated().map { n, turn in
            PodcastTurn(id: n, host: turn["host"].int ?? 0, text: turn["text"].text, start: turn["start"].double ?? 0, end: turn["end"].double ?? 0)
        }
    }

    /// The host's name as the interface's language says it: 小星 and 阿潮, Stella and Tide.
    var name: String { PodcastTurn.host(host) }

    static func host(_ host: Int) -> String {
        host == 1 ? String(localized: "阿潮") : String(localized: "小星")
    }

    /// The turn heard at `time`: the last that began by then; the first before any did, none without turns.
    static func heard(_ turns: [PodcastTurn], at time: Double) -> Int? {
        guard !turns.isEmpty else { return nil }
        var low = 0, high = turns.count - 1
        while low < high {
            let mid = (low + high + 1) / 2
            if turns[mid].start <= time { low = mid } else { high = mid - 1 }
        }
        return low
    }
}

/// The sound as the computer keeps it (`podcast::wav`): 16-bit mono PCM at 24 000 Hz after a plain header of 44 bytes.
enum Wav {
    static let header = 44
    static let rate = 24_000
    static let bytesPerSecond = rate * 2

    static func seconds(bytes: Int) -> Double {
        Double(max(bytes - header, 0)) / Double(bytesPerSecond)
    }

    /// How much of the sound `held` bytes of the file hold, in seconds.
    static func heard(held: Int, total: Int) -> Double {
        seconds(bytes: min(held, total))
    }

    /// A WAV of `samples` as the computer writes one: for the tests, and nothing else.
    static func make(_ samples: [Int16]) -> Data {
        var data = Data()
        func put<T: FixedWidthInteger>(_ value: T) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        let body = samples.count * 2
        data.append(contentsOf: Array("RIFF".utf8)); put(UInt32(36 + body))
        data.append(contentsOf: Array("WAVE".utf8))
        data.append(contentsOf: Array("fmt ".utf8)); put(UInt32(16)); put(UInt16(1)); put(UInt16(1)); put(UInt32(rate)); put(UInt32(bytesPerSecond)); put(UInt16(2)); put(UInt16(16))
        data.append(contentsOf: Array("data".utf8)); put(UInt32(body))
        for sample in samples { put(sample) }
        return data
    }
}

/// Where a podcast was left, kept on the phone (never told to the computer), by library and sound.
struct PodcastPlaces {
    /// What is heard again when taken up: the sentence broken off is heard whole (`playback::resume_at`).
    static let again = 2.0
    /// Left this near the end, it was heard: taken up again, it starts over.
    static let nearEnd = 3.0

    let defaults: UserDefaults
    private let key = "podcastPlaces"

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    /// Where a podcast of `length` seconds goes on from when it was left at `place`: a moment before it; from the
    /// start when it was heard to its end (or the place is of some other, longer sound). The desktop's rule.
    static func resume(at place: Double, length: Double) -> Double {
        if place + nearEnd >= length { return 0 }
        return max(place - again, 0)
    }

    func place(_ podcast: Podcast) -> Double? {
        (defaults.dictionary(forKey: key) as? [String: Double])?[podcast.id]
    }

    func keep(_ podcast: Podcast, at seconds: Double) {
        var all = (defaults.dictionary(forKey: key) as? [String: Double]) ?? [:]
        all[podcast.id] = seconds
        // A hundred are plenty: the oldest kept go when there are more (in no order kept: any will do).
        if all.count > 100, let any = all.keys.first(where: { $0 != podcast.id }) { all[any] = nil }
        defaults.set(all, forKey: key)
    }

    /// Where to start `podcast`.
    func start(_ podcast: Podcast) -> Double {
        place(podcast).map { Self.resume(at: $0, length: podcast.seconds) } ?? 0
    }
}
