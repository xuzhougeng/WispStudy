package com.wisp.study.remote

import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.JsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File
import kotlin.io.path.createTempDirectory

/**
 * The offline shelf: answers kept per pairing, read back, replaced by fresh ones, cleared; given when the computer
 * cannot answer; the PDFs of two computers kept apart and those kept for offline left by the cap; 留着离线看 for a paper.
 */
class OfflineShelfTest {
    private val root: File = createTempDirectory("shelf").toFile()
    private val peers = mutableListOf<RelayPeer>()

    @After
    fun tearDown() {
        peers.forEach { it.close() }
        root.deleteRecursively()
    }

    private fun test(body: suspend kotlinx.coroutines.CoroutineScope.() -> Unit) = runBlocking { withTimeout(30_000) { body() } }

    @Test
    fun anAnswerIsKeptReadBackAndReplacedByAFreshOne() {
        val shelf = OfflineShelf(root, "aaaa1111bbbb2222cccc3333dddd4444")
        assertNull(shelf.kept("list_papers", jsonOf("library" to "L-1")))
        shelf.keep("list_papers", jsonOf("library" to "L-1", "limit" to 200), jsonOf("papers" to listOf(mapOf("id" to "P-1"))))
        assertEquals("P-1", shelf.kept("list_papers", jsonOf("library" to "L-1", "limit" to 200))!!.json.at("papers").at(0).at("id").text)
        // Other arguments are another answer, another tool too.
        assertNull(shelf.kept("list_papers", jsonOf("library" to "L-1", "limit" to 50)))
        assertNull(shelf.kept("get_paper", jsonOf("library" to "L-1", "limit" to 200)))
        // The keys' order does not matter; the fresh answer takes the kept one's place.
        shelf.keep("list_papers", jsonOf("limit" to 200, "library" to "L-1"), jsonOf("papers" to listOf(mapOf("id" to "P-2"))))
        assertEquals("P-2", shelf.kept("list_papers", jsonOf("library" to "L-1", "limit" to 200))!!.json.at("papers").at(0).at("id").text)
        // Pictures are not kept.
        shelf.keep("view_page", jsonOf("paperId" to "P-1", "page" to 2), jsonOf("page" to 2))
        assertNull(shelf.kept("view_page", jsonOf("paperId" to "P-1", "page" to 2)))
    }

    @Test
    fun twoPairingsKeepTheirOwnAndOneIsForgottenAlone() {
        val home = OfflineShelf(root, "1111111111111111aaaaaaaaaaaaaaaa")
        val lab = OfflineShelf(root, "2222222222222222bbbbbbbbbbbbbbbb")
        home.keep("hello", JsonObject(emptyMap()), jsonOf("name" to "家里的 Mac"))
        lab.keep("hello", JsonObject(emptyMap()), jsonOf("name" to "实验室的 PC"))
        assertEquals("家里的 Mac", home.kept("hello", JsonObject(emptyMap()))!!.json.at("name").text)
        assertEquals("实验室的 PC", lab.kept("hello", JsonObject(emptyMap()))!!.json.at("name").text)
        assertNotEquals(home.scope, lab.scope)
        home.forget()
        assertNull(home.kept("hello", JsonObject(emptyMap())))
        assertEquals("实验室的 PC", lab.kept("hello", JsonObject(emptyMap()))!!.json.at("name").text)
        assertTrue(OfflineShelf.size(root) > 0)
        OfflineShelf.clear(root)
        assertNull(lab.kept("hello", JsonObject(emptyMap())))
        assertEquals(0L, OfflineShelf.size(root))
    }

    @Test
    fun theAnswersReadLongestAgoGoFirstAndTheKeptListStays() {
        val shelf = OfflineShelf(root, "3333333333333333cccccccccccccccc")
        KeptList(libraries = setOf("L-1")).write(shelf)
        val big = "x".repeat(4000)
        for (n in 0 until 5) shelf.keep("get_paper", jsonOf("paperId" to n), jsonOf("text" to big))
        // The first two read long ago, the list older still.
        for (n in 0 until 2) assertTrue(File(shelf.folder, nameOf(n)).setLastModified(1_000_000))
        File(shelf.folder, OfflineShelf.KEPT_NAME).setLastModified(1)
        OfflineShelf.trim(root, OfflineShelf.size(root) - 5000)
        assertNull(shelf.kept("get_paper", jsonOf("paperId" to 0)))
        assertNull(shelf.kept("get_paper", jsonOf("paperId" to 1)))
        assertNotNull(shelf.kept("get_paper", jsonOf("paperId" to 4)))
        assertEquals("the list of what was kept is never taken by the cap", setOf("L-1"), KeptList.read(shelf).libraries)
    }

    private fun nameOf(n: Int): String {
        val key = OfflineShelf.canonical(jsonOf("tool" to "get_paper", "args" to jsonOf("paperId" to n))).encoded()
        return hex(java.security.MessageDigest.getInstance("SHA-256").digest(key.toByteArray())) + ".json"
    }

    // Answering

    @Test
    fun aFreshAnswerIsKeptAndTheKeptOneGivenWhenTheRequestFailsSo() = test {
        val shelf = OfflineShelf(root, "4444444444444444dddddddddddddddd")
        val fresh = shelf.answer("get_paper", jsonOf("paperId" to "P-1"), { Presence.HERE }) { CallAnswer(jsonOf("title" to "根尖")) }
        assertEquals("根尖", fresh.json.at("title").text)
        var served = 0
        val listening = launch { shelf.served.collect { served++ } }
        delay(50)
        val kept = shelf.answer("get_paper", jsonOf("paperId" to "P-1"), { Presence.CONNECTING }) { throw PeerError(PeerError.Code.OFFLINE) }
        assertEquals("根尖", kept.json.at("title").text)
        delay(50)
        assertEquals(1, served)
        listening.cancel()
        // What the computer refused is not covered over by the kept answer.
        try {
            shelf.answer("get_paper", jsonOf("paperId" to "P-1"), { Presence.HERE }) { throw PeerError(PeerError.Code.NOT_FOUND) }
            fail()
        } catch (e: PeerError) {
            assertEquals(PeerError.Code.NOT_FOUND, e.code)
        }
        // Nothing kept: the failure is the screen's.
        try {
            shelf.answer("get_paper", jsonOf("paperId" to "P-2"), { Presence.OFFLINE }) { throw PeerError(PeerError.Code.OFFLINE) }
            fail()
        } catch (e: PeerError) {
            assertEquals(PeerError.Code.OFFLINE, e.code)
        }
    }

    @Test
    fun theKeptAnswerIsGivenOnceTheComputerIsKnownAwayWithoutWaitingForTheRequest() = test {
        val shelf = OfflineShelf(root, "5555555555555555eeeeeeeeeeeeeeee")
        shelf.keep("hello", JsonObject(emptyMap()), jsonOf("name" to "书房的 Mac"))
        val start = System.currentTimeMillis()
        val answer = shelf.answer("hello", JsonObject(emptyMap()), { Presence.AWAY }) { delay(40_000); CallAnswer(jsonOf("name" to "太晚了")) }
        assertEquals("书房的 Mac", answer.json.at("name").text)
        assertTrue(System.currentTimeMillis() - start < 5_000)
        // The computer there: its answer waited for, and kept.
        val fresh = shelf.answer("hello", JsonObject(emptyMap()), { Presence.HERE }) { delay(300); CallAnswer(jsonOf("name" to "改了名的 Mac")) }
        assertEquals("改了名的 Mac", fresh.json.at("name").text)
        assertEquals("改了名的 Mac", shelf.kept("hello", JsonObject(emptyMap()))!!.json.at("name").text)
    }

    // Through the relay

    @Test
    fun aRelayPeerGivesWhatItLastSawWhenTheRelayIsDown() = test {
        val secret = ByteArray(32) { (it * 7 + 3).toByte() }
        val relay = FakeRelay(secret) { frame ->
            val id = frame.head.at("id")
            when (frame.head.at("do").text) {
                "hello" -> listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("name" to "书房的 Mac", "libraries" to listOf(mapOf("id" to "L-1", "name" to "根尖"))))))
                "call" -> listOf(Frame(jsonOf("v" to 1, "re" to id, "ok" to mapOf("papers" to listOf(mapOf("id" to "P-1", "title" to "根尖的细胞"))))))
                else -> emptyList()
            }
        }
        val peer = RelayPeer(
            Pairing("https://relay.test/base", Base64Url.encode(secret), "Mac", 0), relay, "c".repeat(32), "Test", "0.1.0",
            Timing(answerWaitMs = 8_000, streamWaitMs = 8_000, lookEveryMs = 100, backoffFirstMs = 100), offline = root,
        ).also { peers += it }
        peer.hello()
        peer.call("list_papers", jsonOf("library" to "L-1", "limit" to 200))
        relay.down = true
        assertEquals("根尖", peer.hello().libraries.at(0).at("name").text)
        assertEquals("根尖的细胞", peer.call("list_papers", jsonOf("library" to "L-1", "limit" to 200)).json.at("papers").at(0).at("title").text)
        // Never seen: the screen is told why.
        try {
            peer.call("get_paper", jsonOf("library" to "L-1", "paperId" to "P-1"))
            fail()
        } catch (e: PeerError) {
            assertEquals(PeerError.Code.OFFLINE, e.code)
        }
        // Kept under this pairing's room, and the PDFs and podcasts named by it.
        assertTrue(File(root, relay.keys.room).isDirectory)
        assertEquals(relay.keys.room.take(12) + "-", peer.cacheScope)
    }

    // The PDFs and 留着离线看

    @Test
    fun twoComputersPdfsAreApartAndThoseKeptForOfflineStayUnderTheCap() {
        val cache = PdfCache(File(root, "pdf"))
        cache.folder.mkdirs()
        for ((scope, file) in listOf("home-" to "F-1", "lab-" to "F-1", "home-" to "F-2", "home-" to "F-3")) File(cache.folder, cache.name(file, scope) + ".pdf").writeBytes(ByteArray(1000))
        val home = cache.cached("F-1", "home-")
        val lab = cache.cached("F-1", "lab-")
        assertNotNull(home)
        assertNotNull(lab)
        assertNotEquals(home, lab)
        assertNull(cache.cached("F-2", "lab-"))
        cache.pin("F-2", "home-")
        assertTrue(cache.isPinned("F-2", "home-"))
        assertFalse(cache.isPinned("F-2", "lab-"))
        cache.trim(1000)
        assertNotNull("pinned: the cap does not take it", cache.cached("F-2", "home-"))
        assertEquals(1000L, cache.size())
        // One computer's files cleared, the other's kept.
        File(cache.folder, cache.name("F-9", "lab-") + ".pdf").writeBytes(ByteArray(10))
        cache.clear("home-")
        assertNull(cache.cached("F-2", "home-"))
        assertFalse(cache.isPinned("F-2", "home-"))
        assertNotNull(cache.cached("F-9", "lab-"))
    }

    /** A computer with one paper, its PDF and its podcast, counting what it was asked. */
    private class Desk(val pdf: ByteArray, val sound: ByteArray, val format: String = "pdf") : Peer {
        override val isDemo = false
        val asked = mutableListOf<String>()
        override suspend fun hello() = Hello.of(jsonOf("name" to "Mac"))
        override suspend fun call(tool: String, args: JsonObject): CallAnswer {
            asked += tool
            return CallAnswer(when (tool) {
                "get_paper" -> jsonOf("id" to "P-1", "files" to listOf(mapOf("id" to "R-txt", "format" to "txt"), mapOf("id" to "R-pdf", "format" to format)))
                "list_podcasts" -> jsonOf("podcasts" to listOf(mapOf("paperId" to "P-1", "title" to "根尖", "sound" to mapOf("file" to "R-wav", "bytes" to sound.size, "seconds" to 1.0), "at" to "2026-12-09")))
                else -> jsonOf()
            })
        }
        override fun file(library: String, paper: String, file: String, from: Long): Flow<FilePart> = flow {
            asked += "file $file"
            val bytes = if (file == "R-pdf") pdf else sound
            emit(FilePart(from, bytes.size - from, bytes.size.toLong(), null, true, bytes.copyOfRange(from.toInt(), bytes.size)))
        }
        override fun ask(question: Question) = Asking("", emptyFlow())
        override suspend fun stop(ask: String) {}
        override fun presence(): Flow<Presence> = emptyFlow()
        override suspend fun unpair() {}
    }

    @Test
    fun aPaperOfAnEpubKeptForOfflineHasItsWordsAndItsFile() = test {
        val desk = Desk(ByteArray(3000) { 1 }, ByteArray(5000) { 2 }, format = "epub")
        val pdfs = PdfCache(File(root, "pdf"))
        assertEquals(listOf("R-pdf", "sound:R-wav"), keepPaperOffline("L-1", "P-1", desk, pdfs, PodcastCache(File(root, "podcast"))))
        assertTrue(desk.asked.containsAll(listOf("read_book", "file R-pdf")))
        assertNotNull(pdfs.cached("R-pdf", ""))
    }

    @Test
    fun aPaperKeptForOfflineHasItsScreensPdfAndPodcastAndTheyArePinned() = test {
        val desk = Desk(ByteArray(3000) { 1 }, ByteArray(5000) { 2 })
        val pdfs = PdfCache(File(root, "pdf"), cap = 1)
        val sounds = PodcastCache(File(root, "podcast"), cap = 1)
        val pinned = keepPaperOffline("L-1", "P-1", desk, pdfs, sounds)
        assertEquals(listOf("R-pdf", "sound:R-wav"), pinned)
        assertTrue(desk.asked.containsAll(listOf("get_paper", "list_pdf_annotations", "list_note_sources", "list_podcasts", "read_podcast", "file R-pdf", "file R-wav")))
        // Under caps of a byte, both stay: they are pinned.
        assertNotNull(pdfs.cached("R-pdf", ""))
        assertTrue(sounds.kept("R-wav", ""))
        // Kept again, nothing is fetched twice.
        desk.asked.clear()
        keepPaperOffline("L-1", "P-1", desk, pdfs, sounds)
        assertFalse(desk.asked.any { it.startsWith("file") })
    }

    @Test
    fun aLibrarysPapersAreReadPageByPage() = test {
        val desk = object : Peer by Desk(ByteArray(1), ByteArray(1)) {
            val pages = mutableListOf<JsonObject>()
            override suspend fun call(tool: String, args: JsonObject): CallAnswer {
                if (tool != "list_papers") return CallAnswer(jsonOf())
                pages += args
                val from = args.at("offset").int ?: 0
                val count = if (from == 0) 200 else minOf(500, 650 - from)
                return CallAnswer(jsonOf("total" to 650, "papers" to (from until from + count).map { mapOf("id" to "P-$it") }))
            }
        }
        val ids = libraryPapersOffline("L-1", desk)
        assertEquals(650, ids.size)
        assertEquals("P-649", ids.last())
        // The first page as the library's screen asks for it, so that the screen opens offline.
        assertEquals(jsonOf("library" to "L-1", "limit" to 200), desk.pages.first())
        assertEquals(2, desk.pages.size)
    }
}
