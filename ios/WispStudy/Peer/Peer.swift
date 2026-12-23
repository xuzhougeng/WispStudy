import Foundation

/// What the app talks to: the computer through the relay (`RelayPeer`), or the demo's library
/// built into the app (`DemoPeer`). Every screen takes a `Peer`, so the demo is the app itself
/// with another peer, and the previews and UI tests run on it. docs/dev/mobile.md, "The phone".
protocol Peer: AnyObject, Sendable {
    /// True for the demo: the screens show the 演示 banner.
    var isDemo: Bool { get }
    /// `hello`: the computer's name, the app's version, the contract and the libraries.
    func hello() async throws -> Hello
    /// `call`: one tool of `remote::ALLOWED` with its arguments as the tool's schema names them.
    func call(_ tool: String, _ args: [String: JSON]) async throws -> CallAnswer
    /// `file`: a file of a paper in parts, starting at byte `from` (to go on after a break).
    func file(library: String, paper: String, file: String, from: Int) -> AsyncThrowingStream<FilePart, Error>
    /// `ask`: a question to the computer's assistant; the events end with `done` or `failed`.
    func ask(_ question: Question) -> Asking
    /// `stop`: the `ask` of this id ends with `done` and `stopped: true`.
    func stop(ask: String) async
    /// `add` (添加文献): the paper `text` names (a DOI, a PMID, an arXiv number, the address of its page or PDF, also
    /// inside a longer text) looked up by the computer, added to `library`, and its open PDF looked for. One answer,
    /// which may take a minute or two.
    /// `article`: a 公众号 article as the app's web view read it, which the computer cannot read itself. `keeping`: the
    /// article kept whole beside the papers it names, a tag put on what came in (a computer of an earlier build passes
    /// both over).
    func add(library: String, text: String, id: String, article: ReadArticle?, keeping: Keeping?) async throws -> Added
    /// `put` (待发箱): one part of a file for `library`, `upload` the outbox item's id on every part and every attempt.
    /// A part of `bytes` empty at `from` 0 asks how far the upload came. Answered with the bytes the computer holds, or,
    /// for the last part, what became of the file.
    func put(_ part: PutPart) async throws -> PutAnswer
    /// Asks the relay once whether the computer is there now (a background refresh, before sending what waits).
    func seenNow() async -> Presence
    /// `podcast` (生成播客): the computer makes the paper's podcast and keeps it as the paper's attachments. The events
    /// end with `done` or `failed`; leaving them stops nothing on the computer.
    func makePodcast(library: String, paper: String) -> AsyncStream<PodcastEvent>
    /// Whether the computer is there, as it changes. The first value is the present state.
    func presence() -> AsyncStream<Presence>
    /// Ends the pairing: tells the relay the room is gone and forgets the secret. A no-op for the demo.
    func unpair() async
    /// How the computer is reached, as it changes; nothing for the demo.
    func reach() -> AsyncStream<Reach>
    /// What ended on the computer while it was not in front, as the computer tells it by itself (`notice`); nothing
    /// for the demo. Read while the app polls, which it does while anything watches the presence.
    func notices() -> AsyncStream<Notice>
    /// Looks once for what waits on the relay (a background refresh): the notices among it go to `notices()`.
    func lookOnce() async
    /// `screen` (筛选): the person's decisions on papers (`included`, `uncertain` or `irrelevant`), in the order made,
    /// written by the computer as those made on its 筛选 page, onto `write` while that stands. The answer names the
    /// write they went into. As many as `Screened.most` said a computer takes (one, until a `screen` answered); `id` is
    /// the request's: sent again under the same one, the decisions are not written twice.
    func screen(library: String, decisions: [Choice], write: Int?, id: String) async throws -> Screened
    /// `unscreen`: the last decision of `write` taken back. `paper` is nil when the write has nothing left.
    func unscreen(library: String, write: Int) async throws -> Screened
}

extension Peer {
    /// `add` with an id of its own: what the add sheet of an earlier build did.
    func add(library: String, text: String) async throws -> Added { try await add(library: library, text: text, id: randomHex(), article: nil, keeping: nil) }
    func reach() -> AsyncStream<Reach> { AsyncStream { $0.finish() } }
    func notices() -> AsyncStream<Notice> { AsyncStream { $0.finish() } }
    func lookOnce() async {}
    func screen(library: String, decisions: [Choice], write: Int?, id: String) async throws -> Screened { throw PeerError.cannotScreen() }
    /// One decision, under an id of its own.
    func screen(library: String, paper: String, status: String, write: Int?) async throws -> Screened {
        try await screen(library: library, decisions: [Choice(paper: paper, status: status)], write: write, id: randomHex())
    }
    func unscreen(library: String, write: Int) async throws -> Screened { throw PeerError.cannotScreen() }
}

/// What a decision of 筛选 or its taking back did (docs/dev/mobile.md, "筛选 on the phone"): the write it went into,
/// the paper and what it is now, and how many papers wait in the queue after it.
struct Screened: Sendable, Equatable {
    var write: Int?
    var paper: String?
    var screening: String
    /// Taken back: whether the paper went back to what it was (it was not decided otherwise since).
    var back: Bool
    var left: Int?
    /// Of several decisions, those no longer in the library on the computer, passed over.
    var missing: [String]
    /// How many decisions one `screen` may carry: 1 from a computer of an earlier build, which does not say.
    var most: Int

    init(_ ok: JSON) {
        write = ok["write"].int
        paper = ok["paper"].string
        screening = ok["screening"].text
        back = ok["back"].bool ?? true
        left = ok["left"].int
        missing = ok["missing"].array.compactMap(\.string)
        most = max(ok["most"].int ?? 1, 1)
    }
}

/// A decision of 筛选 as `screen` sends it: the paper and what it became (`included`, `uncertain`, `irrelevant`).
struct Choice: Sendable, Equatable {
    var paper: String
    var status: String
}

/// Something that ended on the computer while nobody was at it: an answer, a run through a library, a conversation
/// waiting for a yes (docs/dev/mobile.md, "The computer says by itself"). `said` is the computer's line, shown as it is.
struct Notice: Sendable, Equatable, Codable, Identifiable {
    enum What: String, Sendable, Codable {
        case answer, run, waits
    }
    var id: String
    var at: String
    var library: String
    var libraryName: String
    var what: What
    /// The conversation to open; empty for a run, and for one the phone cannot show (写作's): then the library.
    var conversation: String
    var paper: String
    var said: String
    var error: Bool

    /// The note's fields; nil when it has no id or library, or is of a kind this app does not know.
    init?(_ note: JSON) {
        guard note["kind"].string == "notice", let id = note["id"].string, !id.isEmpty, let library = note["library"].string, !library.isEmpty, let what = What(rawValue: note["what"].text) else { return nil }
        self.id = id
        self.at = note["at"].text
        self.library = library
        self.libraryName = note["libraryName"].text
        self.what = what
        self.conversation = note["conversation"].text
        self.paper = note["paper"].text
        self.said = note["said"].text
        self.error = note["error"].bool ?? false
    }
}

struct Hello: Sendable, Equatable {
    var name: String
    var app: String
    var contract: Int
    var libraries: JSON
    /// The computer's own relay on the local network, as this answer said it.
    var near: NearSaid
    /// The far relay the computer goes through now, when it said one this app may use: a pairing made another way (on
    /// the local network alone, or through an earlier relay) moves to it. nil leaves the pairing's as it is.
    var relay: URL?
    /// What the computer takes with a question beside its words; nil from a computer of an earlier build.
    var takes: Takes?
    var reading: Bool
    /// It gives the signature kept there (`takeSignature`).
    var signature: Bool

    init(_ ok: JSON) {
        name = ok["name"].text
        app = ok["app"].text
        contract = ok["contract"].int ?? 0
        libraries = ok["libraries"]
        near = NearSaid(ok)
        relay = ok["relay"].string.flatMap(URL.init(string:)).flatMap { RelayAddress.usable($0) ? $0 : nil }
        takes = Takes(ok["takes"])
        reading = ok["reading"].bool == true
        signature = ok["signature"].bool == true
    }
}

/// What a `hello` said of the computer's relay on the local network: nothing (an older computer: what the link said
/// stays), that it runs none (`null`: forgotten), or where it is.
enum NearSaid: Sendable, Equatable {
    case unsaid
    case none
    case at(URL)

    init(_ ok: JSON) {
        guard case .object(let fields) = ok, let value = fields["near"] else { self = .unsaid; return }
        if value.isNull { self = .none; return }
        guard let text = value.string, let url = URL(string: text), RelayAddress.usable(url) else { self = .unsaid; return }
        self = .at(url)
    }
}

/// How the computer is reached now: through its own relay on the local network, or through a relay elsewhere; or only
/// ever through its own, the pairing knowing no relay elsewhere (made while the computer had none, and not told of one
/// by a `hello` since).
enum Reach: Sendable, Equatable {
    case direct
    case relayed
    case localOnly
}

/// What a `call` answered: the tool's JSON, and a picture when the tool gave one (`view_page`, `view_figure`),
/// which travels as the frame's body.
struct CallAnswer: Sendable {
    var json: JSON
    var image: Data? = nil
    var mimeType: String? = nil
}

/// One part of a file: its place in the whole, the whole's size and hash, and the bytes.
struct FilePart: Sendable {
    var from: Int
    var size: Int
    var total: Int
    /// The SHA-256 of the whole file in lowercase hex, when the computer sent it.
    var sha256: String?
    var last: Bool
    var bytes: Data
}

struct Question: Sendable, Equatable {
    var library: String
    /// The paper asked about, or nil for the library's assistant.
    var paper: String?
    /// The conversation gone on with, or nil for a new one.
    var conversation: String?
    var text: String
    /// Passages quoted from a PDF for it (引用给助手).
    var quotes: [Passage] = []
    /// Pieces of pages cut out for it (框一块问).
    var pictures: [Cut] = []
}

/// An `ask` under way: its id (for `stop`) and its events.
struct Asking: Sendable {
    var id: String
    var events: AsyncStream<AskEvent>
}

enum ToolState: String, Sendable {
    case running, done, failed, refused
}

enum AskEvent: Sendable, Equatable {
    case started(conversation: String, model: String)
    /// More of the answer as `remote::shown` gives it: what was sent is always the beginning of what is sent next.
    case text(String)
    case tool(call: String, name: String, title: String, state: ToolState)
    case done(conversation: String, stopped: Bool, shown: String)
    case failed(String)
}

/// What became of a paper `add` named (the row of the desktop's `import_url`): added, held already, or why not, and
/// what became of its PDF.
struct Added: Sendable, Equatable {
    enum Outcome: String, Sendable {
        /// New in the library.
        case added
        /// The library had it already: `paper` and `title` are that one's.
        case held
        /// In the computer's trash, not added.
        case inTrash = "in_trash"
        /// The databases do not know the DOI or PMID.
        case notFound = "not_found"
        case failed
        /// Nothing in the address was a paper.
        case notRecognised = "not_recognised"
    }
    enum PDF: String, Sendable {
        /// The paper had its PDF already.
        case had
        /// An open PDF was found and attached.
        case saved
        /// None was found (`none` on the wire): `pdfReason` says why.
        case absent = "none"
    }
    /// What was taken in, when the answer says (`kind`): an article kept as itself or the papers it names, a PDF, a
    /// file of references; nil for a paper named by a text (and for a computer of an earlier build).
    enum Kind: String, Sendable {
        case article, pdf, references
    }
    var outcome: Outcome
    var paper: String
    var title: String
    /// Only with `added` and `held`.
    var pdf: PDF?
    var reason: String
    var pdfReason: String
    var kind: Kind?
    /// A file of references: how many papers came in, and how many of them the library had.
    var count: Int?
    var held: Int?
    /// An article that names papers: each paper's row, in the order the article names them (the first is this row).
    var papers: [Added]
    /// The article a page was read as (`article: {title, site}`): its title and its 公众号 or site.
    var articleTitle: String
    var articleSite: String
    var articleURL: String
    /// The article was kept as a record of its own beside the papers it names (`whole`): this row is the article's.
    var whole: Bool
    /// The tag put on what came in, as the library spells it; empty when none was.
    var tag: String

    /// The answer's `ok`; an outcome this app does not know is read as `failed`, with the reason the computer gave.
    init(_ ok: JSON) {
        outcome = Outcome(rawValue: ok["outcome"].text) ?? .failed
        paper = ok["paperId"].text
        title = ok["title"].text
        pdf = PDF(rawValue: ok["pdf"].text)
        reason = ok["reason"].text
        pdfReason = ok["pdfReason"].text
        kind = Kind(rawValue: ok["kind"].text)
        count = ok["count"].int
        held = ok["held"].int
        papers = ok["papers"].array.map { Added($0) }
        articleTitle = ok["article"]["title"].text
        articleSite = ok["article"]["site"].text
        articleURL = ok["article"]["url"].text
        whole = ok["whole"].bool ?? false
        tag = ok["tag"].text
    }

    /// Whether the paper is in the library now, to be opened there.
    var inLibrary: Bool { (outcome == .added || outcome == .held) && !paper.isEmpty }

    /// Whether the computer took it: a paper added or held, an article kept, a file of references read.
    var taken: Bool { outcome == .added || outcome == .held }

    /// The papers an article named: the row carries `papers` and `article`, with no `kind` of its own.
    var fromArticle: Bool { !whole && !papers.isEmpty && (kind == .article || !articleTitle.isEmpty) }

    /// The papers of an article that are in the library now.
    var papersIn: Int { papers.filter(\.taken).count }
}

/// A part of a `put`: where it starts, the whole's size and hash, whether it is the last, and its bytes (at most
/// `PutPart.most`). The probe is a part of no bytes at 0 that is not the last.
struct PutPart: Sendable, Equatable {
    var upload: String
    var library: String
    var name: String
    var from: Int
    var total: Int
    var sha256: String
    var last: Bool
    var bytes: Data
    /// The file is a web page as the phone showed it: its address, and the tag chosen with it.
    var page: String? = nil
    var tag = ""

    /// `PART_MOST`: the most bytes a part carries.
    static let most = 256 * 1024
}

/// What a `put` part was answered: how many bytes the computer holds of the upload, or, once it has the whole and took
/// it in, what became of it.
enum PutAnswer: Sendable, Equatable {
    case have(Int)
    case taken(Added)
}

/// An event of a `podcast`: the making taken (`again` when it was under way already, asked for before), a turn spoken
/// (how many so far, and how long the sound is), the sound and the script kept as the paper's attachments, or why not.
enum PodcastEvent: Sendable, Equatable {
    case started(again: Bool)
    case progress(turns: Int, seconds: Double)
    case done(sound: String, script: String, seconds: Double)
    /// The making failed, or the request was refused: the computer's sentence, and whether asking again may help.
    case failed(PeerError)
}

/// Whether the computer can answer now.
enum Presence: Sendable, Equatable {
    /// Not known yet: the first request is on its way.
    case connecting
    /// The computer answered lately.
    case here
    /// The relay is reachable and the computer has not been seen for a while (asleep, or the app closed).
    case away
    /// The relay cannot be reached (no network, or the relay is down).
    case offline
    /// The computer ended the pairing.
    case unpaired
}

/// An error a screen shows: the computer's sentence when it gave one, or the app's own.
struct PeerError: Error, Sendable, Equatable, LocalizedError {
    enum Code: String, Sendable {
        case refused, notFound = "not_found", busy, tooNew = "too_new", failed
        /// The computer did not answer in time.
        case away
        /// The relay could not be reached.
        case offline
        /// The pairing is gone.
        case unpaired
        /// The computer speaks a newer protocol than this app.
        case appTooOld
        /// The answer could not be read, or a file's hash did not match.
        case broken
    }
    var code: Code
    var message: String

    var errorDescription: String? { message }

    /// Whether asking again can bring another answer: the computer or the relay away, busy or garbled. What
    /// the computer refused, or found not there, stays so.
    var mayPass: Bool {
        switch code {
        case .away, .offline, .busy, .failed, .broken: true
        case .refused, .notFound, .tooNew, .unpaired, .appTooOld: false
        }
    }

    static func away() -> PeerError { PeerError(code: .away, message: String(localized: "电脑没有回应：它可能睡着了，或者 Wisp Study 没开。")) }
    static func offline() -> PeerError { PeerError(code: .offline, message: String(localized: "连不上中转服务器：手机没有网络，或者中转服务器没有开着。")) }
    /// Offline when the only relay is the computer's own on the local network: the phone may be elsewhere, or not
    /// allowed to reach the local network (the system asks once; refused, only 设置 turns it on again). Said with how
    /// to reach it from elsewhere: a relay set on the computer, learnt by the phone the next time it reaches it.
    static func offlineNear() -> PeerError { PeerError(code: .offline, message: String(localized: "连不上电脑：这次配对只走电脑所在的本机网络，手机要和电脑连着同一个网络，并且允许 Wisp Study 访问本地网络（iPhone 的 设置 › Wisp Study › 本地网络）。要在别的网络里也能用，在电脑的 设置 › 手机 里填上中转服务器，手机回到这个网络里连上一次就会记住它。")) }
    static func unpaired() -> PeerError { PeerError(code: .unpaired, message: String(localized: "和电脑的配对已经取消。")) }
    static func appTooOld() -> PeerError { PeerError(code: .appTooOld, message: String(localized: "电脑上的 Wisp Study 比这个应用新，请更新应用。")) }
    static func cannotScreen() -> PeerError { PeerError(code: .refused, message: String(localized: "这台电脑上的 Wisp Study 还不能从手机筛选：请把它升级到最新版本。")) }
    static func broken() -> PeerError { PeerError(code: .broken, message: String(localized: "收到的内容读不出来。")) }
}

/// The 32 lowercase hex digits of 16 random bytes: request ids and the phone's device id.
func randomHex(bytes count: Int = 16) -> String {
    var generator = SystemRandomNumberGenerator()
    return (0..<count).map { _ in String(format: "%02x", UInt8.random(in: 0...255, using: &generator)) }.joined()
}
