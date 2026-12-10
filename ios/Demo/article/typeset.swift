// Typesets the demo's sample article as a PDF of four pages: headings, a formula,
// a figure drawn here and a table. The text is written for the demo, here,
// so the PDF carries no one else's copyright.
//
//     xcrun swift ios/Demo/article/typeset.swift <out.pdf>
//
// Which sentence is on which page is fixed here, page by page, because the demo's
// scripted answers cite quotations by page (DemoScript.swift) and a test holds them
// against this file's PDF. Its headings are the PDF's outline, which the phones'
// readers show as a way through it.
import CoreGraphics
import CoreText
import Foundation

let pageWidth: CGFloat = 612, pageHeight: CGFloat = 792, margin: CGFloat = 72
let column = pageWidth - 2 * margin

enum Block {
    case title(String)
    case note(String)
    case heading(String)
    case subheading(String)
    case paragraph(String)
    case formula(String)
    case figure(caption: String)
    case table(caption: String, rows: [[String]])
    case reference(String)
}

let pages: [[Block]] = [
    [
        .title("Cell Identity Along a Model Root Tip: A Sample Single-Cell Atlas"),
        .note("Wisp Study Demo Team"),
        .note("A sample article written for the Wisp Study demo. The study, its data and its authors are invented for illustration; no experiment stands behind the numbers."),
        .heading("Abstract"),
        .paragraph("Roots grow from a small group of stem cells at their tip. In this sample article we describe how an atlas of cell identities can be read from single-cell transcriptomes. We profiled 8,412 cells from root tips and grouped them into nine cell types. Each type was recognised by a short list of marker genes. The quiescent centre formed the smallest cluster, with 96 cells."),
        .heading("1 Introduction"),
        .paragraph("The root tip holds every stage of a cell's life in a few hundred micrometres. Stem cells divide near the quiescent centre, their daughters move away from it, and they take on the identity of one of the tissues of the root as they go. Reading the tip from its end to the zone of elongation is therefore close to reading a developmental time course."),
        .paragraph("Until recently such a time course was assembled from a handful of reporter lines, one tissue at a time. Single-cell RNA sequencing measures thousands of genes in thousands of cells at once, so that the tissues and the transitions between them can be found in one experiment rather than assumed beforehand."),
        .paragraph("Here we ask three questions of such a dataset: how many cell types can be told apart, which genes tell them apart, and whether the rare cells of the stem-cell niche can be found among the many cells around them."),
    ],
    [
        .heading("2 Methods"),
        .subheading("2.1 Protoplasts and sequencing"),
        .paragraph("Root tips of 0.5 cm were cut from seedlings grown for five days on vertical plates. Root tips were digested in cellulase and macerozyme for 90 minutes at 22 °C, filtered through a 40 μm strainer and washed twice. Longer digestion lowered the share of living cells, so the time was kept short."),
        .paragraph("Libraries were prepared from about 10,000 protoplasts per sample with a droplet-based kit. Libraries were sequenced to a depth of about 50,000 reads per cell, and reads were mapped to the reference genome before counting."),
        .subheading("2.2 Normalisation and clustering"),
        .paragraph("Cells with fewer than 500 detected genes, or with more than 5% of their reads from organelles, were left out. Counts of each cell were scaled to 10,000 and log-transformed before principal component analysis:"),
        .formula("x̃ᵢⱼ = log( 1 + 10⁴ · xᵢⱼ / Σₖ xᵢₖ )"),
        .paragraph("where xᵢⱼ is the count of gene j in cell i. The first 30 principal components were kept. Cells were clustered with the Leiden algorithm on a graph of 20 nearest neighbours, at a resolution of 0.6. A cluster was named after the tissue whose known marker genes it expressed most strongly."),
        .paragraph("Genes known to respond to protoplasting were removed before clustering, so that the stress of the digestion would not form clusters of its own."),
    ],
    [
        .heading("3 Results"),
        .subheading("3.1 Nine cell types"),
        .paragraph("Clustering gave nine groups of cells, each matching a known tissue of the root tip. The outer tissues held the most cells, and the root cap alone accounted for almost a fifth of the atlas."),
        .figure(caption: "Figure 1. Number of cells in each of the nine clusters, ordered from the outer to the inner tissues."),
        .table(caption: "Table 1. The nine cell types, their size and the marker gene by which each was named.", rows: [
            ["Cell type", "Cells", "Marker gene"],
            ["Root cap", "1,556", "SMB"],
            ["Epidermis, hair", "1,532", "COBL9"],
            ["Epidermis, non-hair", "1,288", "GL2"],
            ["Cortex", "1,104", "CO2"],
            ["Endodermis", "896", "SCR"],
            ["Pericycle", "712", "XPP"],
            ["Xylem", "640", "VND7"],
            ["Phloem", "588", "APL"],
            ["Quiescent centre", "96", "WOX5"],
        ]),
    ],
    [
        .subheading("3.2 The quiescent centre"),
        .paragraph("The quiescent centre was the smallest cluster, with 96 cells, and was recognised by the expression of WOX5. In the first clustering these cells sat at the edge of the endodermis cluster. Re-clustering the stem-cell niche separated these cells from their neighbouring initials."),
        .heading("4 Discussion"),
        .paragraph("An atlas like this one is a map of identities, not of lineages. It says which cells resemble each other, not which cell gave rise to which; the order along the root has to be added from what is known of its anatomy."),
        .paragraph("Pseudotime ordering of the epidermal cells suggested that hair and non-hair fates separate early, before the cells leave the meristem. Protoplasting may change the expression of stress-responsive genes, which were therefore left out of the clustering; a method that fixes cells before digestion would remove this doubt."),
        .heading("References"),
        .reference("Denyer T, Ma X, Klesen S, et al. Spatiotemporal developmental trajectories in the Arabidopsis root revealed using high-throughput single-cell RNA sequencing. Developmental Cell 48, 840–852 (2019)."),
        .reference("Traag VA, Waltman L, van Eck NJ. From Louvain to Leiden: guaranteeing well-connected communities. Scientific Reports 9, 5233 (2019)."),
        .reference("Zhang TQ, Xu ZG, Shang GD, Wang JW. A single-cell RNA sequencing profiles the developmental landscape of Arabidopsis root. Molecular Plant 12, 648–660 (2019)."),
    ],
]

func font(_ name: String, _ size: CGFloat) -> CTFont { CTFontCreateWithName(name as CFString, size, nil) }
let serif = "Times New Roman", sans = "Helvetica Neue", sansBold = "Helvetica Neue Bold", serifItalic = "Times New Roman Italic"
let ink = CGColor(gray: 0.1, alpha: 1), muted = CGColor(gray: 0.4, alpha: 1)

func attributed(_ text: String, _ f: CTFont, color: CGColor = ink, align: CTTextAlignment = .natural, lead: CGFloat = 1.25) -> NSAttributedString {
    var alignment = align
    var spacing = CTFontGetSize(f) * (lead - 1)
    let style = withUnsafePointer(to: &alignment) { a in
        withUnsafePointer(to: &spacing) { s in
            let settings = [
                CTParagraphStyleSetting(spec: .alignment, valueSize: MemoryLayout<CTTextAlignment>.size, value: a),
                CTParagraphStyleSetting(spec: .lineSpacingAdjustment, valueSize: MemoryLayout<CGFloat>.size, value: s),
            ]
            return CTParagraphStyleCreate(settings, settings.count)
        }
    }
    // No ligatures: a quotation is found in the page's text as it was written.
    return NSAttributedString(string: text, attributes: [
        NSAttributedString.Key(kCTFontAttributeName as String): f,
        NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
        NSAttributedString.Key(kCTParagraphStyleAttributeName as String): style,
        NSAttributedString.Key(kCTLigatureAttributeName as String): 0,
    ])
}

/// Draws a text in a box of the given width with its top at `y` (from the page's top); returns its height.
@discardableResult
func draw(_ text: NSAttributedString, in ctx: CGContext, x: CGFloat, y: CGFloat, width: CGFloat) -> CGFloat {
    let setter = CTFramesetterCreateWithAttributedString(text)
    let size = CTFramesetterSuggestFrameSizeWithConstraints(setter, CFRange(), nil, CGSize(width: width, height: .greatestFiniteMagnitude), nil)
    let height = ceil(size.height) + 1
    let rect = CGRect(x: x, y: pageHeight - y - height, width: width, height: height)
    let frame = CTFramesetterCreateFrame(setter, CFRange(), CGPath(rect: rect, transform: nil), nil)
    CTFrameDraw(frame, ctx)
    return height
}

func drawFigure(_ ctx: CGContext, top: CGFloat) -> CGFloat {
    let counts: [(String, Double)] = [("Cap", 1556), ("Hair", 1532), ("Non-hair", 1288), ("Cortex", 1104), ("Endo.", 896), ("Peri.", 712), ("Xylem", 640), ("Phloem", 588), ("QC", 96)]
    let height: CGFloat = 170, left = margin + 36, width = column - 48
    let base = pageHeight - top - height + 24
    let most = 1600.0
    ctx.setStrokeColor(muted); ctx.setLineWidth(0.6)
    ctx.move(to: CGPoint(x: left, y: base)); ctx.addLine(to: CGPoint(x: left + width, y: base)); ctx.strokePath()
    for tick in stride(from: 0.0, through: most, by: 400) {
        let y = base + CGFloat(tick / most) * (height - 40)
        ctx.setStrokeColor(CGColor(gray: 0.85, alpha: 1)); ctx.setLineWidth(0.4)
        ctx.move(to: CGPoint(x: left, y: y)); ctx.addLine(to: CGPoint(x: left + width, y: y)); ctx.strokePath()
        draw(attributed(String(Int(tick)), font(sans, 7), color: muted, align: .right), in: ctx, x: left - 34, y: pageHeight - y - 5, width: 30)
    }
    let slot = width / CGFloat(counts.count)
    for (i, (name, n)) in counts.enumerated() {
        let barHeight = CGFloat(n / most) * (height - 40)
        let x = left + CGFloat(i) * slot + slot * 0.2
        ctx.setFillColor(i == counts.count - 1 ? CGColor(red: 0.62, green: 0.32, blue: 0.18, alpha: 1) : CGColor(red: 0.30, green: 0.45, blue: 0.40, alpha: 1))
        ctx.fill(CGRect(x: x, y: base, width: slot * 0.6, height: max(barHeight, 1.5)))
        draw(attributed(name, font(sans, 7), color: muted, align: .center), in: ctx, x: left + CGFloat(i) * slot, y: pageHeight - base + 3, width: slot)
    }
    return height
}

func drawTable(_ ctx: CGContext, rows: [[String]], top: CGFloat) -> CGFloat {
    let widths: [CGFloat] = [column * 0.5, column * 0.2, column * 0.3]
    var y = top
    ctx.setStrokeColor(ink)
    func rule(_ at: CGFloat, _ w: CGFloat) { ctx.setLineWidth(w); ctx.move(to: CGPoint(x: margin, y: pageHeight - at)); ctx.addLine(to: CGPoint(x: margin + column, y: pageHeight - at)); ctx.strokePath() }
    rule(y, 0.8)
    for (r, row) in rows.enumerated() {
        y += 3
        var x = margin
        var tallest: CGFloat = 0
        for (c, cell) in row.enumerated() {
            let f = r == 0 ? font(sansBold, 8.5) : (c == 2 ? font(serifItalic, 9.5) : font(serif, 9.5))
            tallest = max(tallest, draw(attributed(cell, f, align: c == 1 ? .right : .left), in: ctx, x: x + 4, y: y, width: widths[c] - 12))
            x += widths[c]
        }
        y += tallest + 2
        if r == 0 { rule(y, 0.5) }
    }
    rule(y, 0.8)
    return y - top
}

guard CommandLine.arguments.count == 2 else { print("usage: typeset.swift <out.pdf>"); exit(2) }
let url = URL(fileURLWithPath: CommandLine.arguments[1]) as CFURL
var box = CGRect(x: 0, y: 0, width: pageWidth, height: pageHeight)
let info: [CFString: Any] = [kCGPDFContextTitle: "Cell Identity Along a Model Root Tip: A Sample Single-Cell Atlas", kCGPDFContextAuthor: "Wisp Study Demo Team", kCGPDFContextCreator: "ios/Demo/article/typeset.swift"]
guard let ctx = CGContext(url, mediaBox: &box, info as CFDictionary) else { print("cannot write the PDF"); exit(1) }

/// An entry of the outline: a heading, its page, and the subheadings under it. Only the page: a
/// rectangle given with it is written as `/FitR`, which a reader zooms to.
final class Entry {
    let title: String, page: Int
    var children: [Entry] = []
    init(_ title: String, page: Int) { self.title = title; self.page = page }
    var dictionary: [CFString: Any] {
        var d: [CFString: Any] = [kCGPDFOutlineTitle: title, kCGPDFOutlineDestination: page]
        if !children.isEmpty { d[kCGPDFOutlineChildren] = children.map(\.dictionary) }
        return d
    }
}
var outline: [Entry] = []

for (number, blocks) in pages.enumerated() {
    ctx.beginPDFPage(nil)
    var y = margin
    for block in blocks {
        switch block {
        case .title(let text): y += draw(attributed(text, font(sansBold, 19), lead: 1.15), in: ctx, x: margin, y: y, width: column) + 8
        case .note(let text): y += draw(attributed(text, font(serifItalic, 10), color: muted), in: ctx, x: margin, y: y, width: column) + 6
        case .heading(let text): y += 10; outline.append(Entry(text, page: number + 1)); y += draw(attributed(text, font(sansBold, 12.5)), in: ctx, x: margin, y: y, width: column) + 5
        case .subheading(let text): y += 6; outline.last?.children.append(Entry(text, page: number + 1)); y += draw(attributed(text, font(sansBold, 10.5)), in: ctx, x: margin, y: y, width: column) + 4
        case .paragraph(let text): y += draw(attributed(text, font(serif, 10.5), align: .justified, lead: 1.3), in: ctx, x: margin, y: y, width: column) + 7
        case .formula(let text): y += 4; y += draw(attributed(text, font(serifItalic, 12), align: .center), in: ctx, x: margin, y: y, width: column) + 10
        case .figure(let caption):
            y += 6; y += drawFigure(ctx, top: y)
            y += draw(attributed(caption, font(sans, 8.5), color: muted), in: ctx, x: margin, y: y, width: column) + 14
        case .table(let caption, let rows):
            y += draw(attributed(caption, font(sans, 8.5), color: muted), in: ctx, x: margin, y: y, width: column) + 4
            y += drawTable(ctx, rows: rows, top: y) + 10
        case .reference(let text): y += draw(attributed(text, font(serif, 9), lead: 1.2), in: ctx, x: margin, y: y, width: column) + 5
        }
    }
    if y > pageHeight - margin { print("page \(number + 1) runs over by \(Int(y - (pageHeight - margin))) pt"); exit(1) }
    draw(attributed("\(number + 1)", font(sans, 8), color: muted, align: .center), in: ctx, x: margin, y: pageHeight - 48, width: column)
    ctx.endPDFPage()
}
CGPDFContextSetOutline(ctx, [kCGPDFOutlineChildren: outline.map(\.dictionary)] as CFDictionary)
ctx.closePDF()
print("wrote \(CommandLine.arguments[1])")
