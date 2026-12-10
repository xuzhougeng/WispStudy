package com.wisp.study.remote

import kotlinx.serialization.json.JsonElement
import kotlin.math.hypot
import kotlin.math.max

/** A box of a page in points from its top left, as the computer gives it ([left, top, right, bottom]). */
data class Box(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    val width get() = right - left
    val height get() = bottom - top

    operator fun contains(at: Pair<Float, Float>) = at.first in left..right && at.second in top..bottom

    /** How far a point is from the box: 0 inside it. */
    fun away(x: Float, y: Float): Float = hypot(max(0f, max(left - x, x - right)), max(0f, max(top - y, y - bottom)))

    fun overlaps(other: Box) = left < other.right && other.left < right && top < other.bottom && other.top < bottom

    companion object {
        fun of(json: JsonElement): Box? {
            val v = json.list.mapNotNull { it.double?.toFloat() }
            return if (v.size == 4 && v[2] > v[0] && v[3] > v[1]) Box(v[0], v[1], v[2], v[3]) else null
        }
    }
}

/** What a piece of a page is: a column (or the text of a page of one), text across the columns, a figure across them. */
enum class PieceKind { COLUMN, ACROSS, FIGURE }

/** A piece of a page as it is read: its page (from 0), what it is and where. */
data class LayoutPiece(val page: Int, val kind: PieceKind, val box: Box)

/** A figure or table where the PDF shows it: what to look at, each piece on its page (from 0), figure before caption. */
data class LayoutFigure(val key: String, val label: String, val legend: String, val page: Int, val pieces: List<Pair<Int, Box>>, val picture: Pair<Int, Box>? = null)

/** An entry of the paper's reference list, with the paper of the library it is, if any. */
data class Reference(val number: Int?, val text: String, val doi: String, val paperId: String?)

/** What a tap on a page is on: a citation's number (and its entry, when the list has one), or a figure named. */
sealed class LayoutTap {
    data class Cited(val number: Int, val reference: Reference?) : LayoutTap()
    data class Figure(val figure: LayoutFigure) : LayoutTap()
}

/**
 * A PDF as the computer read it for the reader (`read_layout`): each page's pieces in reading order, its figures, the
 * places its text cites a numbered reference or names a figure, and its reference list. The phone works nothing of it
 * out; it only finds what a tap or a double tap is on. A computer too old to send it leaves the reader without it.
 */
class PdfLayout(
    val columns: Int,
    /** Every page's pieces, page after page: what column-follow goes through. */
    val reading: List<LayoutPiece>,
    val figures: List<LayoutFigure>,
    private val mentions: List<Pair<Int, Pair<List<Box>, List<Int>>>>,
    private val cites: List<Pair<Int, List<Pair<Int, Box>>>>,
    val references: List<Reference>,
) {
    /** Whether any page stands in columns: column-follow is offered then. */
    val follows get() = columns >= 2 && reading.isNotEmpty()

    /** The piece of a page (from 0) a point is in, else the nearest of that page; its place in [reading]. */
    fun pieceAt(page: Int, x: Float, y: Float): Int? =
        reading.indices.filter { reading[it].page == page }.minByOrNull { reading[it].box.away(x, y) }

    /** The entry a number stands under. */
    fun reference(number: Int): Reference? = references.firstOrNull { it.number == number }

    /**
     * What a tap at a point of a page (from 0) is on: the citation's number or the figure's mention nearest it, within
     * [slop] points (a finger is wider than a number set small). Null when it is on neither.
     */
    fun tap(page: Int, x: Float, y: Float, slop: Float): LayoutTap? {
        var best: LayoutTap? = null
        var nearest = slop
        for ((on, written) in cites) {
            if (on != page) continue
            for ((number, box) in written) {
                val away = box.away(x, y)
                if (away <= nearest) { nearest = away; best = LayoutTap.Cited(number, reference(number)) }
            }
        }
        for ((on, mention) in mentions) {
            if (on != page) continue
            val figure = mention.second.firstNotNullOfOrNull { figures.getOrNull(it) } ?: continue
            for (box in mention.first) {
                val away = box.away(x, y)
                // A citation as near wins: a number is smaller than a figure's name.
                if (away < nearest || away == 0f && best == null) { nearest = away; best = LayoutTap.Figure(figure) }
            }
        }
        return best
    }

    /** The parts of a page (from 0) that are pictures, kept in their own colours when the page is tinted dark. */
    fun naturals(page: Int): List<Box> =
        // The pictures, not their captions (a figure's piece of [reading] holds its caption): a caption is text, and dark
        // like the rest.
        figures.mapNotNull { it.picture }.filter { it.first == page }.map { it.second }

    /** The piece of [reading] a figure is shown in: the piece on its page that holds most of it. */
    fun pieceOf(figure: LayoutFigure): Int? {
        val (page, box) = figure.pieces.firstOrNull() ?: return null
        return reading.indices.filter { reading[it].page == page && reading[it].box.overlaps(box) }.maxByOrNull { at ->
            val b = reading[at].box
            (minOf(b.right, box.right) - maxOf(b.left, box.left)) * (minOf(b.bottom, box.bottom) - maxOf(b.top, box.top))
        } ?: pieceAt(page, box.left, box.top)
    }

    companion object {
        /** The answer of `read_layout`; null when it holds no page. */
        fun read(json: JsonElement): PdfLayout? {
            val reading = json.at("pages").list.flatMapIndexed { page, p ->
                p.at("pieces").list.mapNotNull { piece ->
                    val kind = when (piece.at("kind").text) { "column" -> PieceKind.COLUMN; "across" -> PieceKind.ACROSS; "figure" -> PieceKind.FIGURE; else -> null }
                    val box = Box.of(piece.at("box"))
                    if (kind != null && box != null) LayoutPiece(page, kind, box) else null
                }
            }
            if (json.at("pages").list.isEmpty()) return null
            val figures = json.at("figures").list.map { f ->
                LayoutFigure(
                    f.at("key").text, f.at("label").text, f.at("legend").text, (f.at("page").int ?: 1) - 1,
                    f.at("pieces").list.mapNotNull { piece -> Box.of(piece.at("box"))?.let { (piece.at("page").int ?: 1) - 1 to it } },
                    Box.of(f.at("picture").at("box"))?.let { (f.at("picture").at("page").int ?: 1) - 1 to it },
                )
            }
            val mentions = json.at("mentions").list.map { m ->
                (m.at("page").int ?: 0) - 1 to (m.at("boxes").list.mapNotNull { Box.of(it) } to m.at("figures").list.mapNotNull { it.int })
            }
            val cites = json.at("cites").list.map { c ->
                (c.at("page").int ?: 0) - 1 to c.at("written").list.mapNotNull { w -> val n = w.at("number").int; val b = Box.of(w.at("box")); if (n != null && b != null) n to b else null }
            }
            val references = json.at("references").list.map { r ->
                Reference(r.at("number").int, r.at("text").text, r.at("doi").text, r.at("paperId").str?.takeIf { it.isNotEmpty() })
            }
            return PdfLayout(json.at("columns").int ?: 0, reading, figures, mentions, cites, references)
        }
    }
}

/** How a page is tinted for reading: as printed, sepia, or dark (inverted, pictures in their own colours). */
enum class PageTint(val key: String) {
    OFF("off"), SEPIA("sepia"), DARK("dark");

    companion object {
        fun of(key: String?): PageTint = entries.firstOrNull { it.key == key } ?: OFF
    }
}
