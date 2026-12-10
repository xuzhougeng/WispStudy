package com.wisp.study.remote

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject

// What a question carries besides its words (docs/dev/mobile.md, "引用给助手, 框一块问 and 对照译文"): passages quoted from
// a PDF and pieces of its pages cut out as pictures. Nothing goes with a question unless the person put it there.

/** A passage selected in a PDF and quoted for the next question (引用给助手), written by the computer as one selected at the desk. */
data class Passage(
    val text: String,
    /** The page (from 1) it begins on, and the one it ends on. */
    val page: Int,
    val last: Int = page,
    /** The file it was selected in (a file's id as `get_paper` gives it); empty: the paper's PDF. */
    val file: String = "",
) {
    fun json(): JsonObject {
        val fields = linkedMapOf<String, Any?>("text" to text, "page" to page)
        if (last > page) fields["last"] = last
        if (file.isNotEmpty()) fields["file"] = file
        return toJson(fields) as JsonObject
    }
}

/** A piece of a page cut out as a picture (框一块问). */
class Cut(
    /** `image/jpeg` or `image/png`. */
    val mimeType: String,
    val bytes: ByteArray,
    /** The page (from 1) it was cut from, for the chip. */
    val page: Int,
)

/**
 * What a computer says it takes with a question (`hello`'s `takes`); null from a computer of an earlier build, which would
 * pass passages and pictures over without a word, so none are sent to it.
 */
data class Takes(val quotes: Int, val quoteChars: Int, val pictures: Int, val pictureBytes: Int) {
    /** Why these passages and pictures cannot go with one question, or null when they can. */
    fun refusal(passages: List<Passage>, cuts: List<Cut>): Refusal? = when {
        passages.size > quotes -> Refusal.QUOTES
        passages.any { it.text.length > quoteChars } -> Refusal.QUOTE_LONG
        cuts.size > pictures -> Refusal.PICTURES
        cuts.sumOf { it.bytes.size } > pictureBytes -> Refusal.PICTURES_LARGE
        else -> null
    }

    enum class Refusal { QUOTES, QUOTE_LONG, PICTURES, PICTURES_LARGE }

    companion object {
        fun of(takes: JsonElement): Takes? {
            val quotes = takes.at("quotes").int ?: return null
            val pictures = takes.at("pictures").int ?: return null
            return Takes(quotes, takes.at("quoteChars").int ?: 4000, pictures, takes.at("pictureBytes").int ?: 0)
        }

        /** What the demo takes, the bounds of `remote.rs`. */
        val DEMO = Takes(6, 4000, 4, 384 shl 10)
    }
}

/** The `ask` as it goes on the wire: its head's fields, and its body (the pictures one after another, each listed in the head with its type and size). */
fun Question.wire(): Pair<Map<String, Any?>, ByteArray> {
    val head = linkedMapOf<String, Any?>("do" to "ask", "library" to library, "paper" to paper, "conversation" to conversation, "text" to text)
    if (quotes.isNotEmpty()) head["quotes"] = quotes.map { it.json() }
    if (pictures.isNotEmpty()) head["pictures"] = pictures.map { mapOf("mimeType" to it.mimeType, "size" to it.bytes.size) }
    val body = pictures.fold(ByteArray(0)) { all, cut -> all + cut.bytes }
    return head to body
}

/**
 * What the computer translated of a PDF (`read_pdf_translation`, the desktop's 对照译文): each paragraph with the page and
 * the box it stands in, drawn in its place over the original.
 */
class PdfTranslation(val paragraphs: Int, val translated: Int, val passages: List<Paragraph>) {
    /** [left], [top], [right], [bottom] in points from the page's top left; [size] the size it is set in to fit there. */
    data class Paragraph(val page: Int, val left: Float, val top: Float, val right: Float, val bottom: Float, val size: Float, val heading: Boolean, val text: String)

    /** The paragraphs of a page (from 1). */
    fun on(page: Int): List<Paragraph> = passages.filter { it.page == page }

    companion object {
        fun of(answer: JsonElement): PdfTranslation {
            val passages = answer.at("passages").list.mapNotNull { row ->
                val box = row.at("rect").list.mapNotNull { it.double?.toFloat() }
                val page = row.at("page").int ?: 0
                val text = row.at("text").text
                if (box.size != 4 || box[2] <= box[0] || box[3] <= box[1] || page < 1 || text.isEmpty()) return@mapNotNull null
                Paragraph(page, box[0], box[1], box[2], box[3], row.at("size").double?.toFloat() ?: 10f, row.at("heading").bool ?: false, text)
            }
            return PdfTranslation(answer.at("paragraphs").int ?: 0, answer.at("translated").int ?: passages.size, passages)
        }
    }
}
