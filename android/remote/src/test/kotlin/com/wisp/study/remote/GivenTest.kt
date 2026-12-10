package com.wisp.study.remote

import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.security.SecureRandom

/** What a question carries besides its words (引用给助手, 框一块问) and the translation a reader shows (对照译文). */
class GivenTest {
    private val passage = Passage("the quiescent centre divides rarely", 3, 4, "F-2")
    /** A PNG's signature and header of a 640×480 picture, as a cut would begin. */
    private val png = byteArrayOf(0x89.toByte(), 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 2, 0x80.toByte(), 0, 0, 1, 0xe0.toByte(), 8, 2, 0, 0, 0)
    private val jpeg = byteArrayOf(0xff.toByte(), 0xd8.toByte(), 0xff.toByte(), 0xe0.toByte(), 1, 2, 3)

    @Test
    fun aQuoteAndAPictureGoInTheAskAsTheComputerReadsThem() {
        val question = Question("L-1", "P-1", null, "这块图说明什么？", listOf(passage, Passage("one page", 5)), listOf(Cut("image/png", png, 2), Cut("image/jpeg", jpeg, 6)))
        val (fields, body) = question.wire()
        val head = jsonOf(*fields.map { it.key to it.value }.toTypedArray())
        assertEquals("ask", head.at("do").text)
        assertEquals("P-1", head.at("paper").text)
        val quotes = head.at("quotes").list
        assertEquals(2, quotes.size)
        assertEquals("the quiescent centre divides rarely", quotes[0].at("text").text)
        assertEquals(3, quotes[0].at("page").int)
        assertEquals(4, quotes[0].at("last").int)
        assertEquals("F-2", quotes[0].at("file").text)
        assertTrue("a passage on one page says no last page", quotes[1].at("last").isNull)
        assertTrue("the paper's own PDF is named by no file", quotes[1].at("file").isNull)
        val pictures = head.at("pictures").list
        assertEquals(listOf("image/png", "image/jpeg"), pictures.map { it.at("mimeType").text })
        assertEquals(listOf(png.size, jpeg.size), pictures.map { it.at("size").int })
        assertArrayEquals("the pictures are the body, one after another, in the order listed", png + jpeg, body)

        val (plain, nothing) = Question("L-1", null, null, "几类？").wire()
        assertTrue("a question with nothing given says nothing of it", "quotes" !in plain && "pictures" !in plain)
        assertEquals(0, nothing.size)
    }

    @Test
    fun theAskGoesThroughTheRelayWithItsPicturesAsTheBody() = runBlocking {
        withTimeout(30_000) {
            val secret = ByteArray(32).also(SecureRandom()::nextBytes)
            var heard: Frame? = null
            val relay = FakeRelay(secret) { frame ->
                if (frame.head.at("do").text != "ask") return@FakeRelay emptyList()
                heard = frame
                listOf(Frame(jsonOf("v" to 1, "re" to frame.head.at("id"), "event" to jsonOf("kind" to "done", "conversation" to "C-1", "stopped" to false, "shown" to "看到了"))))
            }
            val peer = RelayPeer(
                Pairing("https://relay.test/base", Base64Url.encode(secret), "Mac", 0), relay, "b".repeat(32), "Test", "0.1.0",
                Timing(answerWaitMs = 8_000, streamWaitMs = 8_000, lookEveryMs = 100, backoffFirstMs = 100),
            )
            try {
                val events = peer.ask(Question("L-1", "P-1", null, "", listOf(passage), listOf(Cut("image/png", png, 2)))).events.toList()
                assertEquals(listOf(AskEvent.Done("C-1", false, "看到了")), events)
                val frame = heard ?: error("the desk heard no ask")
                assertEquals(3, frame.head.at("quotes").at(0).at("page").int)
                assertEquals(png.size, frame.head.at("pictures").at(0).at("size").int)
                assertArrayEquals(png, frame.body)
            } finally {
                peer.close()
            }
        }
    }

    @Test
    fun whatTheComputerTakesIsReadFromHelloAndAnOlderOneTakesNothing() {
        val hello = Hello.of(jsonOf("name" to "Mac", "contract" to 1, "takes" to mapOf("quotes" to 6, "quoteChars" to 4000, "pictures" to 4, "pictureBytes" to 393_216, "pictureTypes" to listOf("image/jpeg", "image/png"))))
        assertEquals(Takes(6, 4000, 4, 384 shl 10), hello.takes)
        assertNull("a computer of an earlier build says nothing of it, and is sent none", Hello.of(jsonOf("name" to "Mac", "contract" to 1)).takes)

        val takes = Takes.DEMO
        assertNull(takes.refusal(listOf(passage), listOf(Cut("image/png", png, 1))))
        assertEquals(Takes.Refusal.QUOTES, takes.refusal(List(7) { passage }, emptyList()))
        assertEquals(Takes.Refusal.QUOTE_LONG, takes.refusal(listOf(Passage("字".repeat(4001), 1)), emptyList()))
        assertEquals(Takes.Refusal.PICTURES, takes.refusal(emptyList(), List(5) { Cut("image/png", png, 1) }))
        assertEquals(Takes.Refusal.PICTURES_LARGE, takes.refusal(emptyList(), listOf(Cut("image/jpeg", ByteArray(400 shl 10), 1))))
    }

    @Test
    fun aTranslationIsReadParagraphByParagraphInPlaceAndNoneIsNone() {
        val found = PdfTranslation.of(jsonOf("paperId" to "P-1", "fileId" to "F-1", "paragraphs" to 3, "translated" to 2, "passages" to listOf(
            mapOf("page" to 1, "rect" to listOf(72, 90, 540, 130), "size" to 9.5, "heading" to false, "text" to "静止中心很少分裂。"),
            mapOf("page" to 2, "rect" to listOf(72, 60, 300, 80), "size" to 14, "heading" to true, "text" to "结果"),
            mapOf("page" to 2, "rect" to listOf(300, 60, 72, 80), "text" to "a box turned inside out is passed over"),
            mapOf("page" to 0, "rect" to listOf(1, 1, 2, 2), "text" to "no page"),
        )))
        assertEquals(3, found.paragraphs)
        assertEquals(2, found.translated)
        assertEquals(2, found.passages.size)
        val first = found.on(1).single()
        assertEquals(listOf(72f, 90f, 540f, 130f), listOf(first.left, first.top, first.right, first.bottom))
        assertEquals(9.5f, first.size)
        assertEquals(listOf(true), found.on(2).map { it.heading })
        assertTrue(found.on(3).isEmpty())

        val none = PdfTranslation.of(jsonOf("paperId" to "P-1", "fileId" to "F-1", "paragraphs" to 12, "translated" to 0, "passages" to emptyList<Any>()))
        assertEquals("nothing translated on the computer: the reader says so and offers nothing", 0, none.translated)
        assertTrue(none.passages.isEmpty())
        assertTrue("a tool the phone does not list is refused before it is sent", "read_pdf_translation" in ALLOWED)
    }
}
