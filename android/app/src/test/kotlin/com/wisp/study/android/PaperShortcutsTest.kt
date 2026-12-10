package com.wisp.study.android

import com.wisp.study.remote.OpenLink
import com.wisp.study.remote.jsonOf
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** A paper opened, as the launcher's shortcut shows it and opens it ([PaperShortcuts]). */
class PaperShortcutsTest {
    @Test
    fun aPaperIsAShortcutThatOpensIt() {
        val record = jsonOf("id" to "P-1+2", "title" to "  Cell identity\nalong a root tip ", "authors" to "Li")
        val entry = PaperShortcuts.entry(record, "C++ 书房")!!
        assertEquals("Cell identity along a root tip", entry.long)
        assertEquals("Cell identity along a ro…", entry.short)
        // The link the shortcut opens is read back as the paper, whatever its ids hold.
        assertEquals(OpenLink("C++ 书房", "P-1+2"), OpenLink.parse(entry.link.address))
        assertEquals("paper:" + entry.link.address, entry.id)
    }

    @Test
    fun aTitleIsCutAtWholeCharacters() {
        assertEquals("单细胞", PaperShortcuts.cut("单细胞", 3))
        assertEquals("单细…", PaperShortcuts.cut("单细胞图谱", 3))
        assertEquals("ab𝛼…", PaperShortcuts.cut("ab𝛼𝛽𝛾", 4))
    }

    @Test
    fun aPaperWithoutATitleOrLibraryIsNone() {
        assertNull(PaperShortcuts.entry(jsonOf("id" to "P-1", "title" to " "), "L-1"))
        assertNull(PaperShortcuts.entry(jsonOf("id" to "P-1", "title" to "T"), ""))
        assertNull(PaperShortcuts.entry(jsonOf("title" to "T"), "L-1"))
    }
}
