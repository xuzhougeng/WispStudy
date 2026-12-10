package com.wisp.study.remote.demo

import com.wisp.study.remote.Outbox
import com.wisp.study.remote.OutboxItem
import com.wisp.study.remote.at
import com.wisp.study.remote.jsonOf
import com.wisp.study.remote.list
import com.wisp.study.remote.text
import kotlinx.serialization.json.JsonPrimitive

/**
 * The demo's 待发箱 (docs/dev/mobile.md, "待发箱 and what is shared in"): two items the computer took, a DOI that was
 * in the library already and a 公众号 article that named a paper, and a PDF waiting for the computer. Nothing is sent.
 * [articleTitle] and [articleSite] are the article's, in the interface's language.
 */
object DemoOutbox {
    fun of(fixtures: DemoFixtures, articleTitle: String, articleSite: String, nowMs: Long = System.currentTimeMillis()): Outbox {
        val libraries = fixtures.libraries
        val roots = libraries.firstOrNull() ?: return Outbox(null, sends = false, initial = emptyList())
        val other = libraries.getOrNull(1) ?: roots
        val rootsId = roots.at("id").text
        val papers = fixtures.papers(mapOf("library" to JsonPrimitive(rootsId))).at("papers").list
        val held = papers.firstOrNull()
        val named = papers.getOrNull(1) ?: held
        val hour = 60 * 60 * 1000L
        val items = listOf(
            OutboxItem(
                "d".repeat(31) + "1", rootsId, roots.at("name").text, text = held?.at("doi")?.text?.ifEmpty { null } ?: "10.1016/j.molp.2019.04.004",
                atMs = nowMs - 26 * hour, state = OutboxItem.State.DONE, tries = 1, endedAtMs = nowMs - 26 * hour,
                answerJson = jsonOf("outcome" to "held", "paperId" to held?.at("id")?.text, "title" to held?.at("title")?.text, "pdf" to "had", "library" to rootsId),
            ),
            OutboxItem(
                "d".repeat(31) + "2", rootsId, roots.at("name").text, text = "https://mp.weixin.qq.com/s/wisp-study-demo",
                atMs = nowMs - 3 * hour, state = OutboxItem.State.DONE, tries = 1, endedAtMs = nowMs - 3 * hour,
                answerJson = jsonOf(
                    "outcome" to "added", "paperId" to named?.at("id")?.text, "title" to named?.at("title")?.text, "pdf" to "saved", "library" to rootsId,
                    "article" to mapOf("title" to articleTitle, "site" to articleSite),
                ),
            ),
            OutboxItem(
                "d".repeat(31) + "3", other.at("id").text, other.at("name").text, name = "Attention Is All You Need.pdf", size = 2_215_244,
                sha256 = "0".repeat(64), atMs = nowMs - 20 * 60 * 1000L,
            ),
        )
        return Outbox(null, sends = false, initial = items)
    }
}
