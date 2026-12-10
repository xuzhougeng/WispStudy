import CoreSpotlight
import UniformTypeIdentifiers

/// The titles of the papers the phone was shown, in the system's search (Spotlight). They are taken from what the
/// computer answered (`list_papers`, `get_paper`) while paired, never in the demo; a result opens the paper; 取消配对,
/// on either side, takes them all out. The index stays on the phone (docs/dev/mobile.md, "The phone").
@MainActor
final class Spotlight {
    /// One paper as the system's search shows it. Its `id` is the paper's `wisp-study://open` link, which a result
    /// hands back when it is tapped.
    struct Entry: Equatable, Sendable {
        var library: String
        var paper: String
        var title: String
        /// Authors, year and journal, then the library's name.
        var detail: String
        var keywords: [String]

        var id: String { OpenLink(library: library, paper: paper).address }
    }

    static let shared = Spotlight()

    private let index: CSSearchableIndex?
    /// What was given to the index since the app started, so a list read again is not written again.
    private var given: [String: Entry] = [:]

    init(index: CSSearchableIndex? = CSSearchableIndex.isIndexingAvailable() ? .default() : nil) {
        self.index = index
    }

    /// The papers of an answer of the computer: a list's or one paper's. `names` are the libraries' names by id
    /// (from `hello`), for an answer that does not say its library's.
    nonisolated static func entries(tool: String, args: [String: JSON], answer: JSON, names: [String: String]) -> [Entry] {
        let library = args["library"]?.text ?? ""
        guard !library.isEmpty else { return [] }
        let records: [JSON]
        switch tool {
        case "list_papers": records = answer["papers"].array
        case "get_paper": records = [answer]
        default: return []
        }
        let said = answer["library"].text
        let name = said.isEmpty || tool != "list_papers" ? names[library] ?? "" : said
        return records.compactMap { entry($0, library: library, libraryName: name) }
    }

    nonisolated static func entry(_ record: JSON, library: String, libraryName: String) -> Entry? {
        let paper = record["id"].text
        let title = record["title"].text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !paper.isEmpty, !title.isEmpty else { return nil }
        let year = record["year"].int.map(String.init) ?? record["year"].text
        let byline = [record["authors"].text, year, record["journal"].text].filter { !$0.isEmpty }.joined(separator: " · ")
        let detail = [byline, libraryName].filter { !$0.isEmpty }.joined(separator: "\n")
        let keywords = [record["doi"].text, libraryName].filter { !$0.isEmpty }
        return Entry(library: library, paper: paper, title: title, detail: detail, keywords: keywords)
    }

    /// The paper a tapped result names, or nil for anything else.
    nonisolated static func opened(_ activity: NSUserActivity) -> OpenLink? {
        guard activity.activityType == CSSearchableItemActionType, let id = activity.userInfo?[CSSearchableItemActivityIdentifier] as? String, let link = OpenLink(id), !link.paper.isEmpty else { return nil }
        return OpenLink(library: link.library, paper: link.paper)
    }

    /// Gives the index what an answer of the computer showed of papers.
    func saw(tool: String, args: [String: JSON], answer: JSON, names: [String: String]) {
        let fresh = Self.entries(tool: tool, args: args, answer: answer, names: names).filter { given[$0.id] != $0 }
        guard let index, !fresh.isEmpty else { return }
        for entry in fresh { given[entry.id] = entry }
        index.indexSearchableItems(fresh.map(Self.item)) { _ in }
    }

    /// Takes every title out: the pairing ended.
    func forget() {
        given = [:]
        index?.deleteAllSearchableItems { _ in }
    }

    nonisolated static func item(_ entry: Entry) -> CSSearchableItem {
        let attributes = CSSearchableItemAttributeSet(contentType: .content)
        attributes.title = entry.title
        attributes.displayName = entry.title
        attributes.contentDescription = entry.detail
        attributes.keywords = entry.keywords
        let item = CSSearchableItem(uniqueIdentifier: entry.id, domainIdentifier: entry.library, attributeSet: attributes)
        // Kept until the pairing ends (or the system drops it), not the default month.
        item.expirationDate = .distantFuture
        return item
    }
}
