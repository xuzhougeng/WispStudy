package com.wisp.study.remote

import com.wisp.study.remote.demo.DemoFixtures
import com.wisp.study.remote.demo.DemoPeer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File
import java.security.SecureRandom

/**
 * 筛选 on the phone ([Screening]): the demo's queue decided and taken back, a decision that does not arrive coming
 * back, and `screen` / `unscreen` as the relay carries them.
 */
class ScreeningTest {
    private val folder = File(System.getProperty("wisp.demo"))
    private val fixtures = DemoFixtures { path -> File(folder, path).takeIf { it.isFile }?.readBytes() }

    /** The demo's library halfway through its screening. */
    private val library: String get() = fixtures.libraries.first { it.at("name").text == "根的单细胞图谱" }.at("id").text

    private fun test(body: suspend CoroutineScope.() -> Unit) = runBlocking { withTimeout(30_000) { body() } }

    /** Waits until what is sent has been answered, and the next page, asked for behind it, has come. */
    private suspend fun settled(screening: Screening) {
        repeat(300) { if (!screening.state.value.sending) return@repeat; delay(10) }
        delay(50)
    }

    /** The demo, with every `screen` lost as a computer that cannot be reached would leave it. */
    private class Unreached(val demo: Peer) : Peer by demo {
        override val isDemo = false
        override suspend fun screen(library: String, paper: String, status: String, write: Int?): Screened = throw PeerError(PeerError.Code.AWAY)
    }

    /** A peer of an earlier build: no `screen`, and the computer refuses `screening_queue`. */
    private class Older(val demo: Peer) : Peer {
        override val isDemo = false
        override suspend fun hello() = demo.hello()
        override suspend fun call(tool: String, args: JsonObject): CallAnswer =
            if (tool == "screening_queue") throw PeerError(PeerError.Code.REFUSED, "手机不能调用工具「screening_queue」。") else demo.call(tool, args)
        override fun file(library: String, paper: String, file: String, from: Long): Flow<FilePart> = demo.file(library, paper, file, from)
        override fun ask(question: Question) = demo.ask(question)
        override suspend fun stop(ask: String) {}
        override fun presence() = demo.presence()
        override suspend fun unpair() {}
    }

    @Test
    fun theQueueIsDecidedAndTakenBack() = test {
        val screening = Screening(library, DemoPeer(fixtures, "演示电脑", pace = 0.0), this)
        screening.start()
        val s = screening.state
        assertEquals(40, s.value.total)
        assertEquals("a page", 20, s.value.queue.size)
        assertEquals("拟南芥等植物根的单细胞转录组研究。", s.value.goal)
        val first = s.value.current!!
        assertEquals("the suggested ones first", "included", first.at("group").text)
        assertEquals("included", first.at("suggestion").at("verdict").text)
        screening.decide("included")
        screening.decide("irrelevant")
        settled(screening)
        assertEquals(38, s.value.total)
        assertEquals(listOf("included", "irrelevant"), s.value.decided.map { it.status })
        assertNotEquals(first.at("id"), s.value.current!!.at("id"))
        // The last one back on top; then the one before it, which is the first.
        screening.undo()
        screening.undo()
        assertEquals(first.at("id"), s.value.current!!.at("id"))
        assertEquals(40, s.value.total)
        assertTrue(s.value.decided.isEmpty())
        // The queue's pages come in as it is decided: every paper comes once, and then the end.
        repeat(200) {
            if (s.value.ended) return@repeat
            if (s.value.current != null) screening.decide("uncertain") else delay(10)
            if (s.value.queue.size < 6) settled(screening)
        }
        settled(screening)
        assertTrue(s.value.ended)
        val ids = s.value.decided.map { it.id }
        assertEquals(ids.size, ids.toSet().size)
        assertEquals(40, ids.size)
        assertEquals(0, s.value.total)
    }

    @Test
    fun aPartIsShownAlone() = test {
        val screening = Screening(library, DemoPeer(fixtures, "演示电脑", pace = 0.0), this)
        screening.start()
        screening.show("none")
        val s = screening.state.value
        assertEquals("none", s.group)
        assertEquals(s.counts["none"], s.queue.size)
        assertTrue(s.queue.all { it.at("suggestion").isNull })
        assertEquals("the whole queue still counted", 40, s.total)
    }

    @Test
    fun aDecisionThatDoesNotArriveComesBack() = test {
        val screening = Screening(library, Unreached(DemoPeer(fixtures, "演示电脑", pace = 0.0)), this)
        screening.start()
        val first = screening.state.value.current!!
        val second = screening.state.value.queue[1]
        val counts = screening.state.value.counts
        screening.decide("included")
        screening.decide("irrelevant")
        settled(screening)
        val s = screening.state.value
        assertEquals("back where it was, in the order decided", listOf(first.at("id"), second.at("id")), s.queue.take(2).map { it.at("id") })
        assertTrue(s.decided.isEmpty())
        assertEquals(40, s.total)
        assertEquals(counts, s.counts)
        assertEquals(PeerError.Code.AWAY, s.failure?.code)
        // The next decision clears the reason.
        screening.decide("uncertain")
        assertNull(screening.state.value.failure)
        settled(screening)
    }

    @Test
    fun anOlderComputerHasNothingToScreen() = test {
        val older = Older(DemoPeer(fixtures, "演示电脑", pace = 0.0))
        assertEquals(0, Screening.waitingIn(older, library))
        assertEquals(40, Screening.waitingIn(DemoPeer(fixtures, "演示电脑", pace = 0.0), library))
        try {
            older.screen(library, "P", "included", null)
            fail("an earlier build's peer has no screen")
        } catch (e: PeerError) {
            assertEquals(PeerError.Code.CANNOT_SCREEN, e.code)
        }
    }

    @Test
    fun theDemoTakesBackOnlyWhatItsWriteHolds() = test {
        val peer = DemoPeer(fixtures, "演示电脑", pace = 0.0)
        val queue = peer.call("screening_queue", jsonOf("library" to library, "limit" to 2)).json.at("papers").list.map { it.at("id").text }
        val one = peer.screen(library, queue[0], "included", null)
        assertEquals("pending", one.was)
        assertEquals(39, one.left)
        val two = peer.screen(library, queue[1], "irrelevant", one.write)
        assertEquals(one.write, two.write)
        assertEquals(queue[1], peer.unscreen(library, two.write!!).paper)
        assertEquals(queue[0], peer.unscreen(library, two.write!!).paper)
        val none = peer.unscreen(library, two.write!!)
        assertNull(none.paper)
        assertEquals(40, none.left)
    }

    // Against the relay.

    private val secret = ByteArray(32).also(SecureRandom()::nextBytes)
    private val relay = FakeRelay(secret) { frame ->
        val id = frame.head.at("id")
        when (frame.head.at("do").text) {
            "screen" -> {
                val status = frame.head.at("status").text
                if (status == "included") listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("write" to (frame.head.at("write").int ?: 7), "paper" to frame.head.at("paper").text, "screening" to status, "was" to "pending", "left" to 12))))
                else listOf(Frame(jsonOf("v" to 1, "re" to id, "error" to "这台电脑上的 Wisp Study 不认识请求「screen」：请把它升级到最新版本。", "code" to "refused")))
            }
            "unscreen" -> listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("paper" to "P-2", "back" to false, "screening" to "irrelevant", "was" to "included", "left" to 13))))
            else -> emptyList()
        }
    }
    private val peers = mutableListOf<RelayPeer>()

    @After
    fun tearDown() = peers.forEach { it.close() }

    private fun relayPeer(): RelayPeer = RelayPeer(
        Pairing("https://relay.test", Base64Url.encode(secret), "Mac", 0), relay, "a".repeat(32), "Test", "0.1.0",
        Timing(answerWaitMs = 2_000, streamWaitMs = 8_000, lookEveryMs = 100, backoffFirstMs = 100),
    ).also { peers += it }

    @Test
    fun aDecisionGoesAsTheComputerReadsIt() = test {
        val peer = relayPeer()
        val first = peer.screen("L-1", "P-1", "included", null)
        assertEquals(Screened(7, "P-1", "included", "pending", true, 12), first)
        val head = relay.heads.last { it.at("do").text == "screen" }
        assertEquals("L-1", head.at("library").text)
        assertEquals("P-1", head.at("paper").text)
        assertTrue("no write before the first answer named one", head.at("write").isNull)
        val again = peer.screen("L-1", "P-3", "included", first.write)
        assertEquals(7, again.write)
        assertEquals(7, relay.heads.last { it.at("do").text == "screen" }.at("write").int)
        // Taken back, decided otherwise since: it stays.
        val back = peer.unscreen("L-1", 7)
        assertEquals("P-2", back.paper)
        assertFalse(back.back)
        assertEquals(7, relay.heads.last { it.at("do").text == "unscreen" }.at("write").int)
        // An older computer says why in its own words.
        val refused = async { runCatching { peer.screen("L-1", "P-4", "irrelevant", 7) } }.await().exceptionOrNull() as PeerError
        assertEquals(PeerError.Code.REFUSED, refused.code)
        assertTrue(refused.said!!.endsWith("请把它升级到最新版本。"))
    }
}
