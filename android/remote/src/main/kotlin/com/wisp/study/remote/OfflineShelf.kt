package com.wisp.study.remote

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.selects.select
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.io.File
import java.security.MessageDigest

/**
 * What the phone last saw of one paired computer: the answers of `hello` and of the reading tools, kept in the app's
 * own files under the pairing's room (`offline/<room>/`), one file an answer. When the computer cannot be reached, a
 * screen is given what was kept instead of an empty page; a fresh answer takes the kept one's place. It is only a
 * cache: nothing is written to the computer from it, and the computer stays what is true.
 * docs/dev/mobile.md, "The offline shelf".
 */
class OfflineShelf(val root: File, val room: String) {
    companion object {
        /** The most the kept answers of all pairings take; the ones read longest ago go first. */
        const val CAP = 50L * 1024 * 1024

        /** The file beside the kept answers that says what 留着离线看 kept ([KeptList]); the cap never takes it. */
        const val KEPT_NAME = "kept.json"

        /** How long a request may still answer once the computer is known not to be there, before the kept one is given. */
        const val GRACE_MS = 1_500L

        /** The answers kept: everything a reading tool answers but the pictures, which are large and seen again only where they were. */
        fun keeps(tool: String) = tool != "view_page" && tool != "view_figure"

        fun scope(room: String) = room.take(12) + "-"

        /** The bytes every pairing's kept answers take under [root]. */
        fun size(root: File): Long = files(root).sumOf { it.length() }

        /** Forgets every pairing's kept answers (设置 › 清除缓存). */
        fun clear(root: File) { root.deleteRecursively() }

        /** Takes the answers read longest ago until all of them are under [cap]; never the list of what was kept. */
        fun trim(root: File, cap: Long = CAP) {
            val all = files(root)
            var total = all.sumOf { it.length() }
            val files = all.filter { it.name != KEPT_NAME }.sortedByDescending { it.lastModified() }.toMutableList()
            while (total > cap && files.isNotEmpty()) {
                val oldest = files.removeAt(files.size - 1)
                total -= oldest.length()
                oldest.delete()
            }
        }

        private fun files(root: File): List<File> = root.walkTopDown().filter { it.isFile }.toList()

        /** A JSON value with every object's keys sorted, so that the same arguments are the same key in any order. */
        fun canonical(value: JsonElement): JsonElement = when (value) {
            is JsonObject -> JsonObject(value.entries.sortedBy { it.key }.associateTo(LinkedHashMap()) { it.key to canonical(it.value) })
            is JsonArray -> JsonArray(value.map(::canonical))
            else -> value
        }
    }

    val folder = File(root, room)

    /** What the PDF and podcast caches put before a file's name, so that two computers' files are kept apart. */
    val scope: String get() = scope(room)

    /** Told each time a screen was given a kept answer. */
    val served: SharedFlow<Unit> get() = servedFlow
    private val servedFlow = MutableSharedFlow<Unit>(extraBufferCapacity = 8)

    private val lock = Any()
    private var writes = 0

    /** An answer kept, and when it was answered. */
    class Kept(val json: JsonElement, val atMs: Long)

    private fun file(tool: String, args: JsonObject): File {
        val key = canonical(jsonOf("tool" to tool, "args" to args)).encoded()
        return File(folder, hex(MessageDigest.getInstance("SHA-256").digest(key.toByteArray())) + ".json")
    }

    /** Keeps a fresh answer, in the place of the one kept before. */
    fun keep(tool: String, args: JsonObject, json: JsonElement) {
        if (!keeps(tool)) return
        val record = jsonOf("tool" to tool, "at" to System.currentTimeMillis(), "ok" to json).encoded()
        val trimming = synchronized(lock) {
            folder.mkdirs()
            val target = file(tool, args)
            val temporary = File(folder, target.name + ".tmp")
            try {
                temporary.writeText(record)
                if (!temporary.renameTo(target)) { target.delete(); temporary.renameTo(target) }
            } catch (_: Exception) {
                temporary.delete()
            }
            writes += 1
            writes % 100 == 1
        }
        if (trimming) trim(root)
    }

    /** The answer kept for this tool and these arguments, touched so that it is among the last to go. */
    fun kept(tool: String, args: JsonObject): Kept? = synchronized(lock) {
        val file = file(tool, args)
        if (!file.isFile) return null
        val record = try { parseJson(file.readBytes()) } catch (_: Exception) { null } ?: return null
        if (record.at("tool").text != tool) return null
        file.setLastModified(System.currentTimeMillis())
        Kept(record.at("ok"), record.at("at").long ?: 0)
    }

    /** Forgets everything kept of this pairing (unpaired: the computer is gone for this phone). */
    fun forget() { synchronized(lock) { folder.deleteRecursively() } }

    /**
     * An answer for a screen: the computer's when it comes, and kept; the kept one when there is one and the computer
     * cannot answer: it is away or the relay out of reach ([presence], as the peer knows it now, settles that before
     * the request's own wait runs out), or the request failed so. Any other failure is the screen's to show.
     */
    suspend fun answer(tool: String, args: JsonObject, presence: () -> Presence, live: suspend () -> CallAnswer): CallAnswer {
        val kept = if (keeps(tool)) withContext(Dispatchers.IO) { kept(tool, args) } else null
        if (kept == null) return live().also { if (it.image == null) withContext(Dispatchers.IO) { keep(tool, args, it.json) } }
        val fresh: CallAnswer? = coroutineScope {
            val request = async {
                try { live() } catch (e: PeerError) {
                    if (e.code == PeerError.Code.AWAY || e.code == PeerError.Code.OFFLINE) null else throw e
                }
            }
            val watch = async<CallAnswer?> {
                while (true) {
                    val now = presence()
                    if (now == Presence.AWAY || now == Presence.OFFLINE) { delay(GRACE_MS); break }
                    delay(250)
                }
                null
            }
            try {
                select { request.onAwait { it }; watch.onAwait { it } }
            } finally {
                request.cancel()
                watch.cancel()
            }
        }
        if (fresh != null) {
            if (fresh.image == null) withContext(Dispatchers.IO) { keep(tool, args, fresh.json) }
            return fresh
        }
        servedFlow.tryEmit(Unit)
        return CallAnswer(kept.json)
    }
}

/** What 留着离线看 kept of one pairing: the libraries, and for each paper (`library/paper`) the files pinned for it. */
data class KeptList(val libraries: Set<String> = emptySet(), val files: Map<String, List<String>> = emptyMap()) {
    companion object {
        fun paper(library: String, paper: String) = "$library/$paper"

        fun read(shelf: OfflineShelf): KeptList {
            val json = try { File(shelf.folder, OfflineShelf.KEPT_NAME).takeIf { it.isFile }?.let { parseJson(it.readBytes()) } } catch (_: Exception) { null } ?: return KeptList()
            return KeptList(json.at("libraries").list.map { it.text }.toSet(), json.at("papers").fields.mapValues { (_, v) -> v.list.map { it.text } })
        }
    }

    fun has(library: String, paper: String?): Boolean = if (paper == null) library in libraries else paper(library, paper) in files

    fun papersOf(library: String): List<String> = files.keys.filter { it.startsWith("$library/") }

    fun write(shelf: OfflineShelf) {
        shelf.folder.mkdirs()
        val json = jsonOf("libraries" to libraries.sorted(), "papers" to JsonObject(files.mapValues { (_, v) -> JsonArray(v.map(::JsonPrimitive)) }))
        File(shelf.folder, OfflineShelf.KEPT_NAME).writeText(json.encoded())
    }
}

/** What the PDF and podcast caches put before a file's name: the demo's own, or the pairing's, so that a second computer keeps files of its own. */
val Peer.cacheScope: String get() = when {
    isDemo -> "demo-"
    this is RelayPeer -> shelf.scope
    else -> ""
}

/** The shelf of what this computer answered, kept on the phone; none for the demo. */
val Peer.offlineShelf: OfflineShelf? get() = (this as? RelayPeer)?.shelf

/**
 * 留着离线看 for one paper: what its screen asks (so that it opens offline), its main text (a PDF or an EPUB) and its podcast's sound and script,
 * fetched into their caches and pinned there. Gives the names pinned, the sound's as `sound:<id>`.
 */
suspend fun keepPaperOffline(library: String, paper: String, peer: Peer, pdfs: PdfCache, sounds: PodcastCache): List<String> {
    val record = peer.call("get_paper", jsonOf("library" to library, "paperId" to paper)).json
    for ((tool, args) in listOf(
        "list_pdf_annotations" to jsonOf("library" to library, "paperId" to paper, "limit" to 200),
        "list_note_sources" to jsonOf("library" to library, "paperId" to paper),
    )) {
        try { peer.call(tool, args) } catch (e: CancellationException) { throw e } catch (_: Exception) {}
    }
    val scope = peer.cacheScope
    val pinned = mutableListOf<String>()
    mainFile(record)?.let { main ->
        val file = main.at("id").text
        // An EPUB's words are an answer of the computer's, kept with the others; its file holds the pictures.
        if (main.isEpub) try { peer.call("read_book", jsonOf("library" to library, "paperId" to paper, "resourceId" to file)) } catch (e: CancellationException) { throw e } catch (_: Exception) {}
        pdfs.pin(file, scope)
        pinned += file
        pdfs.fetch(file, library, paper, peer) { _, _ -> }
    }
    val podcasts = try { Podcasts.list(peer, listOf(library to ""), paper = paper, limit = 1) } catch (e: CancellationException) { throw e } catch (_: Exception) { emptyList() }
    podcasts.firstOrNull()?.let { podcast ->
        // Its script, as the player asks for it.
        try { Podcasts.read(peer, podcast.library, podcast.paper) } catch (e: CancellationException) { throw e } catch (_: Exception) {}
        sounds.pin(podcast.sound, scope)
        pinned += "sound:" + podcast.sound
        if (!sounds.kept(podcast.sound, scope)) sounds.fetch(sounds.open(podcast.sound, scope, podcast.bytes), podcast.library, podcast.paper, podcast.sound, peer)
    }
    return pinned
}

/** The papers of a library for 留着离线看: the first page as the library's screen asks for it (so that it opens offline), then the rest. */
suspend fun libraryPapersOffline(library: String, peer: Peer): List<String> {
    val first = peer.call("list_papers", jsonOf("library" to library, "limit" to 200)).json
    val ids = first.at("papers").list.map { it.at("id").text }.toMutableList()
    val total = first.at("total").int ?: ids.size
    while (ids.size < total) {
        val page = peer.call("list_papers", jsonOf("library" to library, "limit" to 500, "offset" to ids.size)).json.at("papers").list
        if (page.isEmpty()) break
        ids += page.map { it.at("id").text }
    }
    try { peer.call("list_podcasts", jsonOf("library" to library, "limit" to 0)) } catch (e: CancellationException) { throw e } catch (_: Exception) {}
    return ids.filter { it.isNotEmpty() }
}
