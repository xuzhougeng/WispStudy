package com.wisp.study.remote

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.io.RandomAccessFile
import java.security.MessageDigest

/**
 * The PDFs the phone was shown, kept in the app's cache folder under a size cap: what it holds the system may take,
 * and the app fetches again. A file being fetched is kept as `<id>.part` and goes on from its size.
 */
class PdfCache(val folder: File, private val cap: Long = CAP) {
    companion object {
        /** The most the cache keeps; the files read longest ago go first. */
        const val CAP = 300L * 1024 * 1024
    }

    private val locks = HashMap<String, Mutex>()

    private fun name(file: String, demo: Boolean) = (if (demo) "demo-" else "") + file.filter { it.isLetterOrDigit() || it == '-' || it == '_' }

    private fun lockOf(name: String) = synchronized(locks) { locks.getOrPut(name) { Mutex() } }

    /** The file when it is kept whole; touched, so that it is among the last to go. */
    fun cached(file: String, demo: Boolean): File? {
        val done = File(folder, name(file, demo) + ".pdf")
        if (!done.isFile) return null
        done.setLastModified(System.currentTimeMillis())
        return done
    }

    /**
     * Fetches a file from the computer in parts, reporting the bytes held of the total, and checks the hash of the
     * whole when the computer gave one. A break leaves the part file to go on from.
     */
    suspend fun fetch(file: String, library: String, paper: String, peer: Peer, progress: (held: Long, total: Long) -> Unit): File {
        val base = name(file, peer.isDemo)
        return lockOf(base).withLock {
            cached(file, peer.isDemo) ?: withContext(Dispatchers.IO) {
                folder.mkdirs()
                val part = File(folder, "$base.part")
                val done = File(folder, "$base.pdf")
                var hash: String? = null
                RandomAccessFile(part, "rw").use { out ->
                    var held = out.length()
                    out.seek(held)
                    peer.file(library, paper, file, held).collect { piece ->
                        if (piece.from != held) {
                            // The computer started elsewhere (the file changed there): the part is begun again.
                            if (piece.from != 0L) throw PeerError(PeerError.Code.BROKEN)
                            out.setLength(0)
                            out.seek(0)
                            held = 0
                        }
                        out.write(piece.bytes)
                        held += piece.bytes.size
                        piece.sha256?.let { hash = it }
                        progress(held, piece.total)
                    }
                    out.fd.sync()
                }
                hash?.let { expected ->
                    if (sha256Of(part) != expected.lowercase()) {
                        part.delete()
                        throw PeerError(PeerError.Code.BROKEN)
                    }
                }
                done.delete()
                if (!part.renameTo(done)) throw PeerError(PeerError.Code.BROKEN)
                trim()
                done
            }
        }
    }

    /** The bytes the cache holds. */
    fun size(): Long = files().sumOf { it.length() }

    fun clear() { files().forEach { it.delete() } }

    /** Takes the files read longest ago until the cache is under its cap. */
    fun trim(cap: Long = this.cap) {
        val files = files().sortedByDescending { it.lastModified() }.toMutableList()
        var total = files.sumOf { it.length() }
        while (total > cap && files.isNotEmpty()) {
            val oldest = files.removeAt(files.size - 1)
            total -= oldest.length()
            oldest.delete()
        }
    }

    private fun files(): List<File> = folder.listFiles()?.filter { it.isFile }.orEmpty()

    private fun sha256Of(file: File): String {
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
}
