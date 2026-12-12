package com.wisp.study.remote

import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.security.SecureRandom

/** [RelayPeer] against the relay's wire played by [FakeRelay], the desk answering in it. */
class RelayPeerTest {
    private val secret = ByteArray(32).also(SecureRandom()::nextBytes)
    private lateinit var relay: FakeRelay
    private val peers = mutableListOf<RelayPeer>()

    companion object {
        /** A file of 600 KB: three parts. */
        val FILE = ByteArray(600_000) { (it % 251).toByte() }
        const val PART = 256 * 1024

        fun parts(id: Any?, whole: ByteArray, from: Int = 0, hashEvery: Boolean = true): List<Frame> {
            val sum = sha256Hex(whole)
            val frames = mutableListOf<Frame>()
            var at = from
            while (at < whole.size) {
                val size = minOf(PART, whole.size - at)
                val last = at + size == whole.size
                val part = mutableMapOf<String, Any?>("from" to at, "size" to size, "total" to whole.size, "last" to last)
                if (hashEvery || last) part["sha256"] = sum
                frames += Frame(jsonOf("v" to 1, "re" to id, "part" to part), whole.copyOfRange(at, at + size))
                at += size
            }
            return frames
        }
    }

    @Before
    fun setUp() {
        relay = FakeRelay(secret) { frame ->
            val head = frame.head
            val id = head.at("id")
            when (head.at("do").text) {
                "hello" -> listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("name" to "书房的 Mac", "app" to "0.33.0", "contract" to 1, "libraries" to listOf(mapOf("id" to "L-1", "name" to "根尖", "papers" to 3))))))
                "call" -> when (head.at("tool").text) {
                    "view_page" -> listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("page" to 2), "image" to mapOf("mimeType" to "image/png")), byteArrayOf(0x89.toByte(), 0x50, 0x4e, 0x47)))
                    // An answer larger than a part comes in parts, as a file does: the parts' bytes are its frame.
                    "view_figure" -> parts(id, Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("figure" to "F-1"), "image" to mapOf("mimeType" to "image/jpeg")), FILE).bytes())
                    "read_fulltext" -> listOf(Frame(jsonOf("v" to 1, "re" to id, "error" to "这个工具不能从手机上用。", "code" to "refused")))
                    "list_figures" -> listOf(Frame(jsonOf("v" to 2, "re" to id, "ok" to emptyMap<String, Any>())))
                    "list_references" -> listOf(Frame(jsonOf("v" to 1, "re" to id, "error" to "电脑上的版本太新。", "code" to "too_new")))
                    else -> listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("tool" to head.at("tool"), "args" to head.at("args"), "extra" to "passed over"))))
                }
                "file" -> parts(id, FILE, (head.at("from").long ?: 0).toInt(), hashEvery = true)
                "ask" -> listOf(
                    jsonOf("kind" to "started", "conversation" to "C-9", "model" to "m"),
                    jsonOf("kind" to "tool", "call" to "t1", "name" to "get_paper", "title" to "读文献记录", "state" to "running"),
                    jsonOf("kind" to "unknown-later", "x" to 1),
                    jsonOf("kind" to "tool", "call" to "t1", "name" to "get_paper", "title" to "读文献记录", "state" to "done"),
                    jsonOf("kind" to "text", "add" to "九类"),
                    jsonOf("kind" to "text", "add" to "细胞"),
                    jsonOf("kind" to "done", "conversation" to "C-9", "stopped" to false, "shown" to "九类细胞"),
                ).map { Frame(jsonOf("v" to 1, "re" to id, "event" to it)) }
                else -> emptyList()
            }
        }
    }

    @After
    fun tearDown() = peers.forEach { it.close() }

    private fun peer(): RelayPeer = RelayPeer(
        Pairing("https://relay.test/base", Base64Url.encode(secret), "Mac", 0), relay, "a".repeat(32), "Test", "0.1.0",
        Timing(answerWaitMs = 8_000, streamWaitMs = 8_000, lookEveryMs = 100, backoffFirstMs = 100),
    ).also { peers += it }

    /** A call the desk echoes: its word comes back as the answer's `args.query`. */
    private suspend fun RelayPeer.echo(word: String): String = call("list_papers", jsonOf("query" to word)).json.at("args").at("query").text

    private fun test(body: suspend kotlinx.coroutines.CoroutineScope.() -> Unit) = runBlocking { withTimeout(30_000) { body() } }

    @Test
    fun readingResumesAndOnlyTheMaskIsSent() = test {
        val file = "wisp_" + "a".repeat(48)
        val ink = Ink(2, 1, byteArrayOf(-1,0))
        relay.desk = { request ->
            val id = request.head.at("id")
            when (request.head.at("do").text) {
                "reading" -> listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("items" to listOf(mapOf("id" to file))))))
                "readingFile" -> parts(id, FILE, request.head.at("from").int!!)
                "signature" -> {
                    assertArrayEquals(ink.mask, request.body)
                    assertEquals(2, request.head.at("width").int)
                    listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to emptyMap<String, String>())))
                }
                else -> listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to emptyMap<String, String>())))
            }
        }
        val peer = peer()
        assertEquals(file, peer.waitingPdfs().single().at("id").text)
        val dir = Files.createTempDirectory("reading").toFile()
        try {
            val cache = PdfCache(dir, 100)
            File(dir, cache.name(file, peer.cacheScope) + ".part").writeBytes(FILE.copyOf(800))
            val held = cache.fetch(file, "", "", peer, reading = true) { _, _ -> }
            assertArrayEquals(FILE, held.readBytes())
            assertEquals(800, relay.heads.last().at("from").int)
            peer.received(file)
            peer.sendSignature(ink)
        } finally { dir.deleteRecursively() }
    }

    @Test
    fun inkFollowsTheStrokes() {
        val pixels = IntArray(100*60) { -1 }
        assertNull(Ink.extract(100,60,pixels))
        for (x in 10..69) pixels[20*100+x] = 0
        for (y in 20..39) pixels[y*100+10] = 0
        val ink = Ink.extract(100,60,pixels)!!
        assertEquals(60, ink.width)
        assertEquals(20, ink.height)
        assertEquals(-16777216, ink.pixels().first())
        assertEquals(0, ink.pixels().last())
    }

    @Test
    fun helloOpensTheRoomAndIsAnswered() = test {
        val hello = peer().hello()
        assertEquals("书房的 Mac", hello.name)
        assertEquals(1, hello.contract)
        assertEquals("根尖", hello.libraries.at(0).at("name").text)
        assertTrue(relay.roomExists())
        assertEquals("PUT /base/v1/rooms/${relay.keys.room}", relay.requests.first())
        val head = relay.heads.first()
        assertEquals(1, head.at("v").int)
        assertEquals("hello", head.at("do").text)
        assertEquals(32, head.at("id").text.length)
        assertEquals("a".repeat(32), head.at("device").at("id").text)
        assertEquals("android", head.at("device").at("platform").text)
        assertEquals("or the computer offers it no PDF", true, head.at("device").at("reading").bool)
        assertFalse("every GET waits 25 seconds", relay.badWait)
    }

    @Test
    fun aCallIsAnsweredAndUnknownFieldsArePassedOver() = test {
        val peer = peer()
        val answer = peer.call("list_papers", jsonOf("library" to "L-1", "query" to "root"))
        assertEquals("list_papers", answer.json.at("tool").text)
        assertEquals("root", answer.json.at("args").at("query").text)
        val page = peer.call("view_page", jsonOf("paperId" to "P", "page" to 2))
        assertArrayEquals(byteArrayOf(0x89.toByte(), 0x50, 0x4e, 0x47), page.image)
        assertEquals("image/png", page.mimeType)
    }

    @Test
    fun aToolThatWritesIsNotSent() = test {
        val peer = peer()
        peer.hello()
        val before = relay.heads.size
        try {
            peer.call("set_reading", jsonOf("library" to "L-1", "id" to "P", "reading" to "read"))
            fail("a writing tool was sent")
        } catch (e: PeerError) {
            assertEquals(PeerError.Code.REFUSED, e.code)
        }
        assertEquals(before, relay.heads.size)
    }

    @Test
    fun anAnswerLargerThanAPartIsReadFromItsParts() = test {
        val figure = peer().call("view_figure", jsonOf("figureId" to "F-1"))
        assertEquals("F-1", figure.json.at("figure").text)
        assertEquals("image/jpeg", figure.mimeType)
        assertArrayEquals(FILE, figure.image)
    }

    @Test
    fun anErrorIsTheComputersSentenceAndANewerVersionAsksForAnUpdate() = test {
        val peer = peer()
        try { peer.call("read_fulltext", JsonObject(emptyMap())); fail() } catch (e: PeerError) {
            assertEquals(PeerError.Code.REFUSED, e.code)
            assertEquals("这个工具不能从手机上用。", e.said)
        }
        for (tool in listOf("list_figures", "list_references")) {
            try { peer.call(tool, JsonObject(emptyMap())); fail() } catch (e: PeerError) { assertEquals(PeerError.Code.APP_TOO_OLD, e.code) }
        }
    }

    @Test
    fun aLostAnswerIsFetchedAgainAndARepeatedFrameIsPassedOver() = test {
        val peer = peer()
        relay.loseNextAnswer = true
        assertEquals("one", peer.echo("one"))
        relay.repeatNext = true
        assertEquals("two", peer.echo("two"))
        // The repeated frame (the answer to "one") was passed over, not handed to "two".
        assertEquals("three", peer.echo("three"))
    }

    @Test
    fun aPostLostOnTheNetworkIsSentAgain() = test {
        relay.failPosts = 1
        assertEquals("again", peer().echo("again"))
    }

    @Test
    fun aBusyRelayIsTriedAgainAfterWhatItSays() = test {
        relay.busyNext = 2
        assertEquals("busy", peer().echo("busy"))
    }

    @Test
    fun aRestartedRelayIsOpenedAgainAndReadFromZero() = test {
        val peer = peer()
        peer.echo("before")
        relay.restart()
        assertFalse(relay.roomExists())
        assertEquals("after", peer.echo("after"))
        assertTrue(relay.roomExists())
        assertTrue(relay.requests.count { it.startsWith("PUT") } >= 2)
    }

    @Test
    fun aRelayThatIsDownIsOfflineAndTheNetworkComingBackWakesThePoll() = test {
        val peer = peer()
        peer.hello()
        relay.down = true
        try { peer.echo("lost"); fail() } catch (e: PeerError) { assertEquals(PeerError.Code.OFFLINE, e.code) }
        assertEquals(Presence.OFFLINE, peer.presenceNow)
        relay.down = false
        peer.networkChanged()
        assertEquals("back", peer.echo("back"))
    }

    @Test
    fun aFileComesInPartsAndGoesOnFromABreak() = test {
        val peer = peer()
        val folder = Files.createTempDirectory("pdf").toFile()
        val cache = PdfCache(folder)
        // A break after the first part: the part file holds 256 KB.
        File(folder, cache.name("R-1", peer.cacheScope) + ".part").writeBytes(FILE.copyOf(PART))
        var last = 0L to 0L
        val file = cache.fetch("R-1", "L-1", "P-1", peer) { held, total -> last = held to total }
        assertArrayEquals(FILE, file.readBytes())
        assertEquals(FILE.size.toLong() to FILE.size.toLong(), last)
        assertEquals(PART.toLong(), relay.heads.last { it.at("do").text == "file" }.at("from").long)
        // Kept: the second time nothing is asked.
        val asked = relay.heads.size
        cache.fetch("R-1", "L-1", "P-1", peer) { _, _ -> }
        assertEquals(asked, relay.heads.size)
        cache.clear()
        assertEquals(0L, cache.size())
    }

    @Test
    fun aFileWhoseHashDoesNotMatchIsNotKept() = test {
        val peer = peer()
        val folder = Files.createTempDirectory("pdf").toFile()
        relay.desk = { frame -> parts(frame.head.at("id"), FILE).map { Frame(it.head.with("part", it.head.at("part").with("sha256", "0".repeat(64))), it.body) } }
        try { PdfCache(folder).fetch("R-2", "L-1", "P-1", peer) { _, _ -> }; fail() } catch (e: PeerError) { assertEquals(PeerError.Code.BROKEN, e.code) }
        assertEquals(0, folder.listFiles()!!.size)
    }

    @Test
    fun theCacheKeepsUnderItsCapTheFilesReadLatest() {
        val folder = Files.createTempDirectory("pdf").toFile()
        val cache = PdfCache(folder, cap = 250)
        for ((n, name) in listOf("a", "b", "c").withIndex()) {
            File(folder, "$name.pdf").apply { writeBytes(ByteArray(100)); setLastModified(1_000_000L + n * 1000) }
        }
        cache.cached("a", scope = "")
        cache.trim()
        assertEquals(listOf("a.pdf", "c.pdf"), folder.list()!!.sorted())
    }

    @Test
    fun anAskGivesItsEventsInOrder() = test {
        val peer = peer()
        val asking = peer.ask(Question("L-1", null, null, "几类？"))
        val events = asking.events.toList()
        assertEquals(listOf(
            AskEvent.Started("C-9", "m"),
            AskEvent.Tool("t1", "get_paper", "读文献记录", ToolState.RUNNING),
            AskEvent.Tool("t1", "get_paper", "读文献记录", ToolState.DONE),
            AskEvent.Text("九类"), AskEvent.Text("细胞"),
            AskEvent.Done("C-9", false, "九类细胞"),
        ), events)
        val head = relay.heads.last { it.at("do").text == "ask" }
        assertEquals(asking.id, head.at("id").text)
        assertEquals(JsonNull, head["paper"])
        assertEquals(JsonNull, head["conversation"])
        assertEquals("几类？", head.at("text").text)
    }

    @Test
    fun stopNamesTheAsk() = test {
        peer().stop("0123")
        val head = relay.heads.last()
        assertEquals("stop", head.at("do").text)
        assertEquals("0123", head.at("ask").text)
    }

    @Test
    fun theComputerEndingThePairingIsHeardAndItDeletesTheRoom() = test {
        val peer = peer()
        peer.hello()
        val ended = async { peer.presence().first { it == Presence.UNPAIRED } }
        relay.deskSays(Frame(jsonOf("v" to 1, "note" to mapOf("kind" to "unpaired"))))
        assertEquals(Presence.UNPAIRED, ended.await())
        withTimeout(5_000) { while (relay.roomExists()) kotlinx.coroutines.delay(20) }
        try { peer.echo("after"); fail() } catch (e: PeerError) { assertEquals(PeerError.Code.UNPAIRED, e.code) }
    }

    private fun note(id: String, what: String = "answer", conversation: String = "C-1") =
        mapOf("kind" to "notice", "id" to id, "at" to "2026-12-08T09:30:00.000Z", "library" to "L-1", "libraryName" to "根尖", "what" to what, "conversation" to conversation, "paper" to "", "said" to "助手答完了：「根尖」", "error" to false)

    @Test
    fun theComputersNoticeComesThroughTheRelayAndOneOfAnotherKindIsPassedOver() = test {
        val peer = peer()
        peer.hello()
        relay.deskSays(Frame(jsonOf("v" to 1, "note" to note("N-1"))))
        relay.deskSays(Frame(jsonOf("v" to 1, "note" to note("N-2", what = "later"))))
        relay.deskSays(Frame(jsonOf("v" to 1, "note" to note("N-3", what = "run", conversation = ""))))
        // Read by one look, before anyone collects: kept for the collector.
        peer.lookOnce()
        val notices = withTimeout(5_000) { peer.notices().take(2).toList() }
        assertEquals(listOf("N-1", "N-3"), notices.map { it.id })
        assertEquals(Notice.What.RUN, notices[1].what)
        assertEquals("根尖", notices[0].libraryName)
        // Kept as it came, and read back the same.
        assertEquals(notices[0], Notice.of(notices[0].json()))
        assertNull(Notice.of(jsonOf("kind" to "notice", "library" to "L-1", "what" to "run")))
        // The link goes on answering.
        assertEquals("书房的 Mac", peer.hello().name)
    }

    @Test
    fun aRelayWithAKeyThatLostTheRoomIsWaitedOnUntilTheComputerOpensIt() = test {
        val peer = peer()
        peer.hello()
        // The relay restarts set up with a key: the phone's `PUT` is answered 401 `key` until the computer opens the room.
        relay.key = "k"
        relay.restart()
        val puts = relay.requests.count { it.startsWith("PUT") }
        val answer = async { peer.echo("after") }
        kotlinx.coroutines.delay(1_500)
        assertFalse(relay.roomExists())
        assertEquals("the computer is not there yet; the pairing stands", Presence.AWAY, peer.presenceNow)
        assertFalse(answer.isCompleted)
        // Backed off as for a relay that is away (100 ms doubling here), not tried in a loop.
        val tried = relay.requests.count { it.startsWith("PUT") } - puts
        assertTrue("tried $tried times in 1.5 s", tried in 2..8)
        // The computer opens the room: the request goes by itself and is answered.
        relay.deskOpens()
        assertEquals("after", answer.await())
        assertEquals(1, relay.heads.count { it.at("args").at("query").str == "after" })
        assertEquals("again", peer.echo("again"))
        assertTrue(peer.presenceNow == Presence.HERE || peer.presenceNow == Presence.AWAY)
    }

    @Test
    fun theFirstHelloOnARelayWithAKeyWaitsForTheComputer() = test {
        relay.key = "k"
        val peer = peer()
        val hello = async { peer.hello() }
        kotlinx.coroutines.delay(500)
        assertFalse(hello.isCompleted)
        assertEquals(Presence.AWAY, peer.presenceNow)
        relay.deskOpens()
        assertEquals("书房的 Mac", hello.await().name)
    }

    @Test
    fun aRoomNotOpenedAndOnlyTheRoomsOwnRefusalAreToldApart() = test {
        suspend fun refusal(body: String): RelayFailure {
            val client = RelayClient("https://relay.test", "r", "t") { HttpResponse(401, emptyMap(), body.toByteArray()) }
            try { client.open(); fail() } catch (e: RelayFailure) { return e }
            throw AssertionError()
        }
        assertEquals(RelayFailure.NotOpened, refusal("{\"error\":\"…\",\"code\":\"key\"}"))
        assertEquals(RelayFailure.Unauthorized, refusal("{\"error\":\"…\",\"code\":\"token\"}"))
        assertEquals(RelayFailure.Unauthorized, refusal("{\"error\":\"…\"}"))
        assertEquals(RelayFailure.Unauthorized, refusal(""))
    }

    @Test
    fun aRoomHeldByAnotherTokenStillEndsThePairing() = test {
        relay.key = "k"
        relay.deskOpensAs("another")
        try { peer().echo("refused"); fail() } catch (e: PeerError) { assertEquals(PeerError.Code.UNPAIRED, e.code) }
    }

    @Test
    fun presenceFollowsWhenTheDeskWasSeen() = test {
        relay.deskSeen = 2.0
        val peer = peer()
        assertEquals(Presence.HERE, peer.presence().first { it == Presence.HERE })
        relay.deskSeen = 300.0
        assertEquals(Presence.AWAY, peer.presence().first { it == Presence.AWAY })
    }

    @Test
    fun unpairingTellsTheDeskAndLeavesTheRoomToIt() = test {
        val peer = peer()
        peer.hello()
        peer.unpair()
        val last = relay.heads.last()
        assertEquals("unpaired", last.at("note").at("kind").str)
        assertNull("a note, not a request", last.at("id").str)
        assertFalse("the computer deletes the room once it read the note", relay.requests.any { it.startsWith("DELETE") })
    }

    @Test
    fun aFrameThatDoesNotOpenIsDroppedAndCounted() = test {
        val peer = peer()
        peer.hello()
        peer.take(RelayFrame(Long.MAX_VALUE / 4, ByteArray(40)))
        assertEquals(1, peer.dropped)
    }
}
