package com.wisp.study.android

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.wisp.study.remote.KeptList
import com.wisp.study.remote.PdfCache
import com.wisp.study.remote.Peer
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.PodcastCache
import com.wisp.study.remote.keepPaperOffline
import com.wisp.study.remote.libraryPapersOffline
import com.wisp.study.remote.offlineShelf
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * 留着离线看: a paper's or a library's records, PDFs and podcasts fetched ahead of time while the phone is on Wi‑Fi, so
 * that they open when the computer cannot be reached. The PDFs and sounds are pinned in their caches (the caps take
 * none of them); what was kept is written beside the pairing's shelf ([KeptList]), so that it can be let go of. One run
 * at a time; it stops when the Wi‑Fi goes, and what it fetched stays. docs/dev/mobile.md, "The offline shelf".
 */
class Keeping(private val context: Context, private val scope: CoroutineScope, private val pdfs: PdfCache, private val sounds: PodcastCache) {
    sealed class State {
        data object Idle : State()
        /** Papers done of all ([of] 0 while the library's list is read). */
        data class Going(val done: Int, val of: Int) : State()
        data class Finished(val count: Int) : State()
        /** Not on Wi‑Fi: nothing fetched. */
        data object NeedsWifi : State()
        /** Stopped part of the way: the Wi‑Fi went (null), or why not. */
        data class Stopped(val error: PeerError?) : State()
    }

    var state by mutableStateOf<State>(State.Idle); private set
    /** Bumped when what is kept changes, for the rows that say 留着 or 不再留着. */
    var changes by mutableIntStateOf(0); private set
    private var job: Job? = null
    private var clearing: Job? = null

    private class WifiGone : Exception()

    /** Whether the phone is on Wi‑Fi or Ethernet now. */
    fun onWifi(): Boolean {
        val connectivity = context.getSystemService(ConnectivityManager::class.java) ?: return false
        val capabilities = connectivity.getNetworkCapabilities(connectivity.activeNetwork) ?: return false
        return capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
    }

    fun isKept(peer: Peer, library: String, paper: String?): Boolean {
        @Suppress("UNUSED_VARIABLE") val read = changes
        val shelf = peer.offlineShelf ?: return false
        return KeptList.read(shelf).has(library, paper)
    }

    /** Lets a paper or a library go: its files unpinned, so that the caps may take them again; nothing is deleted. */
    fun letGo(peer: Peer, library: String, paper: String?) {
        val shelf = peer.offlineShelf ?: return
        val list = KeptList.read(shelf)
        val papers = if (paper != null) listOf(KeptList.paper(library, paper)) else list.papersOf(library)
        for (key in papers) for (file in list.files[key].orEmpty()) {
            if (file.startsWith("sound:")) sounds.unpin(file.removePrefix("sound:"), shelf.scope) else pdfs.unpin(file, shelf.scope)
        }
        KeptList(if (paper == null) list.libraries - library else list.libraries, list.files - papers.toSet()).write(shelf)
        changes++
    }

    /** A paper ([paper]) or a whole library (null): its list, and each paper's record, marks, conversations, PDF and podcast. */
    fun keep(peer: Peer, library: String, paper: String?) {
        val shelf = peer.offlineShelf ?: return
        job?.cancel()
        clearing?.cancel()
        if (!onWifi()) { settle(State.NeedsWifi); return }
        state = State.Going(0, 0)
        job = scope.launch {
            try {
                val ids = if (paper != null) listOf(paper) else libraryPapersOffline(library, peer)
                if (paper == null) withContext(Dispatchers.IO) { KeptList.read(shelf).let { it.copy(libraries = it.libraries + library) }.write(shelf) }
                for ((index, id) in ids.withIndex()) {
                    if (!onWifi()) throw WifiGone()
                    state = State.Going(index, ids.size)
                    val files = withContext(Dispatchers.IO) { keepPaperOffline(library, id, peer, pdfs, sounds) }
                    withContext(Dispatchers.IO) { KeptList.read(shelf).let { it.copy(files = it.files + (KeptList.paper(library, id) to files)) }.write(shelf) }
                    changes++
                }
                settle(State.Finished(ids.size))
            } catch (e: CancellationException) {
                throw e
            } catch (_: WifiGone) {
                settle(State.Stopped(null))
            } catch (e: PeerError) {
                settle(State.Stopped(e))
            } catch (e: Exception) {
                settle(State.Stopped(PeerError(PeerError.Code.FAILED, e.message)))
            } finally {
                changes++
            }
        }
    }

    fun stop() {
        job?.cancel()
        job = null
        state = State.Idle
    }

    /** Said for a moment, then the line goes. */
    private fun settle(now: State) {
        state = now
        clearing?.cancel()
        clearing = scope.launch {
            delay(4_000)
            if (state == now) state = State.Idle
        }
    }
}
