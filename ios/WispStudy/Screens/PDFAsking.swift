import PDFKit
import SwiftUI
import UIKit

// The assistant in the reader (docs/dev/mobile.md, "引用给助手, 框一块问 and 对照译文"): a passage quoted from the
// selection's menu, a box dragged over a figure, a formula or a table and cut out as a picture, and the computer's
// translation drawn on the same pages. The first two wait at the paper's question box as chips (`Quoting`); nothing is
// sent with a question unless the person put it there.

/// The paper's conversation with what was just put at its box: the one beside the PDF when there is one (nothing
/// moves), the one the PDF was opened from (back to it), else a new one, beside the PDF on a wide screen and over it
/// on a phone.
@MainActor
func openPaperTalk(_ router: Router, library: String, paper: String, title: String) {
    let talk = Route.assistant(library: library, paper: paper, conversation: nil, title: title)
    let path = router.path
    let ofPaper: (Route) -> Bool = { route in
        switch route {
        case .assistant(let l, let p, _, _, _): l == library && p == paper
        case .conversation(let l, _, let p): l == library && p == paper
        default: false
        }
    }
    guard let last = path.last, case .pdf = last else { router.path.append(talk); return }
    if path.count >= 2, ofPaper(path[path.count - 2]) {
        if !router.beside(in: router.panes) { router.path.removeLast() }
        return
    }
    if router.panes == .wide, path.count - 1 > router.split {
        router.path.insert(talk, at: path.count - 1)
    } else {
        router.path.append(talk)
    }
}

/// A piece of a page cut out as a picture: drawn from the page itself (not the screen), sharp enough for a model to
/// read a formula, and made small enough for what the question has left of its bytes.
enum PDFCutter {
    /// The longest edge a cut is drawn at, in pixels.
    static let edge: CGFloat = 1600

    /// `region` of `page`, in the page's space (as `PDFView.convert(_:to:)` gives it); nil when it is too small to be a
    /// piece of anything or cannot fit in `budget` bytes.
    static func cut(_ page: PDFPage, region: CGRect, budget: Int) -> Cut? {
        let box = page.bounds(for: .cropBox)
        let region = region.intersection(box)
        guard region.width >= 8, region.height >= 8, let document = page.document else { return nil }
        // Points to pixels: the cut's longer edge at `edge` at most, and never under 2× (a small formula drawn large).
        var scale = min(4, edge / max(region.width, region.height))
        scale = max(scale, min(2, edge / max(region.width, region.height)))
        let number = document.index(for: page) + 1
        for _ in 0..<4 {
            guard let image = draw(page, box: box, region: region, scale: scale) else { return nil }
            for quality in [0.85, 0.7, 0.55] {
                if let data = image.jpegData(compressionQuality: quality), data.count <= budget {
                    return Cut(mimeType: "image/jpeg", data: data, page: number)
                }
            }
            scale *= 0.7
        }
        return nil
    }

    /// The region drawn on white at `scale` pixels a point. The page is drawn whole into a picture the size of its box
    /// and the region taken from it: how a page's box maps to a picture is the page's own business (rotation, a crop box
    /// that does not start at 0), and `thumbnail` keeps to it.
    static func draw(_ page: PDFPage, box: CGRect, region: CGRect, scale: CGFloat) -> UIImage? {
        // The whole page at this scale may be large; the region's pixels are what is kept.
        let whole = CGSize(width: (box.width * scale).rounded(), height: (box.height * scale).rounded())
        guard whole.width * whole.height < 40_000_000 else { return draw(page, box: box, region: region, scale: scale * 0.7) }
        let picture = page.thumbnail(of: whole, for: .cropBox)
        guard let cg = picture.cgImage else { return nil }
        let pixels = CGFloat(cg.width) / box.width
        let crop = CGRect(x: (region.minX - box.minX) * pixels, y: (box.maxY - region.maxY) * pixels, width: region.width * pixels, height: region.height * pixels).integral
        guard let piece = cg.cropping(to: crop) else { return nil }
        return UIImage(cgImage: piece)
    }
}

/// The box being dragged over the pages in 框一块问: a hint until it is drawn, the box as it is drawn, and 取消.
struct BoxOverlay: View {
    let done: (CGRect) -> Void
    let cancel: () -> Void
    @State private var from: CGPoint?
    @State private var to: CGPoint?

    var body: some View {
        GeometryReader { _ in
            ZStack(alignment: .top) {
                Color.black.opacity(0.08)
                    .contentShape(Rectangle())
                    .gesture(
                        DragGesture(minimumDistance: 4, coordinateSpace: .local)
                            .onChanged { drag in
                                if from == nil { from = drag.startLocation }
                                to = drag.location
                            }
                            .onEnded { drag in
                                let rect = Self.rect(drag.startLocation, drag.location)
                                from = nil
                                to = nil
                                done(rect)
                            }
                    )
                if let from, let to {
                    let rect = Self.rect(from, to)
                    Rectangle()
                        .strokeBorder(Palette.accent, style: StrokeStyle(lineWidth: 2, dash: [6, 4]))
                        .background(Palette.accent.opacity(0.12))
                        .frame(width: rect.width, height: rect.height)
                        .position(x: rect.midX, y: rect.midY)
                        .allowsHitTesting(false)
                }
                HStack(spacing: 10) {
                    Text("拖出一个框，框住要问的图、公式或表")
                        .font(.footnote)
                    Button("取消", action: cancel)
                        .font(.footnote.weight(.semibold))
                        .accessibilityIdentifier("box-cancel")
                }
                .padding(.horizontal, 14).padding(.vertical, 8)
                .background(.regularMaterial, in: Capsule())
                .padding(.top, 12)
                .opacity(from == nil ? 1 : 0)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("box-mode")
    }

    static func rect(_ a: CGPoint, _ b: CGPoint) -> CGRect {
        CGRect(x: min(a.x, b.x), y: min(a.y, b.y), width: abs(a.x - b.x), height: abs(a.y - b.y))
    }
}

/// One paragraph of the computer's translation, drawn on the page over the paragraph it translates: on the colour of
/// the page beside it, in the box the paragraph stands in, at the size that fits. An annotation of the page, so it is
/// the page's own size and place at every zoom, and goes where the page goes.
final class FacingAnnotation: PDFAnnotation {
    let words: String
    let size: CGFloat
    let ground: UIColor

    init(_ paragraph: PDFTranslation.Paragraph, on page: PDFPage, ground: UIColor) {
        words = paragraph.text
        size = paragraph.size
        self.ground = ground
        let box = page.bounds(for: .cropBox)
        // From the page's top left in points to the page's space, which runs upwards from its box's bottom left.
        let bounds = CGRect(x: box.minX + paragraph.rect.minX, y: box.maxY - paragraph.rect.maxY, width: paragraph.rect.width, height: paragraph.rect.height)
        super.init(bounds: bounds.insetBy(dx: -1, dy: -1), forType: .stamp, withProperties: nil)
        shouldDisplay = true
        shouldPrint = false
        isReadOnly = true
    }

    required init?(coder: NSCoder) { nil }

    override func draw(with box: PDFDisplayBox, in context: CGContext) {
        UIGraphicsPushContext(context)
        defer { UIGraphicsPopContext() }
        context.saveGState()
        context.setFillColor(ground.cgColor)
        context.fill(bounds)
        // UIKit draws text downwards: the annotation's box is turned over for it.
        context.translateBy(x: bounds.minX, y: bounds.maxY)
        context.scaleBy(x: 1, y: -1)
        let area = CGRect(x: 1, y: 1, width: bounds.width - 2, height: bounds.height - 2)
        let text = Self.fitted(words, in: area.size, from: size)
        text.draw(with: area, options: [.usesLineFragmentOrigin, .usesFontLeading, .truncatesLastVisibleLine], context: nil)
        context.restoreGState()
    }

    /// The words at the largest size up to `from` at which they fit in `size`.
    static func fitted(_ words: String, in size: CGSize, from: CGFloat) -> NSAttributedString {
        var at = max(from, 5)
        while true {
            let style = NSMutableParagraphStyle()
            style.lineBreakMode = .byWordWrapping
            style.lineHeightMultiple = 1.05
            let text = NSAttributedString(string: words, attributes: [.font: UIFont.systemFont(ofSize: at), .foregroundColor: UIColor.black, .paragraphStyle: style])
            // Measured as it is drawn, leading and all, and to the whole point: a line that only just fits is cut.
            let needed = text.boundingRect(with: CGSize(width: size.width, height: .greatestFiniteMagnitude), options: [.usesLineFragmentOrigin, .usesFontLeading], context: nil)
            if ceil(needed.height) <= size.height || at <= 4 { return text }
            at -= 0.5
        }
    }
}

/// The translation shown on a document's pages, or taken off them.
@MainActor
enum PDFFacing {
    static func show(_ translation: PDFTranslation, in document: PDFDocument) {
        for index in 0..<document.pageCount {
            guard let page = document.page(at: index) else { continue }
            let paragraphs = translation.on(page: index + 1)
            guard !paragraphs.isEmpty else { continue }
            let grounds = Grounds(page)
            for paragraph in paragraphs { page.addAnnotation(FacingAnnotation(paragraph, on: page, ground: grounds.at(paragraph.rect))) }
        }
    }

    static func hide(in document: PDFDocument) {
        for index in 0..<document.pageCount {
            guard let page = document.page(at: index) else { continue }
            for annotation in page.annotations where annotation is FacingAnnotation { page.removeAnnotation(annotation) }
        }
    }

    /// The colour of a page around its paragraphs, read off a small picture of it (a coloured box behind an abstract
    /// stays coloured). White where it cannot be read.
    struct Grounds {
        let pixels: [UInt8]
        let width: Int
        let height: Int
        let scale: CGFloat

        init(_ page: PDFPage) {
            let box = page.bounds(for: .cropBox)
            scale = 1
            width = max(Int(box.width), 1)
            height = max(Int(box.height), 1)
            var pixels = [UInt8](repeating: 255, count: width * height * 4)
            let picture = page.thumbnail(of: CGSize(width: width, height: height), for: .cropBox)
            if let cg = picture.cgImage, let context = CGContext(data: &pixels, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) {
                context.draw(cg, in: CGRect(x: 0, y: 0, width: width, height: height))
            }
            self.pixels = pixels
        }

        /// The commonest colour just outside the box's corners and sides (from the page's top left, in points).
        func at(_ rect: CGRect) -> UIColor {
            let around = rect.insetBy(dx: -2, dy: -2)
            let spots = [CGPoint(x: around.minX, y: around.minY), CGPoint(x: around.maxX, y: around.minY), CGPoint(x: around.minX, y: around.maxY), CGPoint(x: around.maxX, y: around.maxY), CGPoint(x: around.midX, y: around.minY), CGPoint(x: around.midX, y: around.maxY)]
            var counts: [UInt32: Int] = [:]
            for spot in spots {
                let x = Int(spot.x * scale), y = Int(spot.y * scale)
                guard x >= 0, y >= 0, x < width, y < height else { continue }
                // A bitmap context keeps its top row first.
                let at = (y * width + x) * 4
                let colour = UInt32(pixels[at]) << 16 | UInt32(pixels[at + 1]) << 8 | UInt32(pixels[at + 2])
                counts[colour, default: 0] += 1
            }
            guard let colour = counts.max(by: { $0.value < $1.value })?.key else { return .white }
            return UIColor(red: CGFloat(colour >> 16 & 0xFF) / 255, green: CGFloat(colour >> 8 & 0xFF) / 255, blue: CGFloat(colour & 0xFF) / 255, alpha: 1)
        }
    }
}

/// The chips at a paper's question box: each passage quoted, with its page, and each piece cut out, as a picture;
/// each with × to take it away before sending.
struct QuoteChips: View {
    let chips: [Quoting.Chip]
    let remove: (UUID) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(chips) { chip in
                    HStack(alignment: .center, spacing: 8) {
                        switch chip.kind {
                        case .passage(let passage):
                            Image(systemName: "text.quote").foregroundStyle(.secondary)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(verbatim: passage.text)
                                    .font(.footnote)
                                    .lineLimit(2)
                                Text("第 \(passage.page) 页")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                            .frame(maxWidth: 220, alignment: .leading)
                        case .cut(let cut):
                            if let image = UIImage(data: cut.data) {
                                Image(uiImage: image).resizable().scaledToFit()
                                    .frame(maxWidth: 72, maxHeight: 44)
                                    .clipShape(RoundedRectangle(cornerRadius: 4))
                            }
                            Text("第 \(cut.page) 页")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                        Button { remove(chip.id) } label: {
                            Image(systemName: "xmark.circle.fill")
                                .foregroundStyle(.secondary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(Text("去掉"))
                        .accessibilityIdentifier("chip-remove")
                    }
                    .padding(.leading, 10).padding(.trailing, 6).padding(.vertical, 6)
                    .background(RoundedRectangle(cornerRadius: 12, style: .continuous).fill(Color(uiColor: .tertiarySystemFill)))
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("chip")
                }
            }
        }
    }
}

/// What went with a question, drawn in its bubble above its words.
struct GivenView: View {
    let passages: [Passage]
    let cuts: [Cut]

    var body: some View {
        VStack(alignment: .trailing, spacing: 6) {
            ForEach(Array(passages.enumerated()), id: \.offset) { _, passage in
                HStack(alignment: .top, spacing: 6) {
                    Rectangle().fill(Palette.accent.opacity(0.6)).frame(width: 2)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(verbatim: passage.text).font(.footnote).lineLimit(4)
                        Text("第 \(passage.page) 页").font(.caption2).foregroundStyle(.secondary)
                    }
                }
                .fixedSize(horizontal: false, vertical: true)
            }
            if !cuts.isEmpty {
                HStack(spacing: 6) {
                    ForEach(Array(cuts.enumerated()), id: \.offset) { _, cut in
                        if let image = UIImage(data: cut.data) {
                            Image(uiImage: image).resizable().scaledToFit()
                                .frame(maxWidth: 160, maxHeight: 120)
                                .clipShape(RoundedRectangle(cornerRadius: 6))
                                .accessibilityLabel(Text("第 \(cut.page) 页上框出的一块"))
                        }
                    }
                }
            }
        }
    }
}

/// What the reader's bar does for the assistant: 框一块问 on or off, the computer's translation of the PDF and
/// whether it is shown, and what the selection's 引用给助手 does. Kept while the PDF is on screen.
@MainActor
@Observable
final class PDFAsk {
    enum Translated: Equatable {
        /// Not asked yet, or a computer of an earlier build: nothing is offered.
        case unknown
        /// The computer has none of this PDF: offered only to say so.
        case none
        case some(PDFTranslation)
    }
    var boxing = false
    var translated = Translated.unknown
    var facing = false
    /// What the selection menu's 引用给助手 does; nil: the item is not there.
    @ObservationIgnored var quoted: ((PDFSelection) -> Void)?

    /// The translation drawn on the pages of `view`, or taken off them.
    func setFacing(_ on: Bool, in view: PDFView?) {
        guard case .some(let translation) = translated, let document = view?.document else { facing = false; return }
        if on == facing { return }
        facing = on
        if on { PDFFacing.show(translation, in: document) } else { PDFFacing.hide(in: document) }
        view?.clearSelection()
    }

    /// A selection made a passage to quote: its words with their white space made single spaces, and its pages.
    static func passage(of selection: PDFSelection, file: String) -> Passage? {
        let text = (selection.string ?? "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
        guard !text.isEmpty, let document = selection.pages.first?.document else { return nil }
        let pages = selection.pages.map { document.index(for: $0) + 1 }
        return Passage(text: text, page: pages.min() ?? 1, last: pages.max() ?? 1, file: file)
    }
}

extension Image {
    /// A bar's icon while what it turns on is on: on a tint of the accent.
    func lit(_ on: Bool) -> some View {
        padding(4).background(on ? Palette.accent.opacity(0.18) : .clear, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
    }
}
