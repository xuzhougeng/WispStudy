package com.wisp.study.remote

import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.security.SecureRandom

/**
 * The 待发箱 through [RelayPeer] and the relay played by [FakeRelay], with a desk that answers `add` and `put` as
 * docs/dev/mobile.md says: a part written only at what it holds, the last checked against its hash and answered with
 * the row, the same item never taken in twice.
 */
class OutboxRelayTest {
    private val secret = ByteArray(32).also(SecureRandom()::nextBytes)
    private val held = HashMap<String, ByteArrayOutputStream>()
    private val finished = HashMap<String, kotlinx.serialization.json.JsonObject>()
    private val added = HashMap<String, Int>()
    private val root = kotlin.io.path.createTempDirectory("outbox").toFile()
    /** The computer takes what comes and its answers are held back (an away computer's, read and answered later). */
    @Volatile private var answersHeld = false
    private val heldBack = mutableListOf<Frame>()
    /** The ids the computer read: one come again by the same relay is passed over (`Arrived::Again`). */
    private val seen = HashSet<String>()

    /** The answer to the last part of a `put` is lost on the way back. */
    @Volatile private var lastPartLost = false
    private val relay = FakeRelay(secret) { frame ->
        if (!seen.add(frame.head.at("id").text)) return@FakeRelay emptyList()
        val answers = desk(frame)
        when {
            lastPartLost && frame.head.at("part").at("last").bool == true -> emptyList()
            answersHeld -> { synchronized(heldBack) { heldBack += answers }; emptyList() }
            else -> answers
        }
    }

    private fun desk(frame: Frame): List<Frame> {
        val id = frame.head.at("id")
        fun ok(vararg keys: Pair<String, Any?>) = listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to jsonOf(*keys))))
        return when (frame.head.at("do").text) {
            "add" -> {
                val text = frame.head.at("text").text
                // Kept by the request's id: the same id again is answered again, nothing added twice.
                val row = finished.getOrPut(id.text) {
                    added[text] = (added[text] ?: 0) + 1
                    jsonOf("outcome" to "added", "kind" to "article", "paperId" to "P-article", "title" to "一篇文章", "article" to mapOf("title" to "一篇文章", "site" to "公众号"))
                }
                listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to row)))
            }
            "put" -> {
                val upload = frame.head.at("upload").text
                val part = frame.head.at("part")
                finished[upload]?.let { return listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to it))) }
                val bytes = held.getOrPut(upload) { ByteArrayOutputStream() }
                if (part.at("from").long == bytes.size().toLong()) bytes.write(frame.body)
                if (part.at("last").bool == true && bytes.size().toLong() == part.at("total").long) {
                    if (sha256Hex(bytes.toByteArray()) != part.at("sha256").text) {
                        held.remove(upload)
                        return listOf(Frame(jsonOf("v" to 1, "re" to id, "error" to "文件在路上坏了，请再发一次。", "code" to "failed")))
                    }
                    val row = jsonOf("outcome" to "added", "kind" to "pdf", "paperId" to "P-pdf", "title" to frame.head.at("name").text, "pdf" to "had")
                    finished[upload] = row
                    listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to row)))
                } else {
                    ok("have" to bytes.size())
                }
            }
            else -> emptyList()
        }
    }

    private val peers = mutableListOf<RelayPeer>()

    @After
    fun tearDown() {
        peers.forEach { it.close() }
        root.deleteRecursively()
    }

    private fun peer(): RelayPeer = RelayPeer(
        Pairing("https://relay.test", Base64Url.encode(secret), "Mac", 0), relay, "a".repeat(32), "Test", "0.1.0",
        Timing(answerWaitMs = 2_000, streamWaitMs = 4_000, lookEveryMs = 100, backoffFirstMs = 100),
    ).also { peers += it }

    @Test
    fun aTextAndAFileGoThroughTheRelay() = runBlocking {
        withTimeout(30_000) {
            val peer = peer()
            val box = Outbox.of(root, peer.keys.room)
            val data = ByteArray(RelayPeer.PART_MOST + 4321).also(SecureRandom()::nextBytes)
            val text = box.addText("L-1", "库", "https://mp.weixin.qq.com/s/abc", ArticleRead("一篇文章", "公众号", "2024-12-10", "正文", listOf("https://doi.org/10.1/x")))
            val pdf = box.addFile("L-1", "库", "shared.pdf", File(root, "in").also { it.writeBytes(data) })
            val done = box.deliver(peer)
            assertEquals(listOf(text.id, pdf.id), done.map { it.id })
            val heads = relay.heads
            val add = heads.single { it.at("do").text == "add" }
            assertEquals(text.id, add.at("id").text)
            // The article as the phone read it goes with the address.
            assertEquals(listOf("一篇文章", "公众号", "2024-12-10", "正文"), listOf("title", "site", "date", "text").map { add.at("article").at(it).text })
            assertEquals("https://doi.org/10.1/x", add.at("article").at("links").at(0).text)
            val puts = heads.filter { it.at("do").text == "put" }
            assertTrue(puts.all { it.at("upload").text == pdf.id && it.at("library").text == "L-1" && it.at("name").text == "shared.pdf" })
            // The probe, then two parts, each after the one before was answered.
            assertEquals(listOf(0L to 0L, 0L to RelayPeer.PART_MOST.toLong(), RelayPeer.PART_MOST.toLong() to 4321L), puts.map { it.at("part").at("from").long!! to it.at("part").at("size").long!! })
            assertEquals(listOf(false, false, true), puts.map { it.at("part").at("last").bool })
            assertEquals(3, puts.map { it.at("id").text }.toSet().size)
            assertArrayEquals(data, held[pdf.id]!!.toByteArray())
            assertEquals("article", box[text.id]!!.answer!!.kind)
            assertEquals("pdf", box[pdf.id]!!.answer!!.kind)
        }
    }

    @Test
    fun aPagesPartsCarryItsAddressAndTag() = runBlocking {
        withTimeout(30_000) {
            val peer = peer()
            val box = Outbox.of(root, peer.keys.room)
            val html = "<p>" + "字".repeat(RelayPeer.PART_MOST / 3) + "</p>"
            val item = box.addPage("L-1", "库", ShownPage("https://blog.example.org/a", html, ArticleRead("一页", "博客", "", "字", emptyList())), tag = "综述")
            assertEquals(listOf(item.id), box.deliver(peer).map { it.id })
            val puts = relay.heads.filter { it.at("do").text == "put" }
            assertEquals(3, puts.size)
            assertTrue(puts.all { it.at("page").at("url").text == "https://blog.example.org/a" && it.at("tag").text == "综述" && it.at("name").text == "一页.html" })
            assertEquals(html, held[item.id]!!.toString("UTF-8"))
        }
    }

    @Test
    fun whatTheComputerTookWhileItsAnswerWasLostIsNotTakenTwice() = runBlocking {
        withTimeout(30_000) {
            val peer = peer()
            val box = Outbox.of(root, peer.keys.room)
            val data = ByteArray(5000).also(SecureRandom()::nextBytes)
            val text = box.addText("L-1", "库", "https://example.org/a-post")
            // The computer takes the text in and its answer comes only after the phone gave up: the item waits.
            answersHeld = true
            assertTrue(box.deliver(peer).isEmpty())
            assertEquals(OutboxItem.State.WAITING, box[text.id]!!.state)
            assertEquals(1, added["https://example.org/a-post"])
            answersHeld = false
            synchronized(heldBack) { heldBack.forEach(relay::deskSays) }
            // A file whose parts all came and whose last answer was lost: asked how far it came, it is answered with the row.
            val pdf = box.addFile("L-1", "库", "a.pdf", File(root, "in").also { it.writeBytes(data) })
            lastPartLost = true
            assertEquals(listOf(text.id), box.deliver(peer).map { it.id })
            assertEquals(OutboxItem.State.WAITING, box[pdf.id]!!.state)
            assertTrue(pdf.id in finished)
            lastPartLost = false
            assertEquals(listOf(pdf.id), box.deliver(peer).map { it.id })
            assertEquals(listOf(OutboxItem.State.DONE, OutboxItem.State.DONE), box.items.value.map { it.state })
            // Asked how far it came, the computer answered with the row: no part was sent again.
            assertEquals(0L, relay.heads.filter { it.at("do").text == "put" }.last().at("part").at("size").long)
            // Sent again with its id, passed over by the computer, and given the answer that came late.
            assertEquals(1, added["https://example.org/a-post"])
            assertEquals(2, relay.heads.count { it.at("do").text == "add" && it.at("id").text == text.id })
            assertEquals("article", box[text.id]!!.answer!!.kind)
            val parts = relay.heads.count { it.at("do").text == "put" }
            box.retry(pdf.id)
            assertEquals(OutboxItem.State.DONE, box[pdf.id]!!.state)
            assertEquals(parts, relay.heads.count { it.at("do").text == "put" })
        }
    }

    @Test
    fun aRelayOutOfReachLeavesTheItemsWaiting() = runBlocking {
        withTimeout(30_000) {
            val peer = peer()
            val box = Outbox.of(root, peer.keys.room)
            val item = box.addText("L-1", "库", "10.1038/s41586-020-2649-2")
            relay.down = true
            assertTrue(box.deliver(peer).isEmpty())
            assertEquals(OutboxItem.State.WAITING, box[item.id]!!.state)
            relay.down = false
            assertEquals(listOf(item.id), box.deliver(peer).map { it.id })
            assertTrue(relay.heads.filter { it.at("do").text == "add" }.all { it.at("id").text == item.id })
        }
    }
}
