import CoreGraphics
import Foundation

/// A PDF as the computer read it for the reader (`read_layout`): each page's pieces in reading order, its figures, the
/// places its text cites a numbered reference or names a figure, and its reference list. The phone works nothing of it
/// out; it only finds what a tap or a double tap is on. A computer too old to send it leaves the reader without it.
/// Boxes are in points from a page's top left, as the computer gives them; pages count from 0 here.
struct PDFLayout: Sendable {
    enum Kind: String, Sendable {
        /// A column, or the text of a page of one.
        case column
        /// Text across the columns: a title, the authors, an abstract set wide.
        case across
        /// A figure or table across the columns, shown whole on the way.
        case figure
    }

    struct Piece: Hashable, Sendable {
        let page: Int
        let kind: Kind
        let box: CGRect
    }

    struct Figure: Hashable, Sendable, Identifiable {
        var id: String { key }
        let key: String
        let label: String
        let legend: String
        let page: Int
        /// What to look at: the figure with its caption, or the figure and then its caption on another page.
        let pieces: [Spot]
        /// The picture alone, without its caption.
        var picture: Spot? = nil
    }

    struct Spot: Hashable, Sendable {
        let page: Int
        let box: CGRect
    }

    struct Reference: Hashable, Sendable {
        let number: Int?
        let text: String
        let doi: String
        let paperID: String?
    }

    /// What a tap is on.
    enum Tap: Hashable, Sendable, Identifiable {
        case cited(number: Int, reference: Reference?)
        case figure(Figure)

        var id: String {
            switch self {
            case .cited(let number, _): "cite-\(number)"
            case .figure(let figure): "figure-\(figure.key)"
            }
        }
    }

    let columns: Int
    /// Every page's pieces, page after page: what column-follow goes through.
    let reading: [Piece]
    let figures: [Figure]
    let mentions: [(page: Int, boxes: [CGRect], figures: [Int])]
    let cites: [(page: Int, written: [(number: Int, box: CGRect)])]
    let references: [Reference]

    /// Whether any page stands in columns: column-follow is offered then.
    var follows: Bool { columns >= 2 && !reading.isEmpty }

    /// The answer of `read_layout`; nil when it holds no page.
    init?(_ json: JSON) {
        let pages = json["pages"].array
        guard !pages.isEmpty else { return nil }
        func box(_ value: JSON) -> CGRect? {
            let v = value.array.compactMap(\.double)
            guard v.count == 4, v[2] > v[0], v[3] > v[1] else { return nil }
            return CGRect(x: v[0], y: v[1], width: v[2] - v[0], height: v[3] - v[1])
        }
        columns = json["columns"].int ?? 0
        reading = pages.enumerated().flatMap { page, value in
            value["pieces"].array.compactMap { piece in
                guard let kind = Kind(rawValue: piece["kind"].text), let rect = box(piece["box"]) else { return nil }
                return Piece(page: page, kind: kind, box: rect)
            }
        }
        figures = json["figures"].array.map { f in
            Figure(key: f["key"].text, label: f["label"].text, legend: f["legend"].text, page: (f["page"].int ?? 1) - 1,
                   pieces: f["pieces"].array.compactMap { p in box(p["box"]).map { Spot(page: (p["page"].int ?? 1) - 1, box: $0) } },
                   picture: box(f["picture"]["box"]).map { Spot(page: (f["picture"]["page"].int ?? 1) - 1, box: $0) })
        }
        mentions = json["mentions"].array.map { m in ((m["page"].int ?? 0) - 1, m["boxes"].array.compactMap(box), m["figures"].array.compactMap(\.int)) }
        cites = json["cites"].array.map { c in
            ((c["page"].int ?? 0) - 1, c["written"].array.compactMap { w in
                guard let number = w["number"].int, let rect = box(w["box"]) else { return nil }
                return (number, rect)
            })
        }
        references = json["references"].array.map { r in
            Reference(number: r["number"].int, text: r["text"].text, doi: r["doi"].text, paperID: r["paperId"].string.flatMap { $0.isEmpty ? nil : $0 })
        }
    }

    /// How far a point is from a box: 0 inside it.
    static func away(_ point: CGPoint, _ box: CGRect) -> CGFloat {
        let dx = max(0, box.minX - point.x, point.x - box.maxX)
        let dy = max(0, box.minY - point.y, point.y - box.maxY)
        return (dx * dx + dy * dy).squareRoot()
    }

    /// The piece of a page a point is in, else the nearest of that page; its place in `reading`.
    func piece(at point: CGPoint, page: Int) -> Int? {
        reading.indices.filter { reading[$0].page == page }.min { Self.away(point, reading[$0].box) < Self.away(point, reading[$1].box) }
    }

    /// The entry a number stands under.
    func reference(_ number: Int) -> Reference? {
        references.first { $0.number == number }
    }

    /// What a tap at a point of a page is on: the citation's number or the figure's mention nearest it, within `slop`
    /// points (a finger is wider than a number set small). Nil when it is on neither.
    func tap(at point: CGPoint, page: Int, slop: CGFloat) -> Tap? {
        var best: Tap?
        var nearest = slop
        for cite in cites where cite.page == page {
            for (number, box) in cite.written {
                let away = Self.away(point, box)
                if away <= nearest { nearest = away; best = .cited(number: number, reference: reference(number)) }
            }
        }
        for mention in mentions where mention.page == page {
            guard let figure = mention.figures.lazy.compactMap({ self.figures.indices.contains($0) ? self.figures[$0] : nil }).first else { continue }
            for box in mention.boxes {
                let away = Self.away(point, box)
                // A citation as near wins: a number is smaller than a figure's name.
                if away < nearest || (away == 0 && best == nil) { nearest = away; best = .figure(figure) }
            }
        }
        return best
    }

    /// The parts of a page that are pictures, kept in their own colours when the page is tinted dark.
    func naturals(page: Int) -> [CGRect] {
        // The pictures, not their captions (a figure's piece of `reading` holds its caption): a caption is text, and dark
        // like the rest.
        figures.compactMap(\.picture).filter { $0.page == page }.map(\.box)
    }

    /// The piece of `reading` a figure is shown in: the piece on its page that holds most of it.
    func piece(of figure: Figure) -> Int? {
        guard let spot = figure.pieces.first else { return nil }
        let over = reading.indices.filter { reading[$0].page == spot.page && reading[$0].box.intersects(spot.box) }
        func shared(_ at: Int) -> CGFloat { let i = reading[at].box.intersection(spot.box); return i.width * i.height }
        return over.max { shared($0) < shared($1) } ?? piece(at: spot.box.origin, page: spot.page)
    }
}

/// How a page is tinted for reading: as printed, sepia, or dark (inverted, pictures in their own colours).
enum PageTint: String, CaseIterable, Sendable {
    case off, sepia, dark

    static let key = "pdfTint"
}
