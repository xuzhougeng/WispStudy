package com.wisp.study.remote

import com.wisp.study.remote.demo.DemoFixtures
import com.wisp.study.remote.demo.DemoPeer
import com.wisp.study.remote.demo.DemoScript
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** The demo over the fixtures of `ios/Demo/fixtures`, read where they are. */
class DemoTest {
    private val folder = File(System.getProperty("wisp.demo"))
    private val fixtures = DemoFixtures { path -> File(folder, path).takeIf { it.isFile }?.readBytes() }
    private val peer = DemoPeer(fixtures, "演示电脑", pace = 0.0)

    @Test
    fun theShelfALibraryAPaperAndItsPdf() = runBlocking {
        val hello = peer.hello()
        val libraries = hello.libraries.list
        assertTrue(libraries.isNotEmpty())
        val library = libraries.first().at("id").text
        val papers = peer.call("list_papers", jsonOf("library" to library, "limit" to 200)).json.at("papers").list
        assertTrue(papers.isNotEmpty())
        val demo = assertNotNull(fixtures.demoPaper).let { fixtures.demoPaper!! }
        val paper = peer.call("get_paper", jsonOf("library" to demo.library, "paperId" to demo.paper)).json
        assertEquals(demo.title, paper.at("title").text)
        val parts = peer.file(demo.library, demo.paper, demo.file, 0).toList()
        val whole = parts.fold(ByteArray(0)) { all, part -> all + part.bytes }
        assertEquals(parts.last().total, whole.size.toLong())
        assertEquals(parts.last().sha256, sha256Hex(whole))
        assertTrue(String(whole.copyOf(5)) == "%PDF-")
        // Searched by a word of a title, and by none.
        val word = papers.first().at("title").text.split(" ").first { it.length > 3 }
        assertTrue(peer.call("list_papers", jsonOf("library" to library, "query" to word)).json.at("papers").list.isNotEmpty())
        assertEquals(0, peer.call("list_papers", jsonOf("library" to library, "query" to "zzzz-nothing")).json.at("papers").list.size)
    }

    @Test
    fun aScriptedQuestionCitesTheArticleAndIsKeptIn历史() = runBlocking {
        val demo = fixtures.demoPaper!!
        val asking = peer.ask(Question(demo.library, demo.paper, null, "细胞是怎么聚类的？"))
        val events = asking.events.toList()
        assertTrue(events.first() is AskEvent.Started)
        val done = events.last() as AskEvent.Done
        assertEquals(events.filterIsInstance<AskEvent.Text>().joinToString("") { it.add }, done.shown)
        assertTrue(done.shown.contains("wisp-study://open?"))
        val links = Regex("\\((wisp-study://open\\?[^)]+)\\)").findAll(done.shown).map { OpenLink.parse(it.groupValues[1])!! }.toList()
        assertEquals(3, links.size)
        for (link in links) {
            assertEquals(demo.paper, link.paper)
            assertTrue(link.page in 1..4 && link.quote.isNotEmpty())
        }
        val sources = peer.call("list_note_sources", jsonOf("library" to demo.library, "paperId" to demo.paper)).json.at("conversations").list
        assertEquals("细胞是怎么聚类的？", sources.first().at("title").text)
        val read = peer.call("read_conversation", jsonOf("library" to demo.library, "id" to done.conversation)).json
        assertEquals(done.shown, read.at("messages").list.last().at("shown").text)
    }

    @Test
    fun anyOtherQuestionSaysItIsTheDemo() {
        val reply = DemoScript(fixtures).reply(Question("L", null, null, "What is the weather?"))
        assertTrue(reply.text.startsWith("This is the demo"))
        assertTrue(reply.tools.isEmpty())
    }

    @Test
    fun piecesNeverCutALink() {
        val text = DemoScript(fixtures).reply(Question("L", null, null, "Which cell types?")).text
        val pieces = DemoScript.pieces(text)
        assertEquals(text, pieces.joinToString(""))
        for (piece in pieces) if (piece.contains("](")) assertTrue(piece, piece.startsWith("[") && piece.endsWith(")"))
    }
}
