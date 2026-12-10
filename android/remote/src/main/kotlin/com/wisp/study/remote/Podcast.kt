package com.wisp.study.remote

import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.serialization.json.JsonElement

/**
 * A paper's podcast as `list_podcasts` lists it: two hosts talk the paper over, kept on the computer as two attachments
 * of the paper, the sound (a WAV of 16-bit mono PCM at 24 000 Hz behind a 44-byte header) and its script.
 */
data class Podcast(
    val library: String,
    /** The library's name, for a list of every library's podcasts. */
    val libraryName: String,
    val paper: String,
    val title: String,
    val authors: String,
    val journal: String,
    val year: Int?,
    /** The sound's attachment id, fetched with `file`. */
    val sound: String,
    val bytes: Long,
    val seconds: Double,
    /** When it was made. */
    val at: String,
    /** The script's attachment id, or null when it has none. */
    val script: String?,
) {
    /** What the phone keeps it by (where it was left): its library and its sound. */
    val key: String get() = "$library/$sound"

    companion object {
        /** A row of `list_podcasts` (or `read_podcast`), null without a paper or a sound. */
        fun of(row: JsonElement, library: String, libraryName: String = ""): Podcast? {
            val paper = row.at("paperId").str?.takeIf { it.isNotEmpty() } ?: return null
            val sound = row.at("sound")
            val file = sound.at("file").str?.takeIf { it.isNotEmpty() } ?: return null
            val bytes = sound.at("bytes").long ?: 0
            return Podcast(
                library, libraryName, paper, row.at("title").text, row.at("authors").text, row.at("journal").text, row.at("year").int,
                file, bytes, sound.at("seconds").double ?: Podcasts.seconds(bytes), sound.at("at").text, row.at("script").str,
            )
        }
    }
}

/** A turn of the script: who says it (0 小星, 1 阿潮), the words, and about when it is heard (estimated from its length). */
data class Turn(val host: Int, val name: String, val text: String, val start: Double, val end: Double) {
    companion object {
        fun of(turn: JsonElement) = Turn(turn.at("host").int ?: 0, turn.at("name").text, turn.at("text").text, turn.at("start").double ?: 0.0, turn.at("end").double ?: 0.0)
    }
}

/** A podcast with its script, as `read_podcast` gives it. */
class Script(val podcast: Podcast, val turns: List<Turn>)

object Podcasts {
    /** The WAV header the desktop writes before the samples. */
    const val HEADER = 44L
    /** 24 000 samples a second of two bytes each. */
    const val BYTES_A_SECOND = 48_000.0
    /** Taken up again, a podcast goes back this far, so the sentence broken off is heard whole (`playback::resume_at`). */
    const val AGAIN = 2.0
    /** Left this near its end, it was heard: taken up again, it starts over. */
    const val NEAR_END = 3.0

    fun seconds(bytes: Long): Double = maxOf(0L, bytes - HEADER) / BYTES_A_SECOND

    /** The second of the sound the bytes held so far reach. */
    fun heardUpTo(held: Long): Double = seconds(held)

    /** The turn heard at [seconds]: the last that began by then; -1 before the first, or with none. */
    fun turnAt(turns: List<Turn>, seconds: Double): Int {
        var found = -1
        for ((index, turn) in turns.withIndex()) {
            if (turn.start <= seconds) found = index else break
        }
        return found
    }

    /** Where a podcast of [total] seconds goes on from when it was left at [left] (null: never heard), as the desktop takes it up again. */
    fun resumeAt(left: Double?, total: Double): Double {
        if (left == null || left + NEAR_END >= total) return 0.0
        return maxOf(0.0, left - AGAIN)
    }

    /**
     * How many podcasts each of [libraries] has, asked of all at once. A computer of an earlier build refuses the tool:
     * none there. A library that fails otherwise counts none.
     */
    suspend fun count(peer: Peer, libraries: List<String>): Int = coroutineScope {
        libraries.map { library ->
            async { runCatching { peer.call("list_podcasts", jsonOf("library" to library, "limit" to 0)).json.at("total").int ?: 0 }.getOrDefault(0) }
        }.awaitAll().sum()
    }

    /**
     * The podcasts of [libraries] (id to name), of one paper when [paper] is given, the latest made first. A library
     * that fails is left out unless every one did; refused (an earlier build) is none, quietly.
     */
    suspend fun list(peer: Peer, libraries: List<Pair<String, String>>, paper: String? = null, limit: Int = 500): List<Podcast> = coroutineScope {
        val asked = libraries.map { (library, name) ->
            async {
                runCatching {
                    val args = buildList {
                        add("library" to library)
                        add("limit" to limit)
                        if (paper != null) add("paperId" to paper)
                    }
                    try {
                        peer.call("list_podcasts", jsonOf(*args.toTypedArray())).json.at("podcasts").list.mapNotNull { Podcast.of(it, library, name) }
                    } catch (e: PeerError) {
                        if (e.code == PeerError.Code.REFUSED) emptyList() else throw e
                    }
                }
            }
        }.awaitAll()
        val found = asked.mapNotNull { it.getOrNull() }
        if (found.isEmpty()) asked.firstNotNullOfOrNull { it.exceptionOrNull() }?.let { throw it }
        found.flatten().sortedByDescending { it.at }
    }

    /** A paper's podcast and its script. */
    suspend fun read(peer: Peer, library: String, paper: String, libraryName: String = ""): Script {
        val answer = peer.call("read_podcast", jsonOf("library" to library, "paperId" to paper)).json
        val podcast = Podcast.of(answer, library, libraryName) ?: throw PeerError(PeerError.Code.BROKEN)
        return Script(podcast, answer.at("turns").list.map(Turn::of))
    }
}
