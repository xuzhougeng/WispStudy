package com.wisp.study.remote

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * The reader's layout against `crates/core/data/layout_sample.json`: what the computer answers `read_layout` for a
 * paper of two columns under a title, a figure across both on its second page, and a list of six references.
 */
class PdfLayoutTest {
    private val json = parseJson(File(System.getProperty("wisp.layout")).readBytes())!!
    private val layout = PdfLayout.read(json)!!

    @Test
    fun theColumnsAreReadInOrderThroughAPage() {
        assertTrue(layout.follows)
        assertEquals(2, layout.columns)
        val first = layout.reading.filter { it.page == 0 }
        assertEquals(listOf(PieceKind.ACROSS, PieceKind.COLUMN, PieceKind.COLUMN), first.map { it.kind })
        // The left column, then the right: side by side, from the same height.
        assertTrue(first[1].box.right <= first[2].box.left + 10)
        assertEquals(first[1].box.top, first[2].box.top, 1f)
        val second = layout.reading.filter { it.page == 1 }
        assertEquals(listOf(PieceKind.COLUMN, PieceKind.COLUMN, PieceKind.FIGURE, PieceKind.COLUMN, PieceKind.COLUMN), second.map { it.kind })
        // Above the figure, the figure whole, under it.
        assertTrue(second[1].box.bottom <= second[2].box.top + 10 && second[2].box.bottom <= second[3].box.top + 10)
        assertTrue(second[2].box.width > second[0].box.width * 1.8f)
        // Page after page.
        assertEquals(layout.reading.map { it.page }, layout.reading.map { it.page }.sorted())
    }

    @Test
    fun aDoubleTapIsOnThePieceItHits() {
        val left = layout.reading[1]
        val right = layout.reading[2]
        assertEquals(1, layout.pieceAt(0, left.box.left + 20, left.box.top + 100))
        assertEquals(2, layout.pieceAt(0, right.box.right - 20, right.box.bottom - 5))
        // In the gutter's margin, or below everything: the nearest of the page.
        assertEquals(2, layout.pieceAt(0, right.box.right + 30, right.box.top + 50))
        assertNull(layout.pieceAt(9, 10f, 10f))
    }

    @Test
    fun aTapOnANumberIsItsReference() {
        val cite = json.at("cites").list.first { c -> c.at("numbers").list.map { it.int } == listOf(2, 3) }
        val page = cite.at("page").int!! - 1
        val three = Box.of(cite.at("written").list.first { it.at("number").int == 3 }.at("box"))!!
        val hit = layout.tap(page, (three.left + three.right) / 2, (three.top + three.bottom) / 2, 6f)
        assertEquals(LayoutTap.Cited(3, layout.reference(3)), hit)
        assertEquals("Named, A. B. Salt at the tip of the root. Plant J. 31, 10-23 (2011).", (hit as LayoutTap.Cited).reference!!.text)
        // A finger beside it reaches it; further off, nothing.
        assertNotNull(layout.tap(page, three.right + 4, three.top, 6f))
        assertNull(layout.tap(page, three.right + 40, three.top - 40, 6f))
        // The second entry is a paper of the library, the first is not.
        assertEquals("p2", layout.reference(2)!!.paperId)
        assertNull(layout.reference(1)!!.paperId)
        assertNull(layout.reference(99))
    }

    @Test
    fun aTapOnAFiguresNameIsTheFigure() {
        val mention = json.at("mentions").list.first()
        val box = Box.of(mention.at("boxes").at(0))!!
        val hit = layout.tap(mention.at("page").int!! - 1, box.left + 2, (box.top + box.bottom) / 2, 6f)
        val figure = (hit as LayoutTap.Figure).figure
        assertEquals("figure 1", figure.key)
        assertEquals("Fig. 1", figure.label)
        assertEquals(1, figure.page)
        // It is shown in the piece across the columns, and kept in its colours on a dark page.
        assertEquals(PieceKind.FIGURE, layout.reading[layout.pieceOf(figure)!!].kind)
        assertTrue(layout.naturals(1).isNotEmpty())
        assertTrue(layout.naturals(0).isEmpty())
        // The caption under the picture is text, dark like the rest.
        assertTrue(layout.naturals(1).all { it.bottom <= 380f })
    }

    @Test
    fun theNearestNumberWinsAndNothingIsOnNothing() {
        val near = PdfLayout(
            2, listOf(LayoutPiece(0, PieceKind.COLUMN, Box(0f, 0f, 100f, 100f))), emptyList(), emptyList(),
            listOf(0 to listOf(6 to Box(10f, 10f, 13f, 15f), 7 to Box(15f, 10f, 18f, 15f))), emptyList(),
        )
        assertEquals(LayoutTap.Cited(6, null), near.tap(0, 12f, 12f, 8f))
        assertEquals(LayoutTap.Cited(7, null), near.tap(0, 17.5f, 12f, 8f))
        assertNull(near.tap(1, 12f, 12f, 8f))
    }

    @Test
    fun thePhoneCallsWhatTheComputerAllows() {
        // The app refuses a tool before sending it unless it is in its own copy of `remote::ALLOWED`.
        val source = File(System.getProperty("wisp.remote")!!).readText()
        val listed = Regex("""pub const ALLOWED: \[&str; \d+] = \[([^\]]*)]""").find(source)!!.groupValues[1]
        assertEquals(Regex("\"([a-z_]+)\"").findAll(listed).map { it.groupValues[1] }.toSet(), ALLOWED)
    }

    @Test
    fun anOlderComputersAnswerIsNoLayout() {
        assertNull(PdfLayout.read(parseJson("{}")!!))
        val bare = PdfLayout.read(parseJson("""{"pages": [{"size": [612, 792], "columns": 1, "pieces": [{"kind": "column", "box": [50, 50, 550, 700]}]}]}""")!!)!!
        assertFalse(bare.follows)
        assertNull(bare.tap(0, 100f, 100f, 10f))
    }

    @Test
    fun aTintIsKeptByItsKey() {
        assertEquals(PageTint.SEPIA, PageTint.of("sepia"))
        assertEquals(PageTint.OFF, PageTint.of(null))
        assertEquals(PageTint.OFF, PageTint.of("purple"))
    }
}
