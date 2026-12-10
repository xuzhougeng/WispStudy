import Foundation
import UIKit

/// What waits at a paper's question box: passages quoted (引用给助手) and pieces of pages cut out (框一块问) in its PDF,
/// by library and paper, until the question is sent or the person takes them away. Kept by the app, not by a screen:
/// the reader puts them here and the paper's conversation, opened next or already beside it, shows them as chips.
/// Nothing is put here but by the person's own action; a selection alone is not.
@MainActor
@Observable
final class Quoting {
    struct Chip: Identifiable, Hashable {
        enum Kind: Hashable {
            case passage(Passage)
            case cut(Cut)
        }
        let id = UUID()
        var kind: Kind
    }

    private(set) var chips: [String: [Chip]] = [:]

    static func key(library: String, paper: String) -> String { library + "/" + paper }

    func chips(library: String, paper: String) -> [Chip] { chips[Self.key(library: library, paper: paper)] ?? [] }

    /// Puts a chip at the paper's box; why not when the box holds as many of its kind as a question takes.
    func add(_ kind: Chip.Kind, library: String, paper: String, takes: Takes) -> String? {
        let key = Self.key(library: library, paper: paper)
        var held = chips[key] ?? []
        switch kind {
        case .passage(let passage):
            if held.contains(where: { $0.kind == kind }) { return nil }
            if held.passages.count >= takes.quotes { return String(localized: "一个问题最多带 \(takes.quotes) 段原文。先发出去，或者去掉一段。") }
            if passage.text.count > takes.quoteChars { return String(localized: "引用的一段原文太长了：一段最多 \(takes.quoteChars) 个字。") }
        case .cut(let cut):
            if held.cuts.count >= takes.pictures { return String(localized: "一个问题最多带 \(takes.pictures) 张图。先发出去，或者去掉一张。") }
            if held.cuts.reduce(cut.data.count, { $0 + $1.data.count }) > takes.pictureBytes { return String(localized: "图加起来太大了：先发出去，或者去掉一张。") }
        }
        held.append(Chip(kind: kind))
        chips[key] = held
        return nil
    }

    func remove(_ id: UUID, library: String, paper: String) {
        let key = Self.key(library: library, paper: paper)
        chips[key]?.removeAll { $0.id == id }
        if chips[key]?.isEmpty == true { chips[key] = nil }
    }

    /// The chips sent with a question: they leave the box.
    func take(library: String, paper: String) -> [Chip] {
        chips.removeValue(forKey: Self.key(library: library, paper: paper)) ?? []
    }

    func forget() { chips = [:] }
}

extension [Quoting.Chip] {
    var passages: [Passage] { compactMap { if case .passage(let p) = $0.kind { p } else { nil } } }
    var cuts: [Cut] { compactMap { if case .cut(let c) = $0.kind { c } else { nil } } }
}
