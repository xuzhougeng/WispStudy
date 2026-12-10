package com.wisp.study.android

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.wisp.study.remote.Peer
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.PodcastEvent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * 生成播客 asked from the phone: each paper's podcast being made on the computer, by library and paper, with the
 * coroutine that reads its events. Held by the app, not a screen, so that it goes on while the paper is left and
 * opened again, and when the panes change (a phone folded or unfolded). Nothing here stops the making on the computer:
 * there is no stop; leaving only stops reading.
 */
class Makings(private val scope: CoroutineScope) {
    /** One paper's podcast as the phone follows it. */
    class Making(val library: String, val paper: String) {
        sealed class State {
            /** Asked; nothing spoken yet. */
            data object Starting : State()
            /** So many turns written and spoken, so many seconds of sound. */
            data class Speaking(val turns: Int, val seconds: Double) : State()
            /** Made, and kept as the paper's attachments on the computer. */
            data class Done(val seconds: Double) : State()
            data class Failed(val error: PeerError) : State()
        }

        var state by mutableStateOf<State>(State.Starting)
            internal set
        internal var job: Job? = null
        /** When it ended (done or failed), in ms; 0 while it runs. */
        @Volatile var endedAtMs = 0L
            internal set

        val running: Boolean get() = state is State.Starting || state is State.Speaking

        /** Whether asking again may come to something: a failure on the way, not a refusal or a paper gone. */
        val mayPass: Boolean get() = (state as? State.Failed)?.error?.let(::mayPass) ?: false
    }

    private val all = mutableStateMapOf<String, Making>()

    private fun key(library: String, paper: String) = "$library/$paper"

    operator fun get(library: String, paper: String): Making? = all[key(library, paper)]

    /**
     * Asks [peer] for the paper's podcast and follows it. One already being followed is given back as it is; one that
     * ended is asked anew (the computer joins a request to a making already under way: `started` with `again`).
     */
    fun start(peer: Peer, library: String, paper: String): Making {
        all[key(library, paper)]?.takeIf { it.running }?.let { return it }
        val making = Making(library, paper)
        all[key(library, paper)] = making
        making.job = scope.launch {
            try {
                peer.podcast(library, paper).collect { event ->
                    when (event) {
                        is PodcastEvent.Started -> {}
                        is PodcastEvent.Progress -> making.state = Making.State.Speaking(event.turns, event.seconds)
                        is PodcastEvent.Done -> { making.endedAtMs = System.currentTimeMillis(); making.state = Making.State.Done(event.seconds) }
                        is PodcastEvent.Failed -> { making.endedAtMs = System.currentTimeMillis(); making.state = Making.State.Failed(event.error) }
                    }
                }
                // The events ended without a last word (they always have one): taken as the computer gone quiet.
                if (making.running) { making.endedAtMs = System.currentTimeMillis(); making.state = Making.State.Failed(PeerError(PeerError.Code.AWAY)) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                making.endedAtMs = System.currentTimeMillis()
                making.state = Making.State.Failed(e as? PeerError ?: PeerError(PeerError.Code.FAILED, e.message))
            }
        }
        return making
    }

    /** Forgets what ended for a paper, so that its screen offers 生成播客 again. */
    fun forget(library: String, paper: String) {
        val key = key(library, paper)
        if (all[key]?.running == false) all.remove(key)
    }

    /**
     * Whether the paper's podcast is followed on the phone now or ended a moment ago: the computer's notice of its end
     * is then not shown while that paper is on screen, which says it itself.
     */
    fun watched(library: String, paper: String, nowMs: Long = System.currentTimeMillis()): Boolean {
        val making = all[key(library, paper)] ?: return false
        return making.running || nowMs - making.endedAtMs < NOTICE_WITHIN_MS
    }

    /** The computer is left (unpaired, the demo ended): nothing of it is followed any more. */
    fun stopAll() {
        all.values.forEach { it.job?.cancel() }
        all.clear()
    }

    companion object {
        /** How long after its end a making still speaks for itself on its paper's screen. */
        const val NOTICE_WITHIN_MS = 120_000L

        /** A failure that may pass when asked again: the computer away or busy, the relay out of reach, a model or speech service that failed. */
        fun mayPass(error: PeerError): Boolean = when (error.code) {
            PeerError.Code.AWAY, PeerError.Code.OFFLINE, PeerError.Code.BUSY, PeerError.Code.FAILED, PeerError.Code.NOT_TAKEN, PeerError.Code.BROKEN -> true
            else -> false
        }
    }
}
