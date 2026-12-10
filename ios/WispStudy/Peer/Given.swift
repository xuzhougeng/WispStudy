import CoreGraphics
import Foundation

/// What a question carries besides its words (docs/dev/mobile.md, "引用给助手, 框一块问 and 对照译文"): passages quoted
/// from a PDF and pieces of its pages cut out as pictures. Nothing goes with a question unless the person put it there.

/// A passage selected in a PDF and quoted for the next question (引用给助手). The computer writes it before the question
/// as it writes one selected at the desk, with the paper's label and the page.
struct Passage: Sendable, Hashable {
    var text: String
    /// The page (from 1) it begins on, and the one it ends on.
    var page: Int
    var last: Int
    /// The file it was selected in (a file's id as `get_paper` gives it); empty: the paper's PDF.
    var file: String = ""

    var json: JSON {
        var fields: [String: JSON] = ["text": .string(text), "page": .number(Double(page))]
        if last > page { fields["last"] = .number(Double(last)) }
        if !file.isEmpty { fields["file"] = .string(file) }
        return .object(fields)
    }
}

/// A piece of a page cut out as a picture (框一块问).
struct Cut: Sendable, Hashable {
    /// `image/jpeg` or `image/png`.
    var mimeType: String
    var data: Data
    /// The page (from 1) it was cut from, for the chip.
    var page: Int
}

/// What a computer says it takes with a question (`hello`'s `takes`); nil from a computer of an earlier build, which
/// would pass passages and pictures over without a word, so none are sent to it.
struct Takes: Sendable, Equatable {
    var quotes: Int
    var quoteChars: Int
    var pictures: Int
    var pictureBytes: Int

    init?(_ takes: JSON) {
        guard case .object = takes, let quotes = takes["quotes"].int, let pictures = takes["pictures"].int else { return nil }
        self.quotes = quotes
        self.quoteChars = takes["quoteChars"].int ?? 4000
        self.pictures = pictures
        self.pictureBytes = takes["pictureBytes"].int ?? 0
    }

    init(quotes: Int, quoteChars: Int, pictures: Int, pictureBytes: Int) {
        (self.quotes, self.quoteChars, self.pictures, self.pictureBytes) = (quotes, quoteChars, pictures, pictureBytes)
    }

    /// What the demo takes, the bounds of `remote.rs`.
    static let demo = Takes(quotes: 6, quoteChars: 4000, pictures: 4, pictureBytes: 384 << 10)

    /// Why these passages and pictures cannot go with one question, in words for the person; nil when they can.
    func refusal(passages: [Passage], cuts: [Cut]) -> String? {
        if passages.count > quotes { return String(localized: "一个问题最多带 \(quotes) 段原文。") }
        if passages.contains(where: { $0.text.count > quoteChars }) { return String(localized: "引用的一段原文太长了：一段最多 \(quoteChars) 个字。") }
        if cuts.count > pictures { return String(localized: "一个问题最多带 \(pictures) 张图。") }
        if cuts.reduce(0, { $0 + $1.data.count }) > pictureBytes { return String(localized: "图太大了：一个问题的图加起来最多 \(pictureBytes >> 10) KB。") }
        return nil
    }
}

extension Question {
    /// The `ask` as it goes on the wire: its head, and its body (the pictures one after another, each listed in the
    /// head with its type and size).
    var wire: (head: JSON, body: Data) {
        var head: [String: JSON] = ["do": "ask", "library": .string(library), "paper": paper.json, "conversation": conversation.json, "text": .string(text)]
        if !quotes.isEmpty { head["quotes"] = .array(quotes.map(\.json)) }
        if !pictures.isEmpty { head["pictures"] = .array(pictures.map { ["mimeType": .string($0.mimeType), "size": .number(Double($0.data.count))] }) }
        return (.object(head), pictures.reduce(into: Data()) { $0.append($1.data) })
    }
}

/// What the computer translated of a PDF (`read_pdf_translation`, the desktop's 对照译文): each paragraph with the page
/// and the box it stands in, to be drawn in its place over the original.
struct PDFTranslation: Sendable, Equatable {
    struct Paragraph: Sendable, Equatable {
        /// The page, from 1.
        var page: Int
        /// Where it stands, in points from the page's top left.
        var rect: CGRect
        /// The size it is set in to fit there.
        var size: CGFloat
        var heading: Bool
        var text: String
    }
    /// How many paragraphs the PDF has to translate, and how many are.
    var paragraphs: Int
    var translated: Int
    var passages: [Paragraph]

    init(_ answer: JSON) {
        paragraphs = answer["paragraphs"].int ?? 0
        passages = answer["passages"].array.compactMap { row in
            let box = row["rect"].array.compactMap(\.double)
            guard box.count == 4, box[2] > box[0], box[3] > box[1], let page = row["page"].int, page > 0, !row["text"].text.isEmpty else { return nil }
            return Paragraph(page: page, rect: CGRect(x: box[0], y: box[1], width: box[2] - box[0], height: box[3] - box[1]), size: CGFloat(row["size"].double ?? 10), heading: row["heading"].bool ?? false, text: row["text"].text)
        }
        translated = answer["translated"].int ?? passages.count
    }

    /// The paragraphs of a page (from 1).
    func on(page: Int) -> [Paragraph] { passages.filter { $0.page == page } }
}
