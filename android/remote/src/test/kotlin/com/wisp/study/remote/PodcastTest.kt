package com.wisp.study.remote

import com.wisp.study.remote.demo.DemoFixtures
import com.wisp.study.remote.demo.DemoPeer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/** 播客 on the phone: the turn heard, where it goes on, and the sound played while it comes. */
class PodcastTest {
    private val sound = ByteArray(600_000) { (it * 7 % 253).toByte() }
    private val part = 256 * 1024

    /**
     * A computer that sends [whole] in parts of [part] bytes from where it is asked, each after [gate] lets it (a
     * channel the test sends to), with [hash] in every part; [calls] answers a tool.
     */
    private inner class Parts(
        val whole: () -> ByteArray,
        val hash: () -> String = { sha256Hex(sound) },
        val gate: Channel<Unit>? = null,
        val calls: (String, JsonObject) -> CallAnswer = { _, _ -> throw PeerError(PeerError.Code.REFUSED) },
    ) : Peer {
        val asked = mutableListOf<Long>()
        override val isDemo = false
        override suspend fun hello() = Hello("", "", 1, JsonObject(emptyMap()))
        override suspend fun call(tool: String, args: JsonObject) = calls(tool, args)
        override fun file(library: String, paper: String, file: String, from: Long): Flow<FilePart> = flow {
            asked += from
            val bytes = whole()
            var at = from.toInt()
            do {
                gate?.receive()
                val size = minOf(part, bytes.size - at)
                emit(FilePart(at.toLong(), size.toLong(), bytes.size.toLong(), hash(), at + size >= bytes.size, bytes.copyOfRange(at, at + size)))
                at += size
            } while (at < bytes.size)
        }
        override fun ask(question: Question) = Asking("", emptyFlow())
        override suspend fun stop(ask: String) {}
        override fun presence() = flowOf(Presence.HERE)
        override suspend fun unpair() {}
    }

    private fun folder() = Files.createTempDirectory("podcast").toFile()

    @Test
    fun theTurnHeardIsTheLastBegunByThen() {
        val turns = listOf(Turn(0, "小星", "大家好", 0.0, 3.2), Turn(1, "阿潮", "今天聊根", 3.7, 9.0), Turn(0, "小星", "好", 9.5, 10.0))
        assertEquals(-1, Podcasts.turnAt(emptyList(), 4.0))
        assertEquals(0, Podcasts.turnAt(turns, 0.0))
        assertEquals(0, Podcasts.turnAt(turns, 3.5))
        assertEquals(1, Podcasts.turnAt(turns, 3.7))
        assertEquals(2, Podcasts.turnAt(turns, 60.0))
        assertEquals(-1, Podcasts.turnAt(listOf(Turn(0, "", "", 1.0, 2.0)), 0.5))
    }

    @Test
    fun itGoesOnTwoSecondsBeforeWhereItWasLeftOrFromTheStartWhenHeard() {
        assertEquals(0.0, Podcasts.resumeAt(null, 300.0), 0.0)
        assertEquals(0.0, Podcasts.resumeAt(1.0, 300.0), 0.0)
        assertEquals(98.0, Podcasts.resumeAt(100.0, 300.0), 0.0)
        assertEquals(0.0, Podcasts.resumeAt(297.0, 300.0), 0.0)
        assertEquals(0.0, Podcasts.resumeAt(300.0, 300.0), 0.0)
        assertEquals(294.5, Podcasts.resumeAt(296.5, 300.0), 0.0)
        assertEquals(12.5, Podcasts.seconds(44L + 600_000), 0.0)
    }

    @Test
    fun aRowIsReadAsTheComputerListsIt() {
        val row = jsonOf("paperId" to "P-1", "title" to "Root", "authors" to "Xu", "journal" to "Cell", "year" to null,
            "sound" to mapOf("file" to "R-9", "bytes" to 480_044, "seconds" to 10.0, "at" to "2026-12-09T10:00:00Z"), "script" to null)
        val podcast = Podcast.of(row, "L-1", "根尖")!!
        assertEquals("L-1/R-9", podcast.key)
        assertEquals(null, podcast.year)
        assertEquals(null, podcast.script)
        assertEquals(10.0, podcast.seconds, 0.0)
        assertEquals(null, Podcast.of(jsonOf("paperId" to "P-1"), "L-1"))
    }

    @Test
    fun theSoundIsReadAcrossItsPartsWaitingForThoseNotCome() = runBlocking {
        withTimeout(20_000) {
            val cache = PodcastCache(folder())
            val gate = Channel<Unit>(Channel.UNLIMITED)
            val peer = Parts({ sound }, gate = gate)
            val growing = cache.open("R-1", demo = false, total = sound.size.toLong())
            val fetching = async(Dispatchers.IO) { cache.fetch(growing, "L", "P", "R-1", peer) }
            // A reader on its own thread, as the player's loader reads.
            val read = ByteArrayOutputStream()
            val firstRead = CountDownLatch(1)
            var failure: Throwable? = null
            val reader = thread {
                try {
                    growing.reader(0).use { r ->
                        val buffer = ByteArray(100_000)
                        while (true) {
                            val n = r.read(buffer, 0, buffer.size)
                            if (n < 0) break
                            read.write(buffer, 0, n)
                            firstRead.countDown()
                        }
                    }
                } catch (e: Throwable) { failure = e }
            }
            // Nothing came: the reader waits.
            assertFalse(firstRead.await(300, TimeUnit.MILLISECONDS))
            gate.send(Unit)
            // The first part came: it is read while the rest has not.
            assertTrue(firstRead.await(5, TimeUnit.SECONDS))
            Thread.sleep(200)
            assertEquals(part.toLong(), growing.held)
            assertEquals(part, read.size())
            assertFalse(growing.whole)
            gate.send(Unit)
            gate.send(Unit)
            fetching.await()
            reader.join(5_000)
            assertEquals(null, failure)
            assertArrayEquals(sound, read.toByteArray())
            assertTrue(growing.whole)
            assertEquals("R-1.wav", growing.file.name)
            // A reader from a place further on reads from there; at the end it says so.
            growing.reader(599_990).use { r -> val b = ByteArray(64); assertEquals(10, r.read(b, 0, 64)); assertEquals(-1, r.read(b, 0, 64)) }
            // Played again: kept whole, nothing asked.
            val again = cache.open("R-1", demo = false, total = sound.size.toLong())
            assertTrue(again.whole)
            cache.fetch(again, "L", "P", "R-1", peer)
            assertEquals(listOf(0L), peer.asked)
        }
    }

    @Test
    fun aReaderFurtherOnWaitsUntilTheBytesBeforeItCame() = runBlocking {
        withTimeout(20_000) {
            val cache = PodcastCache(folder())
            val gate = Channel<Unit>(Channel.UNLIMITED)
            val growing = cache.open("R-2", demo = false, total = sound.size.toLong())
            val fetching = async(Dispatchers.IO) { cache.fetch(growing, "L", "P", "R-2", Parts({ sound }, gate = gate)) }
            val got = CountDownLatch(1)
            val reader = thread { growing.reader(400_000).use { r -> val b = ByteArray(16); if (r.read(b, 0, 16) == 16 && b.contentEquals(sound.copyOfRange(400_000, 400_016))) got.countDown() } }
            gate.send(Unit)
            assertFalse(got.await(400, TimeUnit.MILLISECONDS))
            gate.send(Unit)
            assertTrue(got.await(5, TimeUnit.SECONDS))
            gate.send(Unit)
            fetching.await()
            reader.join()
        }
    }

    @Test
    fun aBrokenTransferGoesOnFromWhatWasKept() = runBlocking {
        val folder = folder()
        File(folder, "R-3.part").writeBytes(sound.copyOf(part))
        val peer = Parts({ sound })
        val cache = PodcastCache(folder)
        val growing = cache.open("R-3", demo = false, total = sound.size.toLong())
        assertEquals(part.toLong(), growing.held)
        cache.fetch(growing, "L", "P", "R-3", peer)
        assertEquals(listOf(part.toLong()), peer.asked)
        assertArrayEquals(sound, File(folder, "R-3.wav").readBytes())
        assertFalse(File(folder, "R-3.part").exists())
    }

    @Test
    fun aBreakInTheMiddleIsTakenUpWhereItStopped() = runBlocking {
        val folder = folder()
        val cache = PodcastCache(folder)
        var broken = true
        val peer = object : Peer by Parts({ sound }) {
            override fun file(library: String, paper: String, file: String, from: Long): Flow<FilePart> = flow {
                val parts = Parts({ sound }).file(library, paper, file, from)
                parts.collect { emit(it); if (broken) { broken = false; throw PeerError(PeerError.Code.AWAY) } }
            }
        }
        val growing = cache.open("R-4", demo = false, total = sound.size.toLong())
        try { cache.fetch(growing, "L", "P", "R-4", peer); fail() } catch (e: PeerError) { assertEquals(PeerError.Code.AWAY, e.code) }
        assertEquals(part.toLong(), growing.held)
        cache.fetch(growing, "L", "P", "R-4", peer)
        assertTrue(growing.whole)
        assertArrayEquals(sound, growing.file.readBytes())
    }

    @Test
    fun aWholeWhoseHashDoesNotMatchIsFetchedAgainOnce() = runBlocking {
        val folder = folder()
        val cache = PodcastCache(folder)
        // The first time a byte comes wrong; the second time it is right.
        var sent = 0
        val wrong = sound.copyOf().also { it[300_000] = (it[300_000] + 1).toByte() }
        val peer = Parts({ if (sent++ == 0) wrong else sound })
        val growing = cache.open("R-5", demo = false, total = sound.size.toLong())
        cache.fetch(growing, "L", "P", "R-5", peer)
        assertEquals(listOf(0L, 0L), peer.asked)
        assertArrayEquals(sound, File(folder, "R-5.wav").readBytes())
        // Always wrong: given up, nothing kept whole.
        val never = Parts({ wrong })
        val other = cache.open("R-6", demo = false, total = sound.size.toLong())
        try { cache.fetch(other, "L", "P", "R-6", never); fail() } catch (e: PeerError) { assertEquals(PeerError.Code.BROKEN, e.code) }
        assertFalse(File(folder, "R-6.wav").exists())
        assertEquals(0L, other.held)
    }

    @Test
    fun aReaderIsToldWhenTheTransferGaveUp() {
        val growing = PodcastCache(folder()).open("R-7", demo = false, total = 1000)
        var thrown: Throwable? = null
        val reader = thread { try { growing.reader(0).read(ByteArray(10), 0, 10) } catch (e: IOException) { thrown = e } }
        Thread.sleep(300)
        growing.failed(PeerError(PeerError.Code.NOT_FOUND))
        reader.join(5_000)
        assertTrue(thrown is IOException)
    }

    @Test
    fun theCacheKeepsUnderItsCapTheSoundsPlayedLatestAndNeverTheOneInUse() {
        val folder = folder()
        val cache = PodcastCache(folder, cap = 250)
        for ((n, name) in listOf("a", "b", "c").withIndex()) File(folder, "$name.wav").apply { writeBytes(ByteArray(100)); setLastModified(1_000_000L + n * 1000) }
        cache.trim(keep = setOf(File(folder, "a.wav")))
        assertEquals(listOf("a.wav", "c.wav"), folder.list()!!.sorted())
        cache.clear(keep = setOf(File(folder, "c.wav")))
        assertEquals(listOf("c.wav"), folder.list()!!.sorted())
    }

    @Test
    fun aComputerOfAnEarlierBuildHasNone() = runBlocking {
        val refusing = Parts({ sound })
        assertEquals(0, Podcasts.count(refusing, listOf("L-1", "L-2")))
        assertEquals(emptyList<Podcast>(), Podcasts.list(refusing, listOf("L-1" to "根尖")))
        val rows = mapOf(
            "L-1" to listOf(mapOf("paperId" to "P-1", "title" to "A", "sound" to mapOf("file" to "S-1", "bytes" to 48_044, "seconds" to 1.0, "at" to "2026-12-01T00:00:00Z"))),
            "L-2" to listOf(mapOf("paperId" to "P-2", "title" to "B", "sound" to mapOf("file" to "S-2", "bytes" to 48_044, "seconds" to 1.0, "at" to "2026-12-05T00:00:00Z"))),
        )
        val answering = Parts({ sound }, calls = { tool, args ->
            assertEquals("list_podcasts", tool)
            val mine = rows[args["library"].text].orEmpty()
            CallAnswer(jsonOf("total" to mine.size, "offset" to 0, "podcasts" to if (args["limit"].int == 0) emptyList() else mine))
        })
        assertEquals(2, Podcasts.count(answering, listOf("L-1", "L-2")))
        // One list of every library, the latest made first.
        assertEquals(listOf("P-2", "P-1"), Podcasts.list(answering, listOf("L-1" to "一", "L-2" to "二")).map { it.paper })
    }

    @Test
    fun theDemoListsReadsAndPlaysItsPodcast() = runBlocking {
        val folder = File(System.getProperty("wisp.demo"))
        val fixtures = DemoFixtures { path -> File(folder, path).takeIf { it.isFile }?.readBytes() }
        val peer = DemoPeer(fixtures, "演示电脑", pace = 0.0)
        val libraries = peer.hello().libraries.list.map { it.at("id").text to it.at("name").text }
        val demo = fixtures.demoPaper!!
        // Counted with `limit: 0`: the demo paper's library has one, the shelf one in all.
        val counted = peer.call("list_podcasts", jsonOf("library" to demo.library, "limit" to 0)).json
        assertEquals(1, counted.at("total").int)
        assertEquals(0, counted.at("podcasts").list.size)
        assertEquals(1, Podcasts.count(peer, libraries.map { it.first }))
        // Listed by library and by paper; another paper has none.
        val all = Podcasts.list(peer, libraries)
        assertEquals(listOf(demo.paper), all.map { it.paper })
        val podcast = all.single()
        assertEquals(demo.library, podcast.library)
        assertTrue(podcast.seconds in 120.0..180.0)
        assertEquals(listOf(demo.paper), Podcasts.list(peer, libraries, paper = demo.paper).map { it.paper })
        assertTrue(Podcasts.list(peer, libraries, paper = "P-none").isEmpty())
        // Read with its script, the turns in order through the sound.
        val script = Podcasts.read(peer, demo.library, demo.paper)
        assertEquals(podcast.sound, script.podcast.sound)
        assertTrue(script.turns.size > 3)
        assertTrue(script.turns.zipWithNext().all { (a, b) -> a.start <= b.start })
        assertTrue(script.turns.last().end <= podcast.seconds + 1)
        // Another paper's podcast is not found.
        try { peer.call("read_podcast", jsonOf("library" to demo.library, "paperId" to "P-none")); fail() } catch (e: PeerError) { assertEquals(PeerError.Code.NOT_FOUND, e.code) }
        // The sound is served by its title in `get_paper`'s files (a name with Chinese letters), whole and as listed.
        val parts = peer.file(demo.library, demo.paper, podcast.sound, 0).toList()
        val whole = parts.fold(ByteArrayOutputStream()) { out, p -> out.write(p.bytes); out }.toByteArray()
        assertEquals(podcast.bytes, whole.size.toLong())
        assertEquals(parts.last().sha256, sha256Hex(whole))
        assertEquals("RIFF", String(whole.copyOf(4)))
        // Taken up from the middle, it goes on from there.
        val rest = peer.file(demo.library, demo.paper, podcast.sound, 100_000).toList()
        assertEquals(100_000L, rest.first().from)
        // The random bytes are only for the hash: no fixture answers them.
        assertEquals(null, fixtures.file(randomHex()))
        Unit
    }

}
