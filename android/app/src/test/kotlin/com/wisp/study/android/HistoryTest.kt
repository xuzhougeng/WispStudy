package com.wisp.study.android

import com.wisp.study.android.ui.turnsOf
import com.wisp.study.remote.Passage
import com.wisp.study.remote.jsonOf
import org.junit.Assert.assertEquals
import org.junit.Test

/** A conversation read back from 历史 ([turnsOf]). */
class HistoryTest {
    /** A question that quoted the PDF: its passages apart from its words, as when it was asked. */
    @Test
    fun aQuestionThatQuotedThePdfHasItsPassagesApart() {
        val answer = jsonOf("messages" to listOf(
            mapOf("role" to "user", "text" to "[P7 p.2–3 \"paired application\"]\n这里说的配对是什么意思？", "quotes" to listOf(mapOf("text" to "paired application", "page" to 2, "last" to 3)), "words" to "这里说的配对是什么意思？"),
            mapOf("role" to "assistant", "text" to "答", "shown" to "答"),
        ))
        val turns = turnsOf(answer)
        assertEquals(listOf("这里说的配对是什么意思？"), turns.map { it.question })
        assertEquals(listOf(Passage("paired application", 2, 3)), turns[0].passages)
        assertEquals("答", turns[0].answer)
    }

    /** From a computer of an earlier build, which sends neither, the question is its text as it was kept. */
    @Test
    fun anEarlierComputerSendsTheTextAsItWas() {
        val turns = turnsOf(jsonOf("messages" to listOf(mapOf("role" to "user", "text" to "[P7 p.2 \"x\"]\n问"))))
        assertEquals(listOf("[P7 p.2 \"x\"]\n问"), turns.map { it.question })
        assertEquals(emptyList<Passage>(), turns[0].passages)
    }
}
