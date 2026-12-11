package com.wisp.study.remote

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement

/**
 * 筛选 on the phone (docs/dev/mobile.md, "筛选 on the phone"), the iPhone's `Screening`: the computer's queue
 * (`screening_queue`), one paper at a time. A decision shows the next paper at once and goes to the computer behind
 * it, in order; one that does not arrive brings its paper back, with every later one, and the reason. The decisions of
 * a visit are one write of 筛选记录 on the computer, so 撤销 takes the last back, here or in the window.
 *
 * Driven from one thread (the screen's, and [scope] runs there): its state is read and changed without locks.
 * [scope] outlives the screen, so decisions made just before leaving still go.
 */
class Screening(val library: String, private val peer: Peer, private val scope: CoroutineScope) {
    /** A decision made here: the paper as it was shown, and what it became. */
    data class Decided(val paper: JsonElement, val status: String) {
        val id: String get() = paper.at("id").text
    }

    data class State(
        /** The first page of the queue (of the part chosen) is on its way. */
        val loading: Boolean = true,
        /** Why that page did not come. */
        val error: PeerError? = null,
        /** The screening goal, else the library's topic. */
        val goal: String = "",
        /** The papers still to decide that the phone holds, the one on show first. */
        val queue: List<JsonElement> = emptyList(),
        /** How many papers wait on the computer, this visit's unsent decisions taken off. */
        val total: Int = 0,
        /** The parts of the queue (`screening::group`) with their counts, as the computer last said them. */
        val counts: Map<String, Int> = emptyMap(),
        /** The part shown; empty for all. */
        val group: String = "",
        /** What this visit decided, the last last: what 撤销 takes back and the end sums up. */
        val decided: List<Decided> = emptyList(),
        /** Why the last decision (or its taking back) did not arrive, shown over the card until the next one. */
        val failure: PeerError? = null,
        /** Taken back, the paper had been decided otherwise on the computer since: it stays as it is now. */
        val changedSince: Boolean = false,
        /** A decision or its taking back is on its way: 撤销 waits for it. */
        val sending: Boolean = false,
        /** The computer may hold papers of the part shown that the phone does not yet: an empty queue waits for them. */
        val more: Boolean = true,
    ) {
        val current: JsonElement? get() = queue.firstOrNull()
        /** Nothing left to decide here: the end is shown. */
        val ended: Boolean get() = queue.isEmpty() && (!more || total == 0)
    }

    private val flow = MutableStateFlow(State())
    val state: StateFlow<State> get() = flow
    private val now: State get() = flow.value

    private var write: Int? = null
    /** Decisions still to send, in the order made. */
    private val waiting = ArrayDeque<Decided>()
    private var inFlight = false
    /** The computer has no more papers than the phone holds. */
    private var exhausted = false
    private var fetching = false

    private fun set(change: (State) -> State) {
        flow.value = change(flow.value).copy(sending = inFlight || waiting.isNotEmpty(), more = !exhausted)
    }

    /** The first page of the queue, of the part chosen. A paper decided and not yet arrived is passed over. */
    suspend fun start() {
        exhausted = false
        val answer = try {
            page(offset = 0)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            set { it.copy(loading = false, error = e as? PeerError ?: PeerError(PeerError.Code.FAILED, e.message)) }
            return
        }
        val unsent = waiting.map { it.id }.toSet()
        val papers = answer.at("papers").list
        exhausted = papers.size >= (answer.at("matching").int ?: 0)
        set {
            it.copy(
                loading = false, error = null, queue = papers.filter { p -> p.at("id").text !in unsent },
                goal = answer.at("goal").text.ifEmpty { answer.at("topic").text },
                total = answer.at("total").int ?: papers.size,
                counts = answer.at("counts").fields.mapNotNull { (k, v) -> v.int?.let { k to it } }.toMap(),
            )
        }
    }

    /** The first page read again, after it did not come. */
    suspend fun retry() {
        set { it.copy(loading = true, error = null) }
        start()
    }

    /** Only the part [group] of the queue (empty: all of it), read again from its start. */
    suspend fun show(group: String) {
        if (group == now.group) return
        set { it.copy(group = group, loading = true, error = null) }
        start()
    }

    /** The person decided on the paper on show: [status] is `included`, `uncertain` or `irrelevant`. */
    fun decide(status: String) {
        val paper = now.current ?: return
        val made = Decided(paper, status)
        waiting.addLast(made)
        val part = paper.at("group").text
        set {
            it.copy(
                queue = it.queue.drop(1), decided = it.decided + made, total = (it.total - 1).coerceAtLeast(0),
                counts = it.counts[part]?.let { n -> it.counts + (part to (n - 1).coerceAtLeast(0)) } ?: it.counts,
                failure = null, changedSince = false,
            )
        }
        scope.launch { send() }
    }

    /** 撤销: the last decision of this visit taken back on the computer, its paper on show again. */
    suspend fun undo() {
        val write = write
        val last = now.decided.lastOrNull()
        if (now.sending || write == null || last == null) return
        inFlight = true
        set { it }
        try {
            val taken = peer.unscreen(library, write)
            val paper = taken.paper
            if (paper == null) {
                set { it.copy(decided = emptyList()) }
                return
            }
            set { s ->
                val at = s.decided.indexOfLast { it.id == paper }
                val back = if (at >= 0) s.decided[at].paper else last.paper
                val part = back.at("group").str
                s.copy(
                    decided = if (at >= 0) s.decided.filterIndexed { i, _ -> i != at } else s.decided,
                    queue = listOf(back) + s.queue.filter { it.at("id").text != paper },
                    total = taken.left ?: s.total,
                    counts = if (part != null) s.counts + (part to (s.counts[part] ?: 0) + 1) else s.counts,
                    failure = null, changedSince = !taken.back,
                )
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            set { it.copy(failure = e as? PeerError ?: PeerError(PeerError.Code.FAILED, e.message), changedSince = false) }
        } finally {
            inFlight = false
            set { it }
        }
    }

    /** The decisions made, sent one at a time in the order made: each names the write the first went into. */
    private suspend fun send() {
        if (inFlight) return
        inFlight = true
        set { it }
        try {
            while (true) {
                val next = waiting.firstOrNull() ?: break
                try {
                    val screened = peer.screen(library, next.id, next.status, write)
                    write = screened.write ?: write
                    waiting.removeFirst()
                    set { s -> screened.left?.let { s.copy(total = (it - waiting.size).coerceAtLeast(0)) } ?: s }
                    if (waiting.isEmpty() && now.queue.size < 6) scope.launch { more() }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    // What did not arrive comes back, in the order it was decided, with the reason.
                    val unsent = waiting.toList()
                    waiting.clear()
                    val ids = unsent.map { it.id }.toSet()
                    set { s ->
                        var counts = s.counts
                        for (made in unsent) made.paper.at("group").str?.let { part -> counts = counts + (part to (counts[part] ?: 0) + 1) }
                        s.copy(
                            decided = s.decided.filter { it.id !in ids },
                            queue = unsent.map { it.paper } + s.queue.filter { it.at("id").text !in ids },
                            total = s.total + unsent.size, counts = counts,
                            failure = e as? PeerError ?: PeerError(PeerError.Code.AWAY), changedSince = false,
                        )
                    }
                    return
                }
            }
        } finally {
            inFlight = false
            set { it }
        }
    }

    /**
     * The next page, when the phone holds few and every decision has arrived: the computer's queue then begins with
     * the papers the phone holds. It starts a few papers early, for decisions that arrive while it is on its way (each
     * takes one out of the computer's queue); what comes twice is passed over by its id.
     */
    private suspend fun more() {
        if (exhausted || fetching || waiting.isNotEmpty() || now.loading || now.error != null) return
        fetching = true
        try {
            val answer = try { page(offset = (now.queue.size - 3).coerceAtLeast(0)) } catch (e: CancellationException) { throw e } catch (_: Exception) { return }
            val papers = answer.at("papers").list
            if (papers.size < PAGE) exhausted = true
            set { s ->
                val held = (s.queue.map { it.at("id").text } + s.decided.map { it.id }).toSet()
                s.copy(queue = s.queue + papers.filter { it.at("id").text !in held })
            }
        } finally {
            fetching = false
        }
    }

    private suspend fun page(offset: Int): JsonElement {
        val group = now.group
        val args = jsonOf("library" to library, "offset" to offset, "limit" to PAGE, *(if (group.isEmpty()) emptyArray() else arrayOf("group" to group)))
        return peer.call("screening_queue", args).json
    }

    companion object {
        const val PAGE = 20

        /** The parts of the queue a menu offers, in the window's order; empty is all of it. */
        val GROUPS = listOf("", "included", "uncertain", "irrelevant", "differs", "stale", "none")

        /**
         * How many papers of [library] wait to be decided: `screening_queue` with `limit: 0`. A computer of an earlier
         * build refuses the tool, which reads as none; so does any failure.
         */
        suspend fun waitingIn(peer: Peer, library: String): Int = try {
            peer.call("screening_queue", jsonOf("library" to library, "limit" to 0)).json.at("total").int ?: 0
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            0
        }
    }
}
