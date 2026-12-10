import Foundation

/// The demo's assistant: a few questions it knows by their words, in Chinese or English, each with
/// the tool lines the computer's assistant would show and citations into the demo's PDF; one answer
/// for everything else, which says this is a demo. Every quotation is a sentence of the sample
/// article on the page cited (ios/Demo/article/typeset.swift); a test holds them against the PDF.
struct DemoScript: Sendable {
    struct Tool: Sendable, Equatable {
        var call: String
        var name: String
        var title: String
        var state: ToolState = .done
    }
    struct Reply: Sendable {
        var tools: [Tool]
        var text: String
    }
    /// A citation of the script: a page of the sample article and a sentence on it.
    struct Cite: Sendable {
        var page: Int
        var quote: String
    }

    let fixtures: DemoFixtures

    /// The questions offered on an empty conversation of the demo, in the app's language.
    static var suggestions: [String] {
        isChinese ? ["这篇文章分出了哪些细胞类型？", "细胞是怎么聚类的？", "静止中心是怎么认出来的？"] : ["Which cell types does the article find?", "How were the cells clustered?", "How was the quiescent centre found?"]
    }

    static var isChinese: Bool { Locale.preferredLanguages.first?.hasPrefix("zh") ?? true }

    static let cites: [String: Cite] = [
        "nine": Cite(page: 3, quote: "Clustering gave nine groups of cells, each matching a known tissue of the root tip."),
        "total": Cite(page: 1, quote: "We profiled 8,412 cells from root tips and grouped them into nine cell types."),
        "scaled": Cite(page: 2, quote: "Counts of each cell were scaled to 10,000 and log-transformed before principal component analysis"),
        "leiden": Cite(page: 2, quote: "Cells were clustered with the Leiden algorithm on a graph of 20 nearest neighbours, at a resolution of 0.6."),
        "stress": Cite(page: 2, quote: "Genes known to respond to protoplasting were removed before clustering"),
        "qc": Cite(page: 4, quote: "The quiescent centre was the smallest cluster, with 96 cells, and was recognised by the expression of WOX5."),
        "recluster": Cite(page: 4, quote: "Re-clustering the stem-cell niche separated these cells from their neighbouring initials."),
        "identities": Cite(page: 4, quote: "An atlas like this one is a map of identities, not of lineages."),
    ]

    func reply(to question: Question) -> Reply {
        let text = question.text.lowercased()
        let chinese = question.text.unicodeScalars.contains { (0x4E00...0x9FFF).contains($0.value) }
        func has(_ words: String...) -> Bool { words.contains { text.contains($0) } }
        let paper = fixtures.demoPaper
        let title = paper?.title ?? "Cell Identity Along a Model Root Tip"
        // A passage quoted or a piece cut out: the demo's answers are written beforehand and cannot read them, which it
        // says, with what came, as a computer's assistant would be given it.
        if !question.quotes.isEmpty || !question.pictures.isEmpty {
            // A question of no words of its own is answered in the app's language.
            let zh = question.text.isEmpty ? Bundle.main.preferredLocalizations.first?.hasPrefix("zh") ?? true : chinese
            let pages = (question.quotes.map(\.page) + question.pictures.map(\.page)).map(String.init).joined(separator: zh ? "、" : ", ")
            let quotes = question.quotes.count, pictures = question.pictures.count
            let said = zh
                ? "这里收到了 \(quotes) 段引用的原文和 \(pictures) 张框出的图（第 \(pages) 页）。演示里的回答是预先写好的，读不了它们；连上自己的电脑后，电脑上的助手会连同页码一起读到它们，再回答。"
                : "This got \(quotes) quoted passage(s) and \(pictures) cut-out picture(s) (page \(pages)). The demo's answers are written beforehand and cannot read them; paired with your own computer, its assistant reads them with their pages and answers."
            return Reply(tools: [], text: said)
        }
        func read(_ what: String) -> [Tool] {
            [Tool(call: "t1", name: "get_paper", title: chinese ? "读文献记录" : "Read the paper's record"),
             Tool(call: "t2", name: "read_fulltext_section", title: what)]
        }
        if has("细胞类型", "几类", "哪些细胞", "cell type", "cell-type", "types of cell") {
            return Reply(tools: read(chinese ? "读结果部分" : "Read the results"), text: chinese ? """
            文章把 8,412 个细胞分成了**九类**，每一类对应根尖里一种已知的组织 \(cite("nine")) \(cite("total"))：

            | 细胞类型 | 细胞数 | 标记基因 |
            |---|---:|---|
            | 根冠 | 1,556 | *SMB* |
            | 表皮（根毛） | 1,532 | *COBL9* |
            | 表皮（非根毛） | 1,288 | *GL2* |
            | 皮层 | 1,104 | *CO2* |
            | 内皮层 | 896 | *SCR* |
            | 中柱鞘 | 712 | *XPP* |
            | 木质部 | 640 | *VND7* |
            | 韧皮部 | 588 | *APL* |
            | 静止中心 | 96 | *WOX5* |

            外层组织的细胞最多，根冠一类就占了约 $1556 / 8412 \\approx 18.5\\%$。这是演示用的示例文章，数字是虚构的。
            """ : """
            The article sorts its 8,412 cells into **nine types**, each matching a known tissue of the root tip \(cite("nine")) \(cite("total")):

            | Cell type | Cells | Marker gene |
            |---|---:|---|
            | Root cap | 1,556 | *SMB* |
            | Epidermis, hair | 1,532 | *COBL9* |
            | Epidermis, non-hair | 1,288 | *GL2* |
            | Cortex | 1,104 | *CO2* |
            | Endodermis | 896 | *SCR* |
            | Pericycle | 712 | *XPP* |
            | Xylem | 640 | *VND7* |
            | Phloem | 588 | *APL* |
            | Quiescent centre | 96 | *WOX5* |

            The outer tissues hold the most cells; the root cap alone is $1556 / 8412 \\approx 18.5\\%$ of the atlas. This is the demo's sample article, and its numbers are invented.
            """)
        }
        if has("聚类", "归一", "怎么分", "cluster", "normali") {
            return Reply(tools: read(chinese ? "读方法部分" : "Read the methods"), text: chinese ? """
            分两步。

            1. **归一化**：每个细胞的计数先缩放到 10,000，再取对数 \(cite("scaled"))：
            $$\\tilde{x}_{ij} = \\log\\left(1 + 10^{4} \\cdot \\frac{x_{ij}}{\\sum_k x_{ik}}\\right)$$
            其中 $x_{ij}$ 是基因 $j$ 在细胞 $i$ 中的计数。
            2. **聚类**：取前 30 个主成分，在 20 个近邻的图上用 Leiden 算法聚类，分辨率 0.6 \(cite("leiden"))。

            对原生质体制备有反应的基因在聚类前去掉了，免得酶解的应激自成一类 \(cite("stress"))。
            """ : """
            In two steps.

            1. **Normalisation**: each cell's counts are scaled to 10,000 and log-transformed \(cite("scaled")):
            $$\\tilde{x}_{ij} = \\log\\left(1 + 10^{4} \\cdot \\frac{x_{ij}}{\\sum_k x_{ik}}\\right)$$
            where $x_{ij}$ is the count of gene $j$ in cell $i$.
            2. **Clustering**: the first 30 principal components, a graph of 20 nearest neighbours, and the Leiden algorithm at a resolution of 0.6 \(cite("leiden")).

            Genes that respond to protoplasting were left out first, so the stress of digestion would not form a cluster of its own \(cite("stress")).
            """)
        }
        if has("静止中心", "干细胞", "wox5", "quiescent", "stem cell", "stem-cell", "qc") {
            return Reply(tools: [Tool(call: "t1", name: "search_fulltext", title: chinese ? "在全文里找 “quiescent centre”" : "Search the full text for “quiescent centre”")] + read(chinese ? "读结果部分" : "Read the results"), text: chinese ? """
            靠标记基因 *WOX5*：静止中心是最小的一类，只有 96 个细胞 \(cite("qc"))。

            第一次聚类时，这些细胞挤在内皮层那一类的边上；把干细胞微环境单独再聚一次类，才和周围的原始细胞分开 \(cite("recluster"))。

            > 作者也提醒，这样的图谱说的是细胞**像谁**，不是谁**来自**谁 \(cite("identities"))。
            """ : """
            By the marker gene *WOX5*: the quiescent centre is the smallest cluster, with only 96 cells \(cite("qc")).

            In the first clustering these cells sat at the edge of the endodermis; only re-clustering the stem-cell niche on its own set them apart from the initials around them \(cite("recluster")).

            > The authors add that such an atlas says which cells **resemble** each other, not which cell **came from** which \(cite("identities")).
            """)
        }
        if has("总结", "概括", "讲了什么", "主要", "summar", "about", "overview", "main point") {
            return Reply(tools: read(chinese ? "通读全文" : "Read the whole text"), text: chinese ? """
            *\(title)* 是一篇演示用的示例文章。它说了三件事：

            - 根尖的 8,412 个细胞分成九类，各对应一种组织 \(cite("total"))；
            - 归一化后用 Leiden 算法聚类 \(cite("leiden"))；
            - 静止中心最小，要单独再聚一次类才分得开 \(cite("recluster"))。

            点任何一处引文，就打开 PDF 的那一页，那句话已经标出。
            """ : """
            *\(title)* is the demo's sample article. It says three things:

            - the 8,412 cells of the root tip fall into nine types, one for each tissue \(cite("total"));
            - they were clustered with the Leiden algorithm after normalisation \(cite("leiden"));
            - the quiescent centre is the smallest, and needs a second clustering of its own \(cite("recluster")).

            Touch any citation to open the PDF at its page, with the sentence marked.
            """)
        }
        return Reply(tools: [], text: chinese ? """
        这是演示：这里没有连着电脑，回答都是事先写好的。演示里的助手认得这几个问题：

        - 这篇文章分出了哪些细胞类型？
        - 细胞是怎么聚类的？
        - 静止中心是怎么认出来的？

        和电脑上的 Wisp Study 配对之后，问题由电脑上的助手回答，它读得到你的文献库和全文。
        """ : """
        This is the demo: no computer is connected, and the answers are written beforehand. The demo's assistant knows these questions:

        - Which cell types does the article find?
        - How were the cells clustered?
        - How was the quiescent centre found?

        Once paired with Wisp Study on your computer, questions are answered by its assistant, which reads your libraries and their full texts.
        """)
    }

    /// A citation as `remote::shown` writes one: a Markdown link to the page, with the quotation.
    func cite(_ key: String) -> String {
        guard let cite = Self.cites[key], let paper = fixtures.demoPaper else { return "" }
        let link = OpenLink(library: paper.library, paper: paper.paper, page: cite.page, file: paper.file, quote: cite.quote)
        return "[\(Self.label) p.\(cite.page)](\(link.address))"
    }

    static let label = "Demo 2026"

    /// The answer cut into pieces of a few characters to be streamed; a link is never cut, so that what
    /// was sent stays the beginning of what is sent next.
    static func pieces(_ text: String) -> [String] {
        var pieces: [String] = []
        var rest = Substring(text)
        while !rest.isEmpty {
            if rest.hasPrefix("["), let close = rest.range(of: ")") {
                pieces.append(String(rest[..<close.upperBound]))
                rest = rest[close.upperBound...]
                continue
            }
            let next = rest.prefix(6)
            let cut = next.firstIndex(of: "[").map { next[..<$0] } ?? next
            pieces.append(String(cut.isEmpty ? next : cut))
            rest = rest.dropFirst((cut.isEmpty ? next : cut).count)
        }
        return pieces
    }
}
