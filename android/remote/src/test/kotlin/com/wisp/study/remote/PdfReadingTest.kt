package com.wisp.study.remote

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.zip.Deflater

/** The reader's own parts: a PDF's outline read from its file, the page a PDF was left at, a search's matches. */
class PdfReadingTest {
    private val demo = File(System.getProperty("wisp.demo"), "demo-article.pdf")

    /** A PDF of these objects, with no cross-reference table: the reader finds objects by scanning for them. */
    private fun pdf(objects: List<Pair<Int, Any>>, trailer: String?): ByteArray {
        val out = ByteArrayOutputStream()
        out.write("%PDF-1.7\n%âã\n".toByteArray(Charsets.ISO_8859_1))
        for ((number, body) in objects) {
            out.write("$number 0 obj\n".toByteArray(Charsets.ISO_8859_1))
            out.write(if (body is ByteArray) body else body.toString().toByteArray(Charsets.ISO_8859_1))
            out.write("\nendobj\n".toByteArray(Charsets.ISO_8859_1))
        }
        trailer?.let { out.write("trailer\n$it\n".toByteArray(Charsets.ISO_8859_1)) }
        out.write("%%EOF\n".toByteArray(Charsets.ISO_8859_1))
        return out.toByteArray()
    }

    private fun utf16(text: String) = "<FEFF" + text.toByteArray(Charsets.UTF_16BE).joinToString("") { "%02X".format(it) } + ">"

    private val pages = listOf(
        2 to "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 3 >>",
        3 to "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
        6 to "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R 5 0 R] /Count 2 >>",
        4 to "<< /Type /Page /Parent 6 0 R >>",
        5 to "<< /Type /Page /Parent 6 0 R >>",
    )

    @Test
    fun theDemosOutlineIsRead() {
        val outline = PdfOutline.read(demo)
        assertEquals(
            listOf("Abstract", "1 Introduction", "2 Methods", "2.1 Protoplasts and sequencing", "2.2 Normalisation and clustering", "3 Results", "3.1 Nine cell types", "3.2 The quiescent centre", "4 Discussion", "References"),
            outline.map { it.title },
        )
        assertEquals(listOf(0, 0, 0, 1, 1, 0, 1, 1, 0, 0), outline.map { it.depth })
        assertEquals(listOf(0, 0, 1, 1, 1, 2, 2, 3, 3, 3), outline.map { it.page })
        // `/XYZ null null null`: the top of the page.
        assertTrue(outline.all { it.top == null })
    }

    @Test
    fun everyKindOfDestinationIsFollowed() {
        val bytes = pdf(
            listOf(
                1 to "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R /Names << /Dests 20 0 R >> /Dests 30 0 R >>",
            ) + pages + listOf(
                10 to "<< /Type /Outlines /First 11 0 R /Last 14 0 R /Count 5 >>",
                11 to "<< /Title (Intro \\(one\\)\\r\\n  first) /Dest [3 0 R /XYZ 0 700 null] /Parent 10 0 R /Next 12 0 R >>",
                12 to "<< /Title ${utf16("方法 Methods")} /A << /S /GoTo /D [4 0 R /FitH 500] >> /First 13 0 R /Last 13 0 R /Next 14 0 R >>",
                13 to "<< /Title (Named in a tree) /Dest (sec.2) /Parent 12 0 R >>",
                // An entry of its own with no page, and its Next leading back round: read once.
                14 to "<< /Title (Part) /First 15 0 R /Last 15 0 R /Next 11 0 R >>",
                15 to "<< /Title (Chapter\\220s end) /Dest /old /Parent 14 0 R /Next 16 0 R >>",
                // No title: left out. A destination to nowhere: left out.
                16 to "<< /Title () /Dest [4 0 R /Fit] /Next 17 0 R >>",
                17 to "<< /Title (Nowhere) /Dest (no.such.name) >>",
                20 to "<< /Kids [21 0 R] >>",
                21 to "<< /Limits [(sec.1) (sec.2)] /Names [(sec.1) [3 0 R /Fit] (sec.2) << /D [5 0 R /XYZ null null null] >>] >>",
                30 to "<< /old [4 0 R /FitR 0 10 100 640] >>",
            ),
            "<< /Root 1 0 R /Size 31 >>",
        )
        assertEquals(
            listOf(
                OutlineEntry("Intro (one) first", 0, 0, 700f),
                OutlineEntry("方法 Methods", 0, 1, 500f),
                OutlineEntry("Named in a tree", 1, 2, null),
                OutlineEntry("Part", 0, 1, null),
                OutlineEntry("Chapter’s end", 1, 1, 640f),
            ),
            PdfOutline.read(bytes),
        )
    }

    @Test
    fun objectsPackedInACompressedStreamAreRead() {
        // The catalog, the outline and its entries in an object stream; the root named by a cross-reference stream.
        val packed = listOf(
            1 to "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R >>",
            10 to "<< /First 11 0 R /Last 12 0 R >>",
            11 to "<< /Title (Packed one) /Dest [3 0 R /XYZ 72 600 0] /Next 12 0 R >>",
            12 to "<< /Title (Packed two) /Dest [5 0 R /Fit] >>",
        )
        val bodies = StringBuilder()
        val header = StringBuilder()
        for ((number, body) in packed) {
            header.append("$number ${bodies.length} ")
            bodies.append(body).append('\n')
        }
        val content = (header.toString() + bodies).toByteArray(Charsets.ISO_8859_1)
        val deflater = Deflater().apply { setInput(content); finish() }
        val buffer = ByteArray(4096)
        val compressed = ByteArrayOutputStream().apply { while (!deflater.finished()) write(buffer, 0, deflater.deflate(buffer)) }.toByteArray()
        fun stream(dict: String, data: ByteArray) = ByteArrayOutputStream().apply {
            write("$dict\nstream\n".toByteArray(Charsets.ISO_8859_1)); write(data); write("\nendstream".toByteArray(Charsets.ISO_8859_1))
        }.toByteArray()
        val bytes = pdf(
            pages + listOf(
                50 to stream("<< /Type /ObjStm /N ${packed.size} /First ${header.length} /Filter /FlateDecode /Length ${compressed.size} >>", compressed),
                // Its data is never read: only its /Root.
                60 to stream("<< /Type /XRef /Root 1 0 R /Size 61 /W [1 2 1] /Length 4 >>", byteArrayOf(1, 2, 3, 4)),
            ),
            trailer = null,
        )
        assertEquals(listOf(OutlineEntry("Packed one", 0, 0, 600f), OutlineEntry("Packed two", 0, 2, null)), PdfOutline.read(bytes))
    }

    @Test
    fun anEncryptedPDFOrJunkHasNoOutline() {
        val encrypted = pdf(
            listOf(1 to "<< /Type /Catalog /Pages 2 0 R /Outlines 10 0 R >>") + pages +
                listOf(10 to "<< /First 11 0 R >>", 11 to "<< /Title (x) /Dest [3 0 R /Fit] >>", 40 to "<< /Filter /Standard /V 2 >>"),
            "<< /Root 1 0 R /Encrypt 40 0 R >>",
        )
        assertTrue(PdfOutline.read(encrypted).isEmpty())
        assertTrue(PdfOutline.read(ByteArray(0)).isEmpty())
        assertTrue(PdfOutline.read("not a pdf at all 1 0 obj << /Title (".toByteArray()).isEmpty())
        // The demo cut short: no error, whatever is left.
        PdfOutline.read(demo.readBytes().copyOf(demo.length().toInt() / 2))
        assertTrue(PdfOutline.read(File("/no/such/file.pdf")).isEmpty())
    }

    @Test
    fun theEntryBeingReadIsTheLastStartingOnThePageOrBefore() {
        val outline = PdfOutline.read(demo)
        assertEquals(1, PdfOutline.current(outline, 0))
        assertEquals(6, PdfOutline.current(outline, 2))
        assertEquals(9, PdfOutline.current(outline, 3))
        assertNull(PdfOutline.current(listOf(OutlineEntry("Late", 0, 2)), 1))
    }

    @Test
    fun thePageIsKeptByLibraryPaperAndFile() {
        var kept: String? = null
        val places = PdfPlaces({ kept }, { kept = it })
        assertNull(places.page("L", "P", "F", demo = false))
        places.keep(7, "L", "P", "F", demo = false)
        places.keep(3, "L", "P", "G", demo = false)
        places.keep(2, "L", "Q", "F", demo = false)
        places.keep(9, "M", "P", "F", demo = false)
        assertEquals(7, places.page("L", "P", "F", demo = false))
        assertEquals(3, places.page("L", "P", "G", demo = false))
        assertEquals(2, places.page("L", "Q", "F", demo = false))
        assertEquals(9, places.page("M", "P", "F", demo = false))
        assertNull(places.page("L", "P", "F", demo = true))
        places.keep(12, "L", "P", "F", demo = false)
        places.keep(0, "L", "P", "F", demo = false)
        places.keep(4, "L", "P", "", demo = false)
        assertEquals(12, places.page("L", "P", "F", demo = false))
        assertNull(places.page("L", "P", "", demo = false))
        // Kept across launches: another reader of the same text.
        assertEquals(9, PdfPlaces({ kept }, {}).page("M", "P", "F", demo = false))
    }

    @Test
    fun thePDFsLeftLongestAgoGoFirst() {
        var kept: String? = null
        val places = PdfPlaces({ kept }, { kept = it }, cap = 3)
        places.keep(1, "L", "A", "F", demo = false)
        places.keep(1, "L", "B", "F", demo = false)
        places.keep(1, "L", "C", "F", demo = false)
        places.keep(2, "L", "A", "F", demo = false)
        places.keep(5, "L", "D", "F", demo = false)
        assertEquals(2, places.page("L", "A", "F", demo = false))
        assertNull(places.page("L", "B", "F", demo = false))
        assertEquals(1, places.page("L", "C", "F", demo = false))
        assertEquals(5, places.page("L", "D", "F", demo = false))
    }

    @Test
    fun findsStartOnThePageBeingRead() {
        var finds = Finds.from(listOf(0, 0, 2, 3, 3), page = 2)
        assertEquals(2, finds.index)
        finds = finds.step(1)
        assertEquals(3, finds.index)
        finds = finds.step(1).step(1)
        assertEquals("round the end", 0, finds.index)
        assertEquals("and back round the start", 4, finds.step(-1).index)
        assertEquals("none after the page: the first", 0, Finds.from(listOf(0, 1), page = 3).index)
        assertNull(Finds.from(emptyList(), page = 1).index)
        assertNull(Finds.from(emptyList(), page = 1).step(1).index)
    }

    @Test
    fun aSelectionTakesWholeWords() {
        val text = "An atlas like this one is a map of identities, not of lineages. It says which cell's stem-cell fate"
        fun span(start: Int, end: Int) = wordSpan(text, start, end)?.let { text.substring(it.first, it.last + 1) }
        val like = text.indexOf("this")
        // A press: the word under the finger, wherever in it.
        assertEquals("this", span(like, like))
        assertEquals("this", span(like + 1, like + 1))
        assertEquals("this", span(like + 4, like + 4))
        // Dragged: from the word it began in to the word it reached, either way round.
        val far = text.indexOf("lineages") + 3
        assertEquals("this one is a map of identities, not of lineages", span(like + 1, far))
        assertEquals("this one is a map of identities, not of lineages", span(far, like + 1))
        // Past a word's end into its full stop: the stop is taken, the word kept whole.
        assertEquals("lineages.", span(text.indexOf("lineages") + 2, text.indexOf("lineages.") + 9))
        assertEquals("cell's", span(text.indexOf("cell's") + 2, text.indexOf("cell's") + 2))
        assertEquals("stem-cell", span(text.indexOf("stem-cell") + 1, text.indexOf("stem-cell") + 1))
        // White space alone is nothing; a sign or a Han character is itself.
        assertNull(wordSpan("a   b", 2, 2))
        assertEquals("(", wordSpan("x (y)", 2, 2)?.let { "x (y)".substring(it.first, it.last + 1) })
        assertEquals("根", wordSpan("植物根尖", 2, 2)?.let { "植物根尖".substring(it.first, it.last + 1) })
        assertEquals("根尖", wordSpan("植物根尖", 2, 4)?.let { "植物根尖".substring(it.first, it.last + 1) })
        assertNull(wordSpan("", 0, 0))
        assertEquals("end", wordSpan("the end", 7, 7)?.let { "the end".substring(it.first, it.last + 1) })
    }
}
