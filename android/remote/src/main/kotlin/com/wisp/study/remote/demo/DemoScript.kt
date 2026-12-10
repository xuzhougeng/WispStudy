package com.wisp.study.remote.demo

import com.wisp.study.remote.OpenLink
import com.wisp.study.remote.Question
import com.wisp.study.remote.ToolState

/**
 * The demo's assistant: a few questions it knows by their words, in Chinese or English, each with the tool lines the
 * computer's assistant would show and citations into the demo's PDF; one answer for everything else, which says this
 * is a demo. The same script as the iPhone app's (`ios/WispStudy/Demo/DemoScript.swift`): every quotation is a
 * sentence of the sample article on the page cited.
 */
class DemoScript(private val fixtures: DemoFixtures) {
    data class Tool(val call: String, val name: String, val title: String, val state: ToolState = ToolState.DONE)
    class Reply(val tools: List<Tool>, val text: String)
    /** A citation of the script: a page of the sample article and a sentence on it. */
    class Cite(val page: Int, val quote: String)

    companion object {
        /** The questions offered on an empty conversation of the demo, in the app's language. */
        fun suggestions(chinese: Boolean): List<String> =
            if (chinese) listOf("这篇文章分出了哪些细胞类型？", "细胞是怎么聚类的？", "静止中心是怎么认出来的？")
            else listOf("Which cell types does the article find?", "How were the cells clustered?", "How was the quiescent centre found?")

        val CITES = mapOf(
            "nine" to Cite(3, "Clustering gave nine groups of cells, each matching a known tissue of the root tip."),
            "total" to Cite(1, "We profiled 8,412 cells from root tips and grouped them into nine cell types."),
            "scaled" to Cite(2, "Counts of each cell were scaled to 10,000 and log-transformed before principal component analysis"),
            "leiden" to Cite(2, "Cells were clustered with the Leiden algorithm on a graph of 20 nearest neighbours, at a resolution of 0.6."),
            "stress" to Cite(2, "Genes known to respond to protoplasting were removed before clustering"),
            "qc" to Cite(4, "The quiescent centre was the smallest cluster, with 96 cells, and was recognised by the expression of WOX5."),
            "recluster" to Cite(4, "Re-clustering the stem-cell niche separated these cells from their neighbouring initials."),
            "identities" to Cite(4, "An atlas like this one is a map of identities, not of lineages."),
        )

        const val LABEL = "Demo 2026"

        /** The answer cut into pieces of a few characters to be streamed; a link is never cut, so that what was sent stays the beginning of what is sent next. */
        fun pieces(text: String): List<String> {
            val pieces = mutableListOf<String>()
            var rest = text
            while (rest.isNotEmpty()) {
                if (rest.startsWith("[")) {
                    val close = rest.indexOf(')')
                    if (close >= 0) {
                        pieces += rest.substring(0, close + 1)
                        rest = rest.substring(close + 1)
                        continue
                    }
                }
                // Six characters as Swift counts them: a surrogate pair is not split.
                var end = 0
                var count = 0
                while (end < rest.length && count < 6) {
                    end += if (Character.isHighSurrogate(rest[end]) && end + 1 < rest.length) 2 else 1
                    count++
                }
                val next = rest.substring(0, end)
                val bracket = next.indexOf('[')
                val cut = if (bracket > 0) next.substring(0, bracket) else next
                pieces += cut
                rest = rest.substring(cut.length)
            }
            return pieces
        }
    }

    fun reply(question: Question): Reply {
        val text = question.text.lowercase()
        val chinese = question.text.any { it in '一'..'鿿' }
        fun has(vararg words: String) = words.any { it in text }
        val title = fixtures.demoPaper?.title ?: "Cell Identity Along a Model Root Tip"
        // A passage quoted or a piece cut out: the demo's answers are written beforehand and cannot read them, which it
        // says, with what came, as a computer's assistant would be given it. No words of its own: the phone's language.
        if (question.quotes.isNotEmpty() || question.pictures.isNotEmpty()) {
            val zh = if (question.text.isEmpty()) java.util.Locale.getDefault().language == "zh" else chinese
            val pages = (question.quotes.map { it.page } + question.pictures.map { it.page }).joinToString(if (zh) "、" else ", ")
            val quotes = question.quotes.size
            val pictures = question.pictures.size
            return Reply(emptyList(), if (zh) "这里收到了 $quotes 段引用的原文和 $pictures 张框出的图（第 $pages 页）。演示里的回答是预先写好的，读不了它们；连上自己的电脑后，电脑上的助手会连同页码一起读到它们，再回答。"
                else "This got $quotes quoted passage(s) and $pictures cut-out picture(s) (page $pages). The demo's answers are written beforehand and cannot read them; paired with your own computer, its assistant reads them with their pages and answers.")
        }
        fun read(what: String) = listOf(
            Tool("t1", "get_paper", if (chinese) "读文献记录" else "Read the paper's record"),
            Tool("t2", "read_fulltext_section", what),
        )
        if (has("细胞类型", "几类", "哪些细胞", "cell type", "cell-type", "types of cell")) {
            return Reply(read(if (chinese) "读结果部分" else "Read the results"), if (chinese) """
文章把 8,412 个细胞分成了**九类**，每一类对应根尖里一种已知的组织 ${cite("nine")} ${cite("total")}：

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

外层组织的细胞最多，根冠一类就占了约 ${'$'}1556 / 8412 \approx 18.5\%${'$'}。这是演示用的示例文章，数字是虚构的。
""".trim() else """
The article sorts its 8,412 cells into **nine types**, each matching a known tissue of the root tip ${cite("nine")} ${cite("total")}:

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

The outer tissues hold the most cells; the root cap alone is ${'$'}1556 / 8412 \approx 18.5\%${'$'} of the atlas. This is the demo's sample article, and its numbers are invented.
""".trim())
        }
        if (has("聚类", "归一", "怎么分", "cluster", "normali")) {
            return Reply(read(if (chinese) "读方法部分" else "Read the methods"), if (chinese) """
分两步。

1. **归一化**：每个细胞的计数先缩放到 10,000，再取对数 ${cite("scaled")}：
${'$'}${'$'}\tilde{x}_{ij} = \log\left(1 + 10^{4} \cdot \frac{x_{ij}}{\sum_k x_{ik}}\right)${'$'}${'$'}
其中 ${'$'}x_{ij}${'$'} 是基因 ${'$'}j${'$'} 在细胞 ${'$'}i${'$'} 中的计数。
2. **聚类**：取前 30 个主成分，在 20 个近邻的图上用 Leiden 算法聚类，分辨率 0.6 ${cite("leiden")}。

对原生质体制备有反应的基因在聚类前去掉了，免得酶解的应激自成一类 ${cite("stress")}。
""".trim() else """
In two steps.

1. **Normalisation**: each cell's counts are scaled to 10,000 and log-transformed ${cite("scaled")}:
${'$'}${'$'}\tilde{x}_{ij} = \log\left(1 + 10^{4} \cdot \frac{x_{ij}}{\sum_k x_{ik}}\right)${'$'}${'$'}
where ${'$'}x_{ij}${'$'} is the count of gene ${'$'}j${'$'} in cell ${'$'}i${'$'}.
2. **Clustering**: the first 30 principal components, a graph of 20 nearest neighbours, and the Leiden algorithm at a resolution of 0.6 ${cite("leiden")}.

Genes that respond to protoplasting were left out first, so the stress of digestion would not form a cluster of its own ${cite("stress")}.
""".trim())
        }
        if (has("静止中心", "干细胞", "wox5", "quiescent", "stem cell", "stem-cell", "qc")) {
            val search = Tool("t1", "search_fulltext", if (chinese) "在全文里找 “quiescent centre”" else "Search the full text for “quiescent centre”")
            return Reply(listOf(search) + read(if (chinese) "读结果部分" else "Read the results"), if (chinese) """
靠标记基因 *WOX5*：静止中心是最小的一类，只有 96 个细胞 ${cite("qc")}。

第一次聚类时，这些细胞挤在内皮层那一类的边上；把干细胞微环境单独再聚一次类，才和周围的原始细胞分开 ${cite("recluster")}。

> 作者也提醒，这样的图谱说的是细胞**像谁**，不是谁**来自**谁 ${cite("identities")}。
""".trim() else """
By the marker gene *WOX5*: the quiescent centre is the smallest cluster, with only 96 cells ${cite("qc")}.

In the first clustering these cells sat at the edge of the endodermis; only re-clustering the stem-cell niche on its own set them apart from the initials around them ${cite("recluster")}.

> The authors add that such an atlas says which cells **resemble** each other, not which cell **came from** which ${cite("identities")}.
""".trim())
        }
        if (has("总结", "概括", "讲了什么", "主要", "summar", "about", "overview", "main point")) {
            return Reply(read(if (chinese) "通读全文" else "Read the whole text"), if (chinese) """
*$title* 是一篇演示用的示例文章。它说了三件事：

- 根尖的 8,412 个细胞分成九类，各对应一种组织 ${cite("total")}；
- 归一化后用 Leiden 算法聚类 ${cite("leiden")}；
- 静止中心最小，要单独再聚一次类才分得开 ${cite("recluster")}。

点任何一处引文，就打开 PDF 的那一页，那句话已经标出。
""".trim() else """
*$title* is the demo's sample article. It says three things:

- the 8,412 cells of the root tip fall into nine types, one for each tissue ${cite("total")};
- they were clustered with the Leiden algorithm after normalisation ${cite("leiden")};
- the quiescent centre is the smallest, and needs a second clustering of its own ${cite("recluster")}.

Touch any citation to open the PDF at its page, with the sentence marked.
""".trim())
        }
        return Reply(emptyList(), if (chinese) """
这是演示：这里没有连着电脑，回答都是事先写好的。演示里的助手认得这几个问题：

- 这篇文章分出了哪些细胞类型？
- 细胞是怎么聚类的？
- 静止中心是怎么认出来的？

和电脑上的 Wisp Study 配对之后，问题由电脑上的助手回答，它读得到你的文献库和全文。
""".trim() else """
This is the demo: no computer is connected, and the answers are written beforehand. The demo's assistant knows these questions:

- Which cell types does the article find?
- How were the cells clustered?
- How was the quiescent centre found?

Once paired with Wisp Study on your computer, questions are answered by its assistant, which reads your libraries and their full texts.
""".trim())
    }

    /** A citation as `remote::shown` writes one: a Markdown link to the page, with the quotation. */
    fun cite(key: String): String {
        val cite = CITES[key] ?: return ""
        val paper = fixtures.demoPaper ?: return ""
        val link = OpenLink(paper.library, paper.paper, cite.page, paper.file, cite.quote)
        return "[$LABEL p.${cite.page}](${link.address})"
    }
}
