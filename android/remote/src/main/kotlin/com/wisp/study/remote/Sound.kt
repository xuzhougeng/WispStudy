package com.wisp.study.remote

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.io.InterruptedIOException
import java.io.RandomAccessFile
import java.security.MessageDigest

/**
 * A podcast's sound as it comes from the computer: a file that grows part by part while it is played. A reader
 * ([reader]) waits for bytes that have not come yet, so playback starts with the first part and waits when it
 * catches up with what came. Parts come in order, so a place further on is waited for until the bytes before it came.
 */
class Sound internal constructor(file: File, total: Long, whole: Boolean) {
    private val lock = Object()

    /** Where the bytes are: the part file while it grows, the whole file once checked. One file, renamed. */
    @Volatile var file: File = file; private set
    /** The size of the whole, from the row and then from every part. */
    @Volatile var total: Long = total; private set
    /** The bytes here, from the start. */
    @Volatile var held: Long = if (whole) file.length() else file.length().coerceAtMost(if (total > 0) total else Long.MAX_VALUE); private set
    /** All of it came and its hash matched. */
    @Volatile var whole: Boolean = whole; private set
    /** Why the transfer stopped for good; a reader waiting then fails. Cleared when it is taken up again. */
    @Volatile var failure: PeerError? = null; private set

    /** More came: [held] bytes are here now (fewer when it began again). */
    internal fun grew(held: Long, total: Long) = synchronized(lock) {
        this.held = held
        if (total > 0) this.total = total
        lock.notifyAll()
    }

    internal fun completed(file: File) = synchronized(lock) {
        this.file = file
        this.held = file.length()
        this.total = held
        whole = true
        failure = null
        lock.notifyAll()
    }

    /** The transfer gave up: whoever waits for bytes is told. */
    fun failed(error: PeerError) = synchronized(lock) {
        failure = error
        lock.notifyAll()
    }

    /** Taken up again after [failed]: readers wait once more. */
    fun resumed() = synchronized(lock) { failure = null }

    /** A reader from byte [from] on. */
    fun reader(from: Long): Reader = Reader(from)

    /**
     * Reads the sound from a place on, waiting for what has not come. Blocking: it is read on the player's loading
     * thread, which is interrupted when the player no longer wants it.
     */
    inner class Reader internal constructor(private var position: Long) : AutoCloseable {
        private var open: RandomAccessFile? = null
        private var openOn: File? = null
        @Volatile private var closed = false

        val at: Long get() = position

        /**
         * Up to [length] bytes into [buffer] from [offset]: as many as are here, once at least one is. -1 at the end of
         * the whole. Throws when the transfer gave up, or the reader was closed or interrupted.
         */
        fun read(buffer: ByteArray, offset: Int, length: Int): Int {
            if (length == 0) return 0
            val here = await()
            if (here < 0) return -1
            val file = file
            val input = open?.takeIf { openOn == file } ?: RandomAccessFile(file, "r").also { open?.close(); open = it; openOn = file }
            input.seek(position)
            val n = input.read(buffer, offset, minOf(length.toLong(), here).toInt())
            if (n > 0) position += n
            return if (n < 0) -1 else n
        }

        /** Waits until a byte at [position] is here: how many are from it on, or -1 at the end of the whole. */
        private fun await(): Long {
            synchronized(lock) {
                while (true) {
                    if (closed) throw IOException("closed")
                    if (held > position) return held - position
                    if (whole) return -1
                    failure?.let { throw IOException(it) }
                    try { lock.wait(WAIT_MS) } catch (_: InterruptedException) { Thread.currentThread().interrupt(); throw InterruptedIOException() }
                    if (Thread.currentThread().isInterrupted) throw InterruptedIOException()
                }
            }
        }

        override fun close() {
            closed = true
            synchronized(lock) { lock.notifyAll() }
            open?.close()
            open = null
        }
    }

    companion object {
        /** How long a reader waits at a time before it looks again whether it was let go. */
        const val WAIT_MS = 250L
    }
}

/**
 * The podcasts' sounds the phone was played, in the app's cache folder under a cap, beside the PDFs: a sound played
 * again plays with no request. The least recently played goes first. A sound coming is kept as `<id>.part` and goes
 * on from its size after a break; the whole is checked against its `sha256` and kept as `<id>.wav`.
 */
class PodcastCache(val folder: File, private val cap: Long = CAP) {
    companion object {
        const val CAP = 500L * 1024 * 1024
    }

    private val locks = HashMap<String, Mutex>()

    /** A sound's name: its computer's scope ([cacheScope]) before its id, so that two paired computers keep theirs apart. */
    fun name(file: String, scope: String) = scope + file.filter { it.isLetterOrDigit() || it == '-' || it == '_' }

    private fun lockOf(name: String) = synchronized(locks) { locks.getOrPut(name) { Mutex() } }

    /** Whether the sound of [file] is kept whole. */
    fun kept(file: String, scope: String): Boolean = File(folder, name(file, scope) + ".wav").isFile

    /** The sound of [file]: whole when it is kept (touched, among the last to go), else what a break left of it. */
    fun open(file: String, scope: String, total: Long): Sound {
        folder.mkdirs()
        val base = name(file, scope)
        val done = File(folder, "$base.wav")
        if (done.isFile) {
            done.setLastModified(System.currentTimeMillis())
            return Sound(done, done.length(), whole = true)
        }
        val part = File(folder, "$base.part")
        // More than the whole: the file changed on the computer; begun again.
        if (total > 0 && part.length() > total) part.delete()
        if (!part.exists()) part.createNewFile()
        return Sound(part, total, whole = false)
    }

    /**
     * Takes the rest of [sound] from the computer in parts, in order. The whole is checked against the hash the parts
     * carry; when it does not match it is thrown away and fetched once more. A break leaves what came, to go on from.
     */
    suspend fun fetch(sound: Sound, library: String, paper: String, file: String, peer: Peer) {
        val base = name(file, peer.cacheScope)
        lockOf(base).withLock {
            if (sound.whole) return
            withContext(Dispatchers.IO) {
                var again = true
                while (true) {
                    val part = sound.file
                    var hash: String? = null
                    RandomAccessFile(part, "rw").use { out ->
                        var held = out.length()
                        sound.grew(held, 0)
                        peer.file(library, paper, file, held).collect { piece ->
                            if (piece.from != held) {
                                // The computer started elsewhere (the file changed there): the part is begun again.
                                if (piece.from != 0L) throw PeerError(PeerError.Code.BROKEN)
                                out.setLength(0)
                                held = 0
                                sound.grew(0, piece.total)
                            }
                            out.seek(held)
                            out.write(piece.bytes)
                            held += piece.bytes.size
                            piece.sha256?.let { hash = it }
                            sound.grew(held, piece.total)
                        }
                    }
                    val expected = hash
                    if (expected != null && sha256Of(part) != expected.lowercase()) {
                        // Thrown away and fetched again from its start; readers wait for the bytes again.
                        RandomAccessFile(part, "rw").use { it.setLength(0) }
                        sound.grew(0, 0)
                        if (!again) throw PeerError(PeerError.Code.BROKEN)
                        again = false
                        continue
                    }
                    val done = File(folder, "$base.wav")
                    done.delete()
                    // Renamed, not copied: a reader with the part open goes on reading the same file.
                    if (!part.renameTo(done)) throw PeerError(PeerError.Code.BROKEN)
                    sound.completed(done)
                    trim(keep = setOf(done))
                    break
                }
            }
        }
    }

    /** The bytes the cache holds. */
    fun size(): Long = files().sumOf { it.length() }

    /** Everything but [keep] (the sound playing now) goes, or only the sounds of one computer ([scope]); with their pins. */
    fun clear(keep: Set<File> = emptySet(), scope: String? = null) {
        files().filter { it !in keep && (scope == null || it.name.startsWith(scope)) }.forEach { it.delete() }
        pinned = if (scope == null) emptySet() else pinned.filterNot { it.startsWith(scope) }.toSet()
    }

    /** Takes the sounds played longest ago until the cache is under its cap; never [keep] nor the pinned. */
    fun trim(cap: Long = this.cap, keep: Set<File> = emptySet()) {
        val pins = pinned
        val files = files().filter { it !in keep && it.nameWithoutExtension !in pins }.sortedByDescending { it.lastModified() }.toMutableList()
        var total = size()
        while (total > cap && files.isNotEmpty()) {
            val oldest = files.removeAt(files.size - 1)
            total -= oldest.length()
            oldest.delete()
        }
    }


    /** The names of the files kept for reading offline (留着离线看), in `pinned.txt` beside them: the cap takes none of them. */
    var pinned: Set<String>
        get() = synchronized(locks) { File(folder, "pinned.txt").takeIf { it.isFile }?.readLines()?.filter { it.isNotBlank() }?.toSet() ?: emptySet() }
        set(value) {
            synchronized(locks) {
                val file = File(folder, "pinned.txt")
                if (value.isEmpty()) file.delete() else { folder.mkdirs(); file.writeText(value.sorted().joinToString("\n")) }
            }
        }

    fun pin(file: String, scope: String) { synchronized(locks) { pinned = pinned + name(file, scope) } }

    fun unpin(file: String, scope: String) { synchronized(locks) { pinned = pinned - name(file, scope) } }

    fun isPinned(file: String, scope: String): Boolean = name(file, scope) in pinned

    private fun files(): List<File> = folder.listFiles()?.filter { it.isFile && it.extension != "txt" }.orEmpty()
}

internal fun sha256Of(file: File): String {
    val digest = MessageDigest.getInstance("SHA-256")
    file.inputStream().use { input ->
        val buffer = ByteArray(64 * 1024)
        while (true) {
            val n = input.read(buffer)
            if (n < 0) break
            digest.update(buffer, 0, n)
        }
    }
    return hex(digest.digest())
}

/** Errors a transfer is not tried again after: the file is not there, or the pairing is gone. */
fun PeerError.final(): Boolean = code == PeerError.Code.NOT_FOUND || code == PeerError.Code.REFUSED || code == PeerError.Code.UNPAIRED ||
    code == PeerError.Code.APP_TOO_OLD || code == PeerError.Code.NOT_IN_DEMO
