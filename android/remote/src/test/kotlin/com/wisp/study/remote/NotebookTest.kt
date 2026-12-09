package com.wisp.study.remote

import com.wisp.study.remote.demo.DemoFixtures
import com.wisp.study.remote.demo.DemoPeer
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** 笔记 on the phone: `list_notes` as the demo makes it, and the marks alone from a computer of a build before it. */
class NotebookTest {
    private val folder = File(System.getProperty("wisp.demo"))
    private val fixtures = DemoFixtures { path -> File(folder, path).takeIf { it.isFile }?.readBytes() }
    private val demo = DemoPeer(fixtures, "演示电脑", pace = 0.0)

    /** The demo, with `list_notes` refused as a computer of an earlier build refuses a tool it does not know. */
    private val older = object : Peer by demo {
        override val isDemo = false
        override suspend fun call(tool: String, args: JsonObject): CallAnswer =
            if (tool == "list_notes") throw PeerError(PeerError.Code.REFUSED, "手机上不能用「list_notes」") else demo.call(tool, args)
    }

    @Test
    fun theDemosNotesAreItsPapersNotesAndMarks() = runBlocking {
        val paper = fixtures.demoPaper!!
        val listed = Notebook.load(demo, listOf(paper.library to ""), null, "")
        assertFalse(listed.marksOnly)
        assertEquals(listed.total, listed.notes.size)
        assertTrue((listed.counts[Notebook.Kind.NOTES] ?: 0) > 0 && (listed.counts[Notebook.Kind.HIGHLIGHTS] ?: 0) > 0)
        assertEquals(listed.notes.map { it.at }.sortedDescending(), listed.notes.map { it.at })
        assertTrue(listed.notes.all { it.paper.isNotEmpty() && it.title.isNotEmpty() })
        assertTrue(listed.notes.all { it.opensPaper == (it.kind == Notebook.Kind.NOTES) })
        val found = Notebook.load(demo, listOf(paper.library to ""), paper.paper, "8,412 cells")
        assertEquals(listOf(Notebook.Kind.HIGHLIGHTS), found.notes.map { it.kind })
    }

    @Test
    fun anOlderComputerGivesItsMarks() = runBlocking {
        val paper = fixtures.demoPaper!!
        val listed = Notebook.load(older, listOf(paper.library to ""), paper.paper, "")
        assertTrue(listed.marksOnly)
        assertTrue(listed.notes.isNotEmpty() && listed.notes.all { it.kind != Notebook.Kind.NOTES && it.page > 0 })
    }

    @Test
    fun marksThatSayNothingAreNoNotes() {
        val marks = listOf(
            jsonOf("id" to "A1", "kind" to "box", "note" to "", "paperId" to "P", "resourceId" to "R", "page" to 1, "updatedAt" to "2"),
            jsonOf("id" to "A2", "kind" to "box", "note" to "看这里", "paperId" to "P", "resourceId" to "R", "page" to 1, "updatedAt" to "2"),
            jsonOf("id" to "A3", "kind" to "cut", "note" to "", "paperId" to "P", "resourceId" to "R", "page" to 1, "updatedAt" to "2"),
            jsonOf("id" to "A4", "kind" to "underline", "note" to "", "quote" to "words", "paperId" to "P", "resourceId" to "R", "page" to 2, "updatedAt" to "3"),
        )
        assertEquals(listOf("comments", "underlines"), Notebook.fromMarks(marks).map { it.at("kind").text })
    }
}
