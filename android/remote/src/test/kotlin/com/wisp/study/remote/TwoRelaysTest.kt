package com.wisp.study.remote

import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException
import java.net.URI
import java.security.SecureRandom

/**
 * Step 5's two relays (docs/dev/mobile.md, "Two relays"): the relay the pairing was made through and the computer's
 * own on the local network, both played by [FakeRelay], with one desk behind them that answers a request on the relay
 * it came by, sends the events of an `ask` where a frame from the phone last came, and answers a request sent again by
 * another relay as rule 8 says.
 */
class TwoRelaysTest {
    private val secret = ByteArray(32).also(SecureRandom()::nextBytes)
    private val desk = Desk()
    private val far = FakeRelay(secret) { desk.heard(it, Way.FAR) }
    private val near = FakeRelay(secret) { desk.heard(it, Way.NEAR) }
    private val hosts = Http { request ->
        when (URI(request.url).host) {
            "far.test" -> far.send(request)
            "192.168.1.5" -> near.send(request)
            else -> throw IOException("no such host")
        }
    }
    @Volatile private var onWifi = true
    private val learnt = mutableListOf<String?>()
    private val relays = mutableListOf<String>()
    private val peers = mutableListOf<RelayPeer>()

    private enum class Way { FAR, NEAR }

    companion object {
        const val FAR = "https://far.test"
        const val NEAR = "http://192.168.1.5:4880"
        private val ABSENT = Any()
    }

    /** The computer: which relay a frame from the phone last came by, the ids it read by each, and its asks. */
    private inner class Desk {
        @Volatile var last: Way? = null
        val seen = HashMap<String, Way>()
        /** What `hello` says of the computer's own relay: a URL, null, or nothing ([ABSENT], an older computer). */
        @Volatile var nearSaid: Any? = ABSENT
        /** What `hello` says of the far relay the computer goes through now: a URL, null, or nothing ([ABSENT]). */
        @Volatile var relaySaid: Any? = ABSENT
        /** Requests that come by these relays are read and not answered (the relay dies before the answer). */
        val silentOn = HashSet<Way>()
        /** The asks: their last frame once they ended. */
        val asks = HashMap<String, Frame?>()

        fun relay(way: Way) = if (way == Way.FAR) far else near

        fun heard(frame: Frame, by: Way): List<Frame> {
            val head = frame.head
            val id = head.at("id").text
            if (id.isEmpty()) return emptyList()
            synchronized(this) {
                last = by
                val before = seen.put(id, by)
                // The same request by the same relay is a repeat; by another, it is answered again there (rule 8).
                if (before == by || by in silentOn) return emptyList()
                return when (head.at("do").text) {
                    "hello" -> {
                        val ok = mutableMapOf<String, Any?>("name" to "书房的 Mac", "app" to "0.33.0", "contract" to 1, "libraries" to emptyList<Any>())
                        if (nearSaid !== ABSENT) ok["near"] = nearSaid
                        if (relaySaid !== ABSENT) ok["relay"] = relaySaid
                        listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to ok)))
                    }
                    "call" -> listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("query" to head.at("args").at("query")))))
                    "file" -> RelayPeerTest.parts(id, RelayPeerTest.FILE, (head.at("from").long ?: 0).toInt())
                    // An ask is not asked twice: once it ended, its last frame alone comes again. Nor is a paper
                    // added twice, or a podcast made twice.
                    "ask", "add", "podcast" -> if (asks.containsKey(id)) listOfNotNull(asks[id]) else { asks[id] = null; emptyList() }
                    else -> emptyList()
                }
            }
        }

        /** An event of the ask `id`, sent by the computer by itself where the phone last was. */
        fun event(id: String, event: JsonObject) {
            val frame = Frame(jsonOf("v" to 1, "re" to id, "event" to event))
            val to = synchronized(this) {
                if (event.at("kind").text in setOf("done", "failed")) asks[id] = frame
                last!!
            }
            relay(to).deskSays(frame)
        }

        /** The answer of the request `id` (an `add`), sent where the phone is now and kept as its last frame. */
        fun answer(id: String, ok: Map<String, Any?>) {
            val frame = Frame(jsonOf("v" to 1, "re" to id, "ok" to ok))
            val to = synchronized(this) {
                asks[id] = frame
                last!!
            }
            relay(to).deskSays(frame)
        }

        /** The id of the latest request of this `do` the computer read. */
        fun latest(what: String): String? = synchronized(this) { (near.heads + far.heads).lastOrNull { it.at("do").text == what }?.at("id")?.text }
    }

    @After
    fun tearDown() = peers.forEach { it.close() }

    private fun peer(near: String? = NEAR, relay: String = FAR): RelayPeer = RelayPeer(
        Pairing(relay, Base64Url.encode(secret), "Mac", 0, near), hosts, "a".repeat(32), "Test", "0.1.0",
        Timing(answerWaitMs = 8_000, streamWaitMs = 8_000, lookEveryMs = 100, backoffFirstMs = 100),
        localNetwork = { onWifi },
        nearLearnt = { synchronized(learnt) { learnt += it } },
        relayLearnt = { synchronized(relays) { relays += it } },
    ).also { peers += it }

    private fun test(body: suspend kotlinx.coroutines.CoroutineScope.() -> Unit) = runBlocking { withTimeout(30_000) { body() } }

    private suspend fun eventually(what: String, check: () -> Boolean) {
        repeat(300) { if (check()) return; delay(20) }
        throw AssertionError("never: $what")
    }

    private fun FakeRelay.got(id: String) = heads.any { it.at("id").text == id }
    private fun FakeRelay.asked(what: String) = heads.any { it.at("do").text == what }

    private suspend fun RelayPeer.echo(word: String): String = call("list_papers", jsonOf("query" to word)).json.at("query").text

    @Test
    fun theNearRelayIsTakenOnTheLocalNetwork() = test {
        val peer = peer()
        peer.hello()
        assertEquals(Route(true, NEAR), peer.routeNow)
        assertEquals("near", peer.echo("near"))
        assertTrue(near.asked("hello"))
        assertFalse("nothing went to the far relay", far.requests.any { it.startsWith("POST") })
    }

    @Test
    fun theFarRelayOffTheLocalNetworkOrWhenTheNearOneIsSlowOrGone() = test {
        onWifi = false
        val off = peer()
        assertEquals("far", off.echo("far"))
        assertEquals(Route(false, FAR), off.routeNow)
        assertTrue("off Wi-Fi the near relay is not even asked", near.requests.isEmpty())

        onWifi = true
        near.greetDelayMs = 2_000
        assertEquals("slow", peer().echo("slow"))
        assertEquals(Route(false, FAR), peers.last().routeNow)

        near.greetDelayMs = 0
        near.down = true
        assertEquals("gone", peer().echo("gone"))
        assertEquals(Route(false, FAR), peers.last().routeNow)
    }

    @Test
    fun onlyTheFarRelayWhenThePairingKnowsNoOther() = test {
        val peer = peer(near = null)
        peer.hello()
        assertEquals(Route(false, FAR), peer.routeNow)
        assertTrue(near.requests.isEmpty())
        assertTrue("an older computer's hello leaves it so", synchronized(learnt) { learnt.isEmpty() })
    }

    @Test
    fun theNearRelayDyingMidRequestHasItSentAgainByTheFarOne() = test {
        val peer = peer()
        peer.hello()
        desk.silentOn += Way.NEAR
        val answer = async { peer.echo("again") }
        eventually("the call reached the near relay") { near.asked("call") }
        near.down = true
        assertEquals("again", answer.await())
        assertEquals(Route(false, FAR), peer.routeNow)
        assertTrue("hello is said again on the new relay", far.asked("hello"))
        val id = near.heads.first { it.at("do").text == "call" }.at("id").text
        assertTrue("the request went again with its id", far.got(id))
    }

    @Test
    fun theNearRelayIsLearntFromHelloAndForgottenOnNull() = test {
        val peer = peer(near = null)
        desk.nearSaid = NEAR
        peer.hello()
        eventually("the near relay taken") { peer.routeNow == Route(true, NEAR) }
        assertEquals(listOf<String?>(NEAR), synchronized(learnt) { learnt.toList() })
        assertEquals("by near", peer.echo("by near"))
        assertTrue(near.asked("call"))

        desk.nearSaid = ABSENT
        peer.hello()
        assertEquals("a hello without the field leaves it", Route(true, NEAR), peer.routeNow)

        desk.nearSaid = null
        peer.hello()
        eventually("back on the far relay") { peer.routeNow == Route(false, FAR) }
        assertEquals(listOf(NEAR, null), synchronized(learnt) { learnt.toList() })
        onWifi = true
        peer.networkChanged()
        delay(200)
        assertEquals("a near relay forgotten is not tried", Route(false, FAR), peer.routeNow)
    }

    /**
     * A pairing made while the computer ran its own relay alone, told by `hello` of the far relay the computer goes
     * through now: it takes it as its far relay, keeps it with the pairing, and away from the local network goes on
     * through it; an `OFFLINE` before that says the pairing knows the local network alone.
     */
    @Test
    fun aPairingOnTheLocalNetworkAloneLearnsTheFarRelayFromHello() = test {
        val peer = peer(near = null, relay = NEAR)
        peer.hello()
        eventually("the computer's own relay used") { peer.routeNow == Route(false, NEAR) }
        assertTrue(synchronized(relays) { relays.isEmpty() })

        desk.relaySaid = FAR
        desk.nearSaid = NEAR
        peer.hello()
        assertEquals(listOf(FAR), synchronized(relays) { relays.toList() })
        // On the local network the computer's own relay is still the one used, now as the near one.
        eventually("the near relay taken") { peer.routeNow == Route(true, NEAR) }
        assertEquals("home", peer.echo("home"))

        // Away from it: the far relay.
        near.down = true
        assertEquals("away", peer.echo("away"))
        eventually("on the far relay") { peer.routeNow == Route(false, FAR) }
        assertTrue(far.asked("call"))
        // Told again, nothing more is kept.
        peer.hello()
        assertEquals(listOf(FAR), synchronized(relays) { relays.toList() })
    }

    @Test
    fun aPairingOnTheLocalNetworkAloneSaysSoWhenOutOfReach() = test {
        val peer = peer(near = null, relay = NEAR)
        near.down = true
        try { peer.echo("gone"); throw AssertionError("answered") } catch (e: PeerError) {
            assertEquals(PeerError.Code.OFFLINE, e.code)
            assertTrue(e.localOnly)
        }
        // A pairing with a relay elsewhere is told so no more.
        val paired = peer()
        paired.hello()
        far.down = true
        try { paired.echo("gone"); throw AssertionError("answered") } catch (e: PeerError) {
            assertEquals(PeerError.Code.OFFLINE, e.code)
            assertFalse(e.localOnly)
        }
    }

    @Test
    fun anAskBegunOnOneRelayEndsOnTheOther() = test {
        val peer = peer()
        peer.hello()
        val asking = peer.ask(Question("L-1", null, null, "细胞有几类？"))
        val events = async { asking.events.toList() }
        eventually("the ask reached the near relay") { desk.asks.containsKey(asking.id) }
        desk.event(asking.id, jsonOf("kind" to "started", "conversation" to "C-1", "model" to "m"))
        desk.event(asking.id, jsonOf("kind" to "text", "add" to "九类"))
        eventually("the first events read") { near.requests.count { it.startsWith("GET") } > 2 }

        // The phone leaves Wi-Fi: the far relay is chosen, the ask sent there again, and the computer goes on there.
        onWifi = false
        peer.networkChanged()
        eventually("the ask sent again by the far relay") { far.got(asking.id) }
        assertEquals(Way.FAR, desk.last)
        desk.event(asking.id, jsonOf("kind" to "text", "add" to "细胞"))
        desk.event(asking.id, jsonOf("kind" to "done", "conversation" to "C-1", "stopped" to false, "shown" to "九类细胞"))
        val all = events.await()
        val done = all.last() as AskEvent.Done
        assertEquals("九类细胞", done.shown)
        assertEquals("not asked twice", 1, desk.asks.size)
    }

    @Test
    fun aPodcastBegunOnOneRelayEndsOnTheOtherOnce() = test {
        val peer = peer()
        peer.hello()
        val events = async { peer.podcast("L-1", "P-1").toList() }
        eventually("the podcast reached the near relay") { desk.latest("podcast") != null }
        val id = desk.latest("podcast")!!
        desk.event(id, jsonOf("kind" to "started"))
        desk.event(id, jsonOf("kind" to "progress", "turns" to 1, "seconds" to 9.5))
        eventually("the first events read") { near.requests.count { it.startsWith("GET") } > 2 }

        // Off Wi-Fi: the request is sent again by the far relay with its id, and the making goes on there.
        onWifi = false
        peer.networkChanged()
        eventually("the podcast sent again by the far relay") { far.got(id) }
        desk.event(id, jsonOf("kind" to "progress", "turns" to 2, "seconds" to 20.0))
        desk.event(id, jsonOf("kind" to "done", "sound" to "F-s", "script" to "F-t", "seconds" to 20.0))
        val all = events.await()
        assertEquals(PodcastEvent.Done("F-s", "F-t", 20.0), all.last())
        assertEquals(1, all.count { it is PodcastEvent.Done })
        assertEquals(PodcastEvent.Progress(2, 20.0), all[all.size - 2])
        assertEquals("not made twice", 1, desk.asks.size)
    }

    @Test
    fun aPaperAddedWhileTheRelayChangesIsAnsweredOnceOnTheOther() = test {
        val peer = peer()
        peer.hello()
        val added = async { peer.add("L-1", "10.1038/s41586-020-2649-2") }
        eventually("the add reached the near relay") { desk.latest("add") != null }
        val id = desk.latest("add")!!
        // The near relay dies while the computer looks the paper up: the phone finds the far one, sends the add again
        // there, and the computer, which does not add it twice, answers there when it is done.
        near.down = true
        eventually("the add sent again by the far relay") { far.got(id) }
        desk.answer(id, mapOf("outcome" to "added", "paperId" to "P-9", "title" to "Array programming with NumPy", "pdf" to "saved", "library" to "L-1"))
        val answer = added.await()
        assertEquals(Added.Outcome.ADDED, answer.outcome)
        assertEquals("P-9", answer.paperId)
        assertEquals(Added.Pdf.SAVED, answer.pdf)
        assertEquals(1, desk.asks.size)
        assertEquals(Route(false, FAR), peer.routeNow)
    }

    @Test
    fun whatTheNewRelayMustCarryIsSentUntilItGoesThrough() = test {
        val peer = peer()
        peer.hello()
        val asking = peer.ask(Question("L-1", null, null, "细胞有几类？"))
        val events = async { asking.events.toList() }
        eventually("the ask reached the near relay") { desk.asks.containsKey(asking.id) }
        desk.event(asking.id, jsonOf("kind" to "started", "conversation" to "C-1", "model" to "m"))
        // Off Wi-Fi the network is changing under the phone: its first posts by the far relay are lost on the way.
        far.failPosts = 3
        onWifi = false
        peer.networkChanged()
        eventually("the ask sent again by the far relay") { far.got(asking.id) }
        assertEquals(Way.FAR, desk.last)
        desk.event(asking.id, jsonOf("kind" to "done", "conversation" to "C-1", "stopped" to false, "shown" to "九类细胞"))
        assertEquals("九类细胞", (events.await().last() as AskEvent.Done).shown)
    }

    @Test
    fun aPostHeldByARelayLeftBehindIsBrokenOffAndTheRequestAnsweredByTheNewOne() = test {
        val peer = peer()
        peer.hello()
        // The near relay takes posts and never answers them: the request waits on it until the phone leaves Wi-Fi.
        near.silentPosts = true
        val answer = async { peer.echo("moved") }
        delay(300)
        onWifi = false
        val at = System.currentTimeMillis()
        peer.networkChanged()
        assertEquals("moved", answer.await())
        assertTrue("answered at once, not after the post's timeout", System.currentTimeMillis() - at < 3_000)
        assertEquals(Route(false, FAR), peer.routeNow)
    }

    @Test
    fun anAskThatEndedWhileTheRelayChangedEndsByItsLastFrameAlone() = test {
        val peer = peer()
        peer.hello()
        val asking = peer.ask(Question("L-1", null, null, "细胞有几类？"))
        val events = async { asking.events.toList() }
        eventually("the ask reached the near relay") { desk.asks.containsKey(asking.id) }
        desk.event(asking.id, jsonOf("kind" to "started", "conversation" to "C-1", "model" to "m"))
        // The near relay dies with the end of the answer in it: the phone finds the far one after two failures, sends
        // the ask again, and the computer, whose ask had ended, sends its last frame alone (rule 8).
        near.down = true
        desk.event(asking.id, jsonOf("kind" to "text", "add" to "九类细胞"))
        desk.event(asking.id, jsonOf("kind" to "done", "conversation" to "C-1", "stopped" to false, "shown" to "九类细胞"))
        val all = events.await()
        assertEquals("九类细胞", (all.last() as AskEvent.Done).shown)
        assertTrue(all.none { it is AskEvent.Text })
        assertEquals(Route(false, FAR), peer.routeNow)
    }

    @Test
    fun aFileSentAgainByAnotherRelayComesWhole() = test {
        val peer = peer()
        peer.hello()
        // The near relay carries the first part only, then dies; the far one answers the file again from its start.
        val firstOnly = RelayPeerTest.parts("x", RelayPeerTest.FILE).size
        near.desk = { frame ->
            val answer = desk.heard(frame, Way.NEAR)
            if (frame.head.at("do").text == "file") { near.down = true; answer.take(1) } else answer
        }
        val parts = peer.file("L-1", "P-1", "F-1", 0).toList()
        assertTrue(firstOnly > 2)
        val bytes = parts.fold(ByteArray(0)) { all, part -> assertEquals(all.size.toLong(), part.from); all + part.bytes }
        assertArrayEquals(RelayPeerTest.FILE, bytes)
        assertTrue(parts.last().last)
        assertEquals(Route(false, FAR), peer.routeNow)
    }

    @Test
    fun aRepeatedPartOfAnAnswerStartsItAnew() {
        val frame = Frame(jsonOf("v" to 1, "re" to "x", "ok" to mapOf("figure" to "F-1")), RelayPeerTest.FILE)
        val parts = RelayPeerTest.parts("x", frame.bytes())
        val whole = RelayPeer.whole(listOf(parts[0], parts[1]) + parts)
        assertEquals("F-1", whole.head.at("ok").at("figure").text)
        assertArrayEquals(RelayPeerTest.FILE, whole.body)
    }

    @Test
    fun aNearRelayThatMayNotBeReachedIsPassedOver() {
        assertNull(Pairing.read(Pairing(FAR, Base64Url.encode(secret), "Mac", 0, "http://example.org:4880").json())!!.near)
        assertEquals(NEAR, Pairing.read(Pairing(FAR, Base64Url.encode(secret), "Mac", 0, NEAR).json())!!.near)
    }
}
