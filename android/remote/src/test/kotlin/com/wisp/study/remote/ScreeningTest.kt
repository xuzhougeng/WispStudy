package com.wisp.study.remote

import com.wisp.study.remote.demo.DemoFixtures
import com.wisp.study.remote.demo.DemoPeer
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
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
 * back, and `screen` / `unscreen` as the relay carries them. On a weak network: the next page asked for while decisions
 * are on their way, decisions made meanwhile sent together, one without an answer sent again under its id, and one not
 * yet sent taken back on the phone alone.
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
        override suspend fun screen(library: String, decisions: List<Choice>, write: Int?, id: String): Screened = throw PeerError(PeerError.Code.AWAY)
    }

    /**
     * The demo on a weak network: each `screen` is noted with its id and decisions, waits at [gate] while it is shut,
     * and the first [lost] of them get no answer.
     */
    private class Weak(val demo: Peer, var lost: Int = 0) : Peer by demo {
        override val isDemo = false
        val screens = mutableListOf<Pair<String, List<Choice>>>()
        val pages = mutableListOf<JsonObject>()
        var gate: CompletableDeferred<Unit>? = null
        /** While set, an `unscreen` waits for it; what reaches the computer is noted in order. */
        var undoGate: CompletableDeferred<Unit>? = null
        val order = mutableListOf<String>()
        override suspend fun unscreen(library: String, write: Int): Screened {
            undoGate?.await()
            order += "unscreen"
            return demo.unscreen(library, write)
        }
        override suspend fun call(tool: String, args: JsonObject): CallAnswer = demo.call(tool, args).also { if (tool == "screening_queue") pages += args }
        override suspend fun screen(library: String, decisions: List<Choice>, write: Int?, id: String): Screened {
            screens += id to decisions
            gate?.await()
            if (lost > 0) { lost--; throw PeerError(PeerError.Code.AWAY) }
            order += "screen"
            return demo.screen(library, decisions, write, id)
        }
    }

    /** The demo as a computer of the build before `skip` and `decisions`: neither read, neither said. */
    private class Earlier(val demo: Peer) : Peer by demo {
        override val isDemo = false
        override suspend fun call(tool: String, args: JsonObject): CallAnswer {
            if ("skip" in args) throw PeerError(PeerError.Code.FAILED, "screening_queue 没有参数 skip。")
            val answer = demo.call(tool, args)
            return if (tool == "screening_queue") CallAnswer(JsonObject(answer.json.jsonObject - "skipped")) else answer
        }
        override suspend fun screen(library: String, decisions: List<Choice>, write: Int?, id: String): Screened {
            assertEquals("an earlier build is sent one at a time", 1, decisions.size)
            return demo.screen(library, decisions, write, id).copy(most = 1)
        }
    }

    /** Every paper of the queue decided, as fast as they come: each comes once, and then the end. */
    private suspend fun decideThrough(screening: Screening) {
        val s = screening.state
        repeat(400) {
            if (s.value.ended) return@repeat
            if (s.value.current != null) screening.decide("uncertain") else delay(10)
            if (s.value.queue.size < 6) delay(5)
        }
        settled(screening)
        assertTrue(s.value.ended)
        val ids = s.value.decided.map { it.id }
        assertEquals(ids.size, ids.toSet().size)
        assertEquals(40, ids.size)
        assertEquals(0, s.value.total)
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
        decideThrough(screening)
    }

    @Test
    fun anEarlierComputerIsPagedAsBefore() = test {
        val screening = Screening(library, Earlier(DemoPeer(fixtures, "演示电脑", pace = 0.0)), this)
        screening.start()
        decideThrough(screening)
    }

    @Test
    fun theNextPageComesWhileDecisionsAreOnTheirWay() = test {
        val weak = Weak(DemoPeer(fixtures, "演示电脑", pace = 0.0)).apply { gate = CompletableDeferred() }
        val screening = Screening(library, weak, this)
        screening.start()
        val s = screening.state
        repeat(12) { screening.decide("irrelevant") }
        delay(50)
        assertEquals("nothing has arrived", 12, s.value.unsent)
        assertTrue("the next page came all the same", s.value.queue.size > 8)
        val asked = weak.pages.last()
        assertEquals("what the phone holds and decided is skipped", 20, asked.at("skip").list.size)
        val held = s.value.queue.map { it.at("id").text } + s.value.decided.map { it.id }
        assertEquals(held.size, held.toSet().size)
        weak.gate!!.complete(Unit)
        decideThrough(screening)
    }

    @Test
    fun decisionsMadeMeanwhileGoTogether() = test {
        val weak = Weak(DemoPeer(fixtures, "演示电脑", pace = 0.0)).apply { gate = CompletableDeferred() }
        val screening = Screening(library, weak, this)
        screening.start()
        screening.decide("included")
        delay(10)
        repeat(4) { screening.decide("irrelevant") }
        delay(10)
        weak.gate!!.complete(Unit)
        settled(screening)
        assertEquals("the first alone, the four behind it in one", listOf(1, 4), weak.screens.map { it.second.size })
        assertEquals(listOf("included", "irrelevant", "irrelevant", "irrelevant", "irrelevant"), weak.screens.flatMap { it.second }.map { it.status })
        assertEquals(0, screening.state.value.unsent)
        assertEquals(35, screening.state.value.total)
    }

    @Test
    fun aDecisionWithoutAnAnswerIsSentAgainUnderItsId() = test {
        val weak = Weak(DemoPeer(fixtures, "演示电脑", pace = 0.0), lost = 2)
        val screening = Screening(library, weak, this, retryMs = 20L..40L)
        screening.start()
        val first = screening.state.value.current!!
        screening.decide("included")
        delay(5)
        assertEquals(PeerError.Code.AWAY, screening.state.value.retrying?.code)
        assertNull("it does not come back", screening.state.value.failure)
        assertNotEquals(first.at("id"), screening.state.value.current!!.at("id"))
        settled(screening)
        assertEquals(3, weak.screens.size)
        assertEquals("one id for every try", 1, weak.screens.map { it.first }.toSet().size)
        val s = screening.state.value
        assertNull(s.retrying)
        assertEquals(listOf(first.at("id").text), s.decided.map { it.id })
        assertEquals(39, s.total)
    }

    @Test
    fun aDecisionMadeWhileOneIsTakenBackWaitsForIt() = test {
        val slow = Weak(DemoPeer(fixtures, "演示电脑", pace = 0.0))
        val screening = Screening(library, slow, this)
        screening.start()
        val first = screening.state.value.current!!
        screening.decide("included")
        settled(screening)
        slow.undoGate = CompletableDeferred()
        val undoing = async { screening.undo() }
        delay(10)
        screening.decide("included")
        delay(20)
        assertEquals("nothing is sent while 撤销 is on its way", listOf("screen"), slow.order)
        slow.undoGate!!.complete(Unit)
        undoing.await()
        settled(screening)
        assertEquals(listOf("screen", "unscreen", "screen"), slow.order)
        assertEquals("the one taken back is the one meant", first.at("id"), screening.state.value.current!!.at("id"))
        assertEquals(1, screening.state.value.decided.size)
    }

    @Test
    fun aVisitWithDecisionsOnTheirWayIsTakenUpAgain() = test {
        val slow = Weak(DemoPeer(fixtures, "演示电脑", pace = 0.0)).apply { gate = CompletableDeferred() }
        val first = Screening.of(library, slow, this)
        first.start()
        repeat(3) { first.decide("irrelevant") }
        assertTrue(first.state.value.sending)
        // Left and come back while they are on their way: the same, and its first page read again without them.
        val again = Screening.of(library, slow, this)
        assertTrue(again === first)
        again.start()
        val s = again.state.value
        assertEquals("the computer still counts them; the phone does not", 37, s.total)
        val held = s.queue.map { it.at("id").text }
        assertTrue(s.decided.none { it.id in held })
        assertEquals(s.counts.values.sum(), s.total)
        slow.gate!!.complete(Unit)
        settled(again)
        // Nothing on its way: the next visit is a new one.
        assertTrue(Screening.of(library, slow, this) !== first)
    }

    @Test
    fun aDecisionNotYetSentIsTakenBackHere() = test {
        val weak = Weak(DemoPeer(fixtures, "演示电脑", pace = 0.0)).apply { gate = CompletableDeferred() }
        val screening = Screening(library, weak, this)
        screening.start()
        val s = screening.state
        screening.decide("included")
        delay(10)
        val second = s.value.current!!
        screening.decide("irrelevant")
        assertTrue(s.value.canUndo)
        screening.undo()
        assertEquals(second.at("id"), s.value.current!!.at("id"))
        assertEquals(1, s.value.decided.size)
        assertFalse("the first is on its way: 撤销 waits for it", s.value.canUndo)
        weak.gate!!.complete(Unit)
        settled(screening)
        assertEquals("the one taken back was never sent", listOf(1), weak.screens.map { it.second.size })
        assertTrue(s.value.canUndo)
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
        // No patience: the first try without an answer is the last.
        val screening = Screening(library, Unreached(DemoPeer(fixtures, "演示电脑", pace = 0.0)), this, patienceMs = 0)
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
                val decisions = frame.head.at("decisions").list
                val status = if (decisions.isEmpty()) frame.head.at("status").text else decisions.last().at("status").text
                if (decisions.isNotEmpty()) return@FakeRelay listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("write" to 7, "paper" to decisions.last().at("paper").text, "screening" to status, "was" to "pending", "left" to 10, "missing" to listOf("P-gone"), "most" to 50))))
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
        // Several go as `decisions`, under the id given; the answer says how many one takes and what was gone.
        val many = peer.screen("L-1", listOf(Choice("P-5", "included"), Choice("P-gone", "uncertain"), Choice("P-6", "irrelevant")), 7, "b".repeat(32))
        val head2 = relay.heads.last { it.at("do").text == "screen" }
        assertEquals("b".repeat(32), head2.at("id").text)
        assertTrue(head2.at("paper").isNull)
        assertEquals(listOf("P-5", "P-gone", "P-6"), head2.at("decisions").list.map { it.at("paper").text })
        assertEquals(Screened(7, "P-6", "irrelevant", "pending", true, 10, listOf("P-gone"), 50), many)
    }
}
