package com.wisp.study.remote

import com.wisp.study.remote.demo.DemoFixtures
import com.wisp.study.remote.demo.DemoPeer
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File
import java.security.SecureRandom

/**
 * 添加文献 and 生成播客 from the phone (`add`, `podcast`) against the relay played by [FakeRelay]: the desk answers in
 * it by itself, later, as the computer does once it has looked the paper up or spoken a turn.
 */
class AddAndPodcastTest {
    private val secret = ByteArray(32).also(SecureRandom()::nextBytes)
    private val relay = FakeRelay(secret) { frame ->
        val id = frame.head.at("id")
        when (frame.head.at("do").text) {
            "hello" -> listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("name" to "Mac", "app" to "0.33.0", "contract" to 1, "libraries" to emptyList<Any>()))))
            // Answered later, by the test.
            else -> emptyList()
        }
    }
    private val peers = mutableListOf<RelayPeer>()

    @After
    fun tearDown() = peers.forEach { it.close() }

    /** A call gives up after 300 ms; a stream after 8 s of silence. */
    private fun peer(): RelayPeer = RelayPeer(
        Pairing("https://relay.test", Base64Url.encode(secret), "Mac", 0), relay, "a".repeat(32), "Test", "0.1.0",
        Timing(answerWaitMs = 300, streamWaitMs = 8_000, lookEveryMs = 100, backoffFirstMs = 100),
    ).also { peers += it }

    private fun test(body: suspend kotlinx.coroutines.CoroutineScope.() -> Unit) = runBlocking { withTimeout(30_000) { body() } }

    /** The id of the [nth] request of this `do` the computer read, waited for. */
    private suspend fun asked(what: String, nth: Int = 1): String {
        repeat(300) {
            relay.heads.filter { it.at("do").text == what }.getOrNull(nth - 1)?.let { return it.at("id").text }
            delay(20)
        }
        throw AssertionError("never asked: $what")
    }

    private fun says(id: String, vararg keys: Pair<String, Any?>) = relay.deskSays(Frame(jsonOf("v" to 1, "re" to id, *keys)))

    @Test
    fun aPaperAddedIsWaitedForLongerThanACall() = test {
        val peer = peer()
        val added = async { peer.add("L-1", "Array programming with NumPy https://www.nature.com/articles/s41586-020-2649-2") }
        val id = asked("add")
        val head = relay.heads.last()
        assertEquals("L-1", head.at("library").text)
        assertTrue(head.at("text").text.endsWith("s41586-020-2649-2"))
        // Longer than a call waits: the computer is looking the paper up, then its PDF.
        delay(1_000)
        assertFalse(added.isCompleted)
        says(id, "ok" to mapOf("outcome" to "added", "paperId" to "P-1", "title" to "Array programming with NumPy", "pdf" to "none", "pdfReason" to "没有找到开放的版本。", "library" to "L-1", "later" to 1))
        val answer = added.await()
        assertEquals(Added.Outcome.ADDED, answer.outcome)
        assertTrue(answer.inLibrary)
        assertEquals(Added.Pdf.NONE, answer.pdf)
        assertEquals("没有找到开放的版本。", answer.pdfReason)
    }

    @Test
    fun whatAnAddCameToIsReadAsTheComputerSaysIt() {
        val held = Added.of(jsonOf("outcome" to "held", "paperId" to "P-2", "title" to "T", "pdf" to "had"))
        assertEquals(Added.Outcome.HELD, held.outcome)
        assertEquals(Added.Pdf.HAD, held.pdf)
        assertTrue(held.inLibrary)
        val trash = Added.of(jsonOf("outcome" to "in_trash", "paperId" to "P-3", "title" to "T", "reason" to "这篇文献在回收站里，没有导入。"))
        assertFalse(trash.inLibrary)
        assertNull(trash.pdf)
        assertEquals("这篇文献在回收站里，没有导入。", trash.reason)
        assertEquals(Added.Outcome.NOT_FOUND, Added.of(jsonOf("outcome" to "not_found", "reason" to "Crossref 不知道这个 DOI。")).outcome)
        assertFalse(Added.of(jsonOf("outcome" to "not_found")).mayPass)
        assertEquals(Added.Outcome.NOT_RECOGNISED, Added.of(jsonOf("outcome" to "not_recognised")).outcome)
        assertFalse(trash.mayPass)
        // One of a later build is a failure with its reason.
        val later = Added.of(jsonOf("outcome" to "candidates", "reason" to "找到几篇"))
        assertEquals(Added.Outcome.FAILED, later.outcome)
        assertTrue(later.mayPass)
    }

    @Test
    fun anAddRefusedSaysTheComputersSentence() = test {
        val peer = peer()
        val added = async { runCatching { peer.add("L-1", "just some words") } }
        val id = asked("add")
        says(id, "error" to "没有认出要添加的文献：请输入 DOI、PMID、arXiv 编号，或者文献网页（或 PDF）的链接。", "code" to "refused")
        val error = added.await().exceptionOrNull() as PeerError
        assertEquals(PeerError.Code.REFUSED, error.code)
        assertTrue(error.said!!.startsWith("没有认出要添加的文献"))
        // An older computer does not know `add`: its sentence is shown as it is.
        val older = async { runCatching { peer.add("L-1", "10.1/x") } }
        says(asked("add", 2).also { assertTrue(it != id) }, "error" to "这台电脑上的 Wisp Study 不认识请求「add」：请把它升级到最新版本。", "code" to "refused")
        assertEquals("这台电脑上的 Wisp Study 不认识请求「add」：请把它升级到最新版本。", (older.await().exceptionOrNull() as PeerError).said)
    }

    @Test
    fun aPodcastGivesItsEventsThroughToDone() = test {
        val peer = peer()
        val events = async { peer.podcast("L-1", "P-1").toList() }
        val id = asked("podcast")
        assertEquals("P-1", relay.heads.last().at("paper").text)
        says(id, "event" to mapOf("kind" to "started", "again" to true))
        // Slower than a call waits, never silent longer than a stream may be.
        for (turn in 1..3) {
            delay(400)
            says(id, "event" to mapOf("kind" to "progress", "turns" to turn, "seconds" to turn * 10.5))
        }
        says(id, "event" to mapOf("kind" to "later-kind"))
        says(id, "event" to mapOf("kind" to "done", "sound" to "F-1", "script" to "F-2", "seconds" to 31.5))
        assertEquals(listOf(
            PodcastEvent.Started(true),
            PodcastEvent.Progress(1, 10.5), PodcastEvent.Progress(2, 21.0), PodcastEvent.Progress(3, 31.5),
            PodcastEvent.Done("F-1", "F-2", 31.5),
        ), events.await())
    }

    @Test
    fun aPodcastThatFailsOrIsRefusedEndsWithTheSentence() = test {
        val peer = peer()
        val failed = async { peer.podcast("L-1", "P-1").toList() }
        val first = asked("podcast")
        says(first, "event" to mapOf("kind" to "started"))
        says(first, "event" to mapOf("kind" to "failed", "message" to "语音服务没有回应。"))
        val ended = failed.await().last() as PodcastEvent.Failed
        assertEquals(PeerError.Code.FAILED, ended.error.code)
        assertEquals("语音服务没有回应。", ended.error.said)

        val busy = async { peer.podcast("L-1", "P-2").toList() }
        says(asked("podcast", 2), "error" to "电脑上已经在做两期播客了，请等一期做完再试。", "code" to "busy")
        val refused = busy.await().single() as PodcastEvent.Failed
        assertEquals(PeerError.Code.BUSY, refused.error.code)
    }

    @Test
    fun theDemoAddsNothingAndMakesNoPodcast() = runBlocking {
        val folder = File(System.getProperty("wisp.demo"))
        val demo = DemoPeer(DemoFixtures { path -> File(folder, path).takeIf { it.isFile }?.readBytes() }, "演示电脑", pace = 0.0)
        try {
            demo.add("L", "10.1038/s41586-020-2649-2")
            fail()
        } catch (e: PeerError) {
            assertEquals(PeerError.Code.NOT_IN_DEMO, e.code)
        }
        val event = demo.podcast("L", "P").toList().single() as PodcastEvent.Failed
        assertEquals(PeerError.Code.NOT_IN_DEMO, event.error.code)
    }
}
