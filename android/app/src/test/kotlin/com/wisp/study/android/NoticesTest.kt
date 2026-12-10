package com.wisp.study.android

import com.wisp.study.remote.Notice
import com.wisp.study.remote.jsonOf
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What the computer tells by itself, as the shelf keeps it ([Notices]), with a store in memory and nothing posted. */
class NoticesTest {
    private class Memory : Notices.Store {
        override var recent = ""
        override var heard = ""
    }

    private fun notice(id: String, conversation: String = "C-1", what: String = "answer", paper: String = "") =
        Notice.of(jsonOf("kind" to "notice", "id" to id, "at" to "2026-12-08T09:30:00.000Z", "library" to "L-1", "libraryName" to "根尖", "what" to what, "conversation" to conversation, "paper" to paper, "said" to "助手答完了", "error" to false))!!

    @Test
    fun aNoticeIsShownOnceAndNotForTheConversationOnScreen() {
        val store = Memory()
        val notices = Notices(null, store)
        assertTrue(notices.take(notice("N-1"), active = true))
        assertFalse("read again from another relay", notices.take(notice("N-1"), active = true))
        // A newer word of the same conversation takes the place of the one before.
        assertTrue(notices.take(notice("N-2"), active = true))
        assertEquals(listOf("N-2"), notices.recent.map { it.id })
        // The conversation on screen says it itself while the app is in front, and reads itself again; in the background it is told.
        notices.showing = "C-2"
        assertFalse(notices.take(notice("N-3", "C-2"), active = true))
        assertEquals("N-3", notices.freshened?.id)
        assertTrue(notices.take(notice("N-4", "C-2"), active = false))
        // Kept across a launch, heard ones too.
        val later = Notices(null, store)
        assertEquals(listOf("N-4", "N-2"), later.recent.map { it.id })
        assertFalse(later.take(notice("N-1"), active = false))
        // Opened: off the shelf, and where it leads.
        later.open(later.recent[0])
        assertEquals(listOf("N-2"), later.recent.map { it.id })
        assertEquals("N-4", later.toOpen?.id)
        later.forget()
        assertTrue(later.recent.isEmpty())
        assertTrue(Notices(null, store).take(notice("N-1"), active = false))
    }

    @Test
    fun aNoticeOpensItsConversationItsPaperOrItsLibrary() {
        assertEquals(listOf(com.wisp.study.android.ui.Route.Library("L-1", "根尖"), com.wisp.study.android.ui.Route.Conversation("L-1", "C-1", null)), com.wisp.study.android.ui.noticeRoutes(notice("N-1")))
        assertEquals(listOf(com.wisp.study.android.ui.Route.Library("L-1", "根尖")), com.wisp.study.android.ui.noticeRoutes(notice("N-2", "", "run")))
        // A run that names a paper (its podcast made) opens the paper.
        assertEquals(listOf(com.wisp.study.android.ui.Route.Library("L-1", "根尖"), com.wisp.study.android.ui.Route.Paper("L-1", "P-1", "")), com.wisp.study.android.ui.noticeRoutes(notice("N-3", "", "run", "P-1")))
    }

    @Test
    fun aPodcastsEndIsNotShownWhileItsPaperSaysIt() {
        val notices = Notices(null, Memory())
        notices.showingPaper = "L-1/P-1"
        assertFalse(notices.take(notice("N-1", "", "run", "P-1"), active = true))
        assertTrue(notices.recent.isEmpty())
        // Another paper's, or with the app in the background, is told.
        assertTrue(notices.take(notice("N-2", "", "run", "P-2"), active = true))
        assertTrue(notices.take(notice("N-3", "", "run", "P-1"), active = false))
    }
}
