import PDFKit
import SwiftUI

/// A page of a PDF drawn in the tint chosen for reading: sepia over the page, or the page inverted to a dark ground
/// with its pictures (`naturals`, the computer's figures) drawn again in their own colours. Every page of a document
/// the reader opens is one (`PDFKitView` makes the document's delegate say so), drawn by the view and by the column
/// reader alike.
final class TintedPage: PDFPage, @unchecked Sendable {
    /// Set on the main thread before a redraw; read where the page is drawn.
    nonisolated(unsafe) var tint: PageTint = .off
    /// The page's pictures, in points from its top left as the computer gives them.
    nonisolated(unsafe) var naturals: [CGRect] = []

    static let sepia = CGColor(red: 0.957, green: 0.925, blue: 0.847, alpha: 1)

    override func draw(with box: PDFDisplayBox, to context: CGContext) {
        super.draw(with: box, to: context)
        let tint = tint
        guard tint != .off else { return }
        let bounds = self.bounds(for: box)
        context.saveGState()
        switch tint {
        case .off: break
        case .sepia:
            context.setBlendMode(.multiply)
            context.setFillColor(Self.sepia)
            context.fill(bounds)
        case .dark:
            // White to a dark grey, black to a light one: inverted, then softened.
            context.setBlendMode(.difference)
            context.setFillColor(gray: 1, alpha: 1)
            context.fill(bounds)
            context.setBlendMode(.multiply)
            context.setFillColor(gray: 0.76, alpha: 1)
            context.fill(bounds)
            context.setBlendMode(.plusLighter)
            context.setFillColor(gray: 30.0 / 255, alpha: 1)
            context.fill(bounds)
        }
        context.restoreGState()
        guard tint == .dark else { return }
        for natural in naturals {
            let rect = CGRect(x: bounds.minX + natural.minX, y: bounds.maxY - natural.maxY, width: natural.width, height: natural.height).intersection(bounds)
            guard !rect.isNull, rect.width > 1, rect.height > 1 else { continue }
            context.saveGState()
            context.clip(to: rect)
            context.setFillColor(gray: 1, alpha: 1)
            context.fill(rect)
            super.draw(with: box, to: context)
            context.restoreGState()
        }
    }
}

/// The document's pages made `TintedPage`s.
final class TintedPages: NSObject, PDFDocumentDelegate, Sendable {
    static let shared = TintedPages()
    func classForPage() -> AnyClass { TintedPage.self }
}

extension PDFDocument {
    /// A document whose pages are drawn tinted (`TintedPage`).
    static func tinted(url: URL) -> PDFDocument? {
        guard let document = PDFDocument(url: url) else { return nil }
        document.delegate = TintedPages.shared
        return document
    }

    /// The same of a PDF's bytes.
    static func tinted(data: Data) -> PDFDocument? {
        guard let document = PDFDocument(data: data) else { return nil }
        document.delegate = TintedPages.shared
        return document
    }

    /// The tint and the pictures of every page, before the pages are drawn again.
    @MainActor func tint(_ tint: PageTint, layout: PDFLayout?) {
        for index in 0..<pageCount {
            guard let page = page(at: index) as? TintedPage else { continue }
            page.tint = tint
            page.naturals = layout?.naturals(page: index) ?? []
        }
    }
}

extension PageTint {
    /// The ground the pages stand on.
    var ground: UIColor {
        switch self {
        case .off: .secondarySystemBackground
        case .sepia: UIColor(red: 0.86, green: 0.82, blue: 0.74, alpha: 1)
        case .dark: UIColor(white: 0.06, alpha: 1)
        }
    }

    var label: LocalizedStringKey {
        switch self {
        case .off: "原色"
        case .sepia: "护眼"
        case .dark: "夜间"
        }
    }
}

/// A piece of a page drawn as a picture `width` points wide: a column, a figure, the part of a page a card shows.
enum PieceDrawing {
    /// One page drawn at a time, off the main thread.
    static let queue = DispatchQueue(label: "pdf-pieces", qos: .userInitiated)

    static func image(of page: PDFPage, box: CGRect, width: CGFloat, scale: CGFloat) -> UIImage {
        let crop = page.bounds(for: .cropBox)
        let s = width / max(box.width, 1)
        let size = CGSize(width: width, height: (box.height * s).rounded(.up))
        let format = UIGraphicsImageRendererFormat()
        format.scale = scale
        format.opaque = true
        return UIGraphicsImageRenderer(size: size, format: format).image { context in
            let cg = context.cgContext
            cg.setFillColor(gray: 1, alpha: 1)
            cg.fill(CGRect(origin: .zero, size: size))
            // The page's space runs upwards from its crop box's corner; the box is from the top left.
            cg.translateBy(x: 0, y: size.height)
            cg.scaleBy(x: s, y: -s)
            cg.translateBy(x: -(crop.minX + box.minX), y: -(crop.maxY - box.maxY))
            page.draw(with: .cropBox, to: cg)
        }
    }

    /// A page handed to the drawing queue: PDFKit draws a page from any thread, and the queue draws one at a time.
    private struct Handed: @unchecked Sendable { let page: PDFPage }

    @MainActor static func drawn(_ page: PDFPage, box: CGRect, width: CGFloat, scale: CGFloat) async -> UIImage {
        let handed = Handed(page: page)
        return await withCheckedContinuation { done in
            queue.async { done.resume(returning: image(of: handed.page, box: box, width: width, scale: scale)) }
        }
    }
}

/// A piece drawn to the width it is given, tinted as the pages are; a tap on it is a tap on its page.
struct PieceView: View {
    let document: PDFDocument
    let piece: PDFLayout.Piece
    let tint: PageTint
    var tap: ((CGPoint, CGFloat) -> Void)?
    var double: ((CGPoint) -> Void)?
    @State private var image: UIImage?
    @Environment(\.displayScale) private var displayScale

    var body: some View {
        GeometryReader { proxy in
            let width = proxy.size.width
            ZStack {
                Color(tint == .dark ? UIColor(white: 0.12, alpha: 1) : .white)
                if let image { Image(uiImage: image).resizable() }
            }
            .contentShape(Rectangle())
            .gesture(
                SpatialTapGesture(count: 2).onEnded { value in
                    let s = width / max(piece.box.width, 1)
                    double?(CGPoint(x: piece.box.minX + value.location.x / s, y: piece.box.minY + value.location.y / s))
                }
                .exclusively(before: SpatialTapGesture(count: 1).onEnded { value in
                    let s = width / max(piece.box.width, 1)
                    // The point of the page, and how far a finger reaches there.
                    tap?(CGPoint(x: piece.box.minX + value.location.x / s, y: piece.box.minY + value.location.y / s), 14 / s)
                }),
                including: tap == nil && double == nil ? .subviews : .all
            )
            .task(id: "\(Int(width))-\(tint.rawValue)") {
                guard width > 1, let page = document.page(at: piece.page) else { return }
                image = await PieceDrawing.drawn(page, box: piece.box, width: width, scale: min(displayScale, 2))
            }
        }
        .aspectRatio(piece.box.width / max(piece.box.height, 1), contentMode: .fit)
        .accessibilityElement()
        .accessibilityLabel(Text("第 \(piece.page + 1) 页"))
    }
}

/// Column-follow: the paper's pieces one under the other, each fitted to the width, so that the end of a column is
/// followed by the next (the right column, then the next page's left) and a figure across the columns is passed
/// whole. A double tap goes back to the pages, at the place tapped.
struct ColumnReader: View {
    let document: PDFDocument
    let layout: PDFLayout
    let tint: PageTint
    /// The piece to start at and where in it (0 its top, 1 its foot).
    let start: (index: Int, at: CGFloat)
    @Binding var top: Int?
    let tapped: (PDFLayout.Tap) -> Void
    let leave: (Int, CGPoint) -> Void

    var body: some View {
        ScrollViewReader { scroller in
            ScrollView {
                LazyVStack(spacing: 12) {
                    ForEach(layout.reading.indices, id: \.self) { index in
                        let piece = layout.reading[index]
                        PieceView(document: document, piece: piece, tint: tint, tap: { point, slop in
                            if let hit = layout.tap(at: point, page: piece.page, slop: slop) { tapped(hit) }
                        }, double: { point in leave(piece.page, point) })
                        .shadow(color: .black.opacity(0.12), radius: 2, y: 1)
                        .id(index)
                    }
                }
                .scrollTargetLayout()
                .padding(.horizontal, 6)
                .padding(.vertical, 12)
            }
            .scrollPosition(id: $top, anchor: .top)
            .background(Color(tint.ground))
            .onAppear { scroller.scrollTo(start.index, anchor: UnitPoint(x: 0.5, y: start.at)) }
        }
        .accessibilityIdentifier("pdf-columns")
    }
}

/// A citation's card: the entry of the reference list its number stands under, and the paper when the library has it.
struct CiteCard: View {
    let library: String
    let number: Int
    let reference: PDFLayout.Reference?
    let open: (String) -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("参考文献 \(number)").font(.headline)
            if let reference {
                ScrollView {
                    Text(verbatim: reference.text).font(.callout).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 220)
                .fixedSize(horizontal: false, vertical: true)
                HStack {
                    if let paper = reference.paperID {
                        Button { dismiss(); open(paper) } label: { Label("打开", systemImage: "doc.text") }
                            .buttonStyle(.borderedProminent)
                            .accessibilityIdentifier("cite-open")
                    }
                    if !reference.doi.isEmpty, let url = URL(string: "https://doi.org/\(reference.doi)") {
                        Link(destination: url) { Text(verbatim: "doi:\(reference.doi)").lineLimit(1) }.font(.footnote)
                    }
                }
            } else {
                Text("参考文献表里没有认出这一条。").font(.callout).foregroundStyle(.secondary)
            }
        }
        .padding(20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .presentationDetents([.height(reference == nil ? 140 : 300), .medium])
        .accessibilityIdentifier("cite-card")
    }
}

/// A figure's card: the figure as the page shows it, its label and legend, and the way to its page.
struct FigureCard: View {
    let document: PDFDocument
    let figure: PDFLayout.Figure
    let tint: PageTint
    let go: () -> Void
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                HStack {
                    Text(verbatim: figure.label.isEmpty ? figure.key : figure.label).font(.headline)
                    Spacer()
                    Button { dismiss(); go() } label: { Text("第 \(figure.page + 1) 页") }
                        .font(.subheadline)
                        .accessibilityIdentifier("figure-go")
                }
                ForEach(figure.pieces, id: \.self) { spot in
                    PieceView(document: document, piece: PDFLayout.Piece(page: spot.page, kind: .figure, box: spot.box), tint: tint == .dark ? .dark : .off)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                }
                if !figure.legend.isEmpty {
                    Text(verbatim: figure.legend).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
                }
            }
            .padding(20)
        }
        .presentationDetents([.medium, .large])
        .accessibilityIdentifier("figure-card")
    }
}
