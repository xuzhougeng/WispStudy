package com.wisp.study.remote

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement

/**
 * 筛选 on the phone (docs/dev/mobile.md, "筛选 on the phone"), the iPhone's `Screening`: the computer's queue
 * (`screening_queue`), one paper at a time. A decision shows the next paper at once and goes to the computer behind
 * it, in order, those made while others were on their way together in one request. On a weak network nothing waits for
 * the network: the next page is asked for while decisions are still on their way, and a decision that gets no answer
 * is sent again under the same id, which the computer writes once, until [patienceMs] has passed. Only then, or when the
 * computer refuses it, does a decision bring its paper back, with every later one, and the reason. The decisions of a
 * visit are one write of 筛选记录 on the computer, so 撤销 takes the last back, here or in the window; one not yet sent
 * is taken back here alone.
 *
 * Driven from one thread (the screen's, and [scope] runs there): its state is read and changed without locks.
 * [scope] outlives the screen, so decisions made just before leaving still go.
 */
class Screening(
    val library: String,
    private val peer: Peer,
    private val scope: CoroutineScope,
    /** How long decisions are sent again when no answer comes before they come back to be decided again. */
    private val patienceMs: Long = 10 * 60_000L,
    /** The waits between two tries: the first, doubling up to the last. */
    private val retryMs: LongRange = 2_000L..30_000L,
) {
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
        /** A decision or its taking back is on its way. */
        val sending: Boolean = false,
        /** How many decisions of this visit have not reached the computer yet. */
        val unsent: Int = 0,
        /** Why the decisions on their way got no answer yet: they are being sent again. */
        val retrying: PeerError? = null,
        /** 撤销 can be done now: the last decision is not yet sent, or nothing is on its way. */
        val canUndo: Boolean = false,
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
    /** Decisions not yet sent, in the order made. */
    private val waiting = ArrayDeque<Decided>()
    /** Decisions sent and not yet answered, under the id they are sent again with. */
    private class Batch(val id: String, val decisions: List<Decided>, val since: Long)
    private var batch: Batch? = null
    /** The decisions are being sent: one loop at a time. */
    private var sendingNow = false
    /** An `unscreen` is on its way. */
    private var inFlight = false
    /** How many decisions one `screen` carries: one until the computer said more (`most`). */
    private var most = 1
    /** The computer reads `skip`: the next page may be asked for while decisions are on their way. */
    private var skips = false
    /** The computer has no more papers than the phone holds. */
    private var exhausted = false
    private var fetching = false

    private fun set(change: (State) -> State) {
        val next = change(flow.value)
        val onTheirWay = (batch?.decisions?.size ?: 0) + waiting.size
        val sending = inFlight || onTheirWay > 0
        val canUndo = next.decided.isNotEmpty() && !inFlight && (waiting.isNotEmpty() || batch == null)
        flow.value = next.copy(sending = sending, unsent = onTheirWay, canUndo = canUndo, retrying = if (batch == null) null else next.retrying, more = !exhausted)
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
        val onTheirWay = waiting + (batch?.decisions ?: emptyList())
        val unsent = onTheirWay.map { it.id }.toSet()
        val papers = answer.at("papers").list
        exhausted = papers.size >= (answer.at("matching").int ?: 0)
        skips = !answer.at("skipped").isNull
        set {
            it.copy(
                loading = false, error = null, queue = papers.filter { p -> p.at("id").text !in unsent },
                goal = answer.at("goal").text.ifEmpty { answer.at("topic").text },
                // The computer still counts the decisions on their way as waiting.
                total = ((answer.at("total").int ?: papers.size) - onTheirWay.size).coerceAtLeast(0),
                counts = answer.at("counts").fields.mapNotNull { (k, v) -> v.int?.let { n -> k to (n - onTheirWay.count { it.paper.at("group").text == k }).coerceAtLeast(0) } }.toMap(),
            )
        }
        // The page was short of the decisions still on their way.
        if (now.queue.size < LOW) scope.launch { more() }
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
        if (now.queue.size < LOW) scope.launch { more() }
    }

    /**
     * 撤销: the last decision of this visit taken back, its paper on show again: here alone when it was not sent yet,
     * else on the computer once nothing is on its way.
     */
    suspend fun undo() {
        val last = now.decided.lastOrNull() ?: return
        if (waiting.lastOrNull() === last) {
            waiting.removeLast()
            val part = last.paper.at("group").str
            set { s ->
                s.copy(
                    decided = s.decided.dropLast(1), queue = listOf(last.paper) + s.queue, total = s.total + 1,
                    counts = if (part != null) s.counts + (part to (s.counts[part] ?: 0) + 1) else s.counts, failure = null, changedSince = false,
                )
            }
            return
        }
        val write = write
        if (now.sending || write == null) return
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
            // Decided while it was on its way: sent now, after it.
            if (waiting.isNotEmpty()) scope.launch { send() }
        }
    }

    /**
     * The decisions made, sent in the order made: as many together as the computer takes, each request naming the write
     * the first went into. One that gets no answer is sent again under its id until [patienceMs] has passed; the
     * decisions made meanwhile wait behind it.
     */
    private suspend fun send() {
        if (sendingNow) return
        sendingNow = true
        var tries = 0
        try {
            while (true) {
                val sent = batch ?: run {
                    // 撤销 is on its way: the computer takes back the last line of the write, so nothing is written
                    // before it is answered (`undo` sends what waits once it is).
                    if (waiting.isEmpty() || inFlight) return
                    val taken = waiting.take(most)
                    repeat(taken.size) { waiting.removeFirst() }
                    Batch(randomHex(), taken, System.currentTimeMillis()).also { batch = it }
                }
                set { it }
                try {
                    val screened = peer.screen(library, sent.decisions.map { Choice(it.id, it.status) }, write, sent.id)
                    write = screened.write ?: write
                    most = screened.most.coerceIn(1, SCREEN_MOST)
                    batch = null
                    tries = 0
                    val gone = screened.missing.toSet()
                    set { s ->
                        val left = screened.left?.let { (it - waiting.size).coerceAtLeast(0) } ?: s.total
                        if (gone.isEmpty()) s.copy(total = left, retrying = null)
                        // Taken out of the library on the computer since: nothing to decide there any more.
                        else s.copy(total = left, retrying = null, decided = s.decided.filter { it.id !in gone }, failure = PeerError(PeerError.Code.PAPER_GONE))
                    }
                    if (now.queue.size < LOW) scope.launch { more() }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    val error = e as? PeerError ?: PeerError(PeerError.Code.FAILED, e.message)
                    if (passes(error) && System.currentTimeMillis() - sent.since < patienceMs) {
                        set { it.copy(retrying = error) }
                        delay((retryMs.first shl tries.coerceAtMost(10)).coerceAtMost(retryMs.last))
                        tries++
                        continue
                    }
                    comeBack(error)
                    return
                }
            }
        } finally {
            sendingNow = false
            set { it }
        }
    }

    /** What did not arrive comes back, in the order it was decided, with the reason. */
    private fun comeBack(error: PeerError) {
        val unsent = (batch?.decisions ?: emptyList()) + waiting
        batch = null
        waiting.clear()
        val ids = unsent.map { it.id }.toSet()
        set { s ->
            var counts = s.counts
            for (made in unsent) made.paper.at("group").str?.let { part -> counts = counts + (part to (counts[part] ?: 0) + 1) }
            s.copy(
                decided = s.decided.filter { it.id !in ids },
                queue = unsent.map { it.paper } + s.queue.filter { it.at("id").text !in ids },
                total = s.total + unsent.size, counts = counts,
                failure = error, changedSince = false, retrying = null,
            )
        }
    }

    /**
     * The next page, when the phone holds few. A computer that reads `skip` is told every paper the phone holds or
     * decided this visit, and its page begins after them, whether those decisions arrived or not: it is asked for at
     * once. One of an earlier build is asked only when every decision has arrived, when its queue begins with the
     * papers the phone holds, a few papers early for decisions that arrive while the page is on its way. What comes
     * twice is passed over by its id.
     */
    private suspend fun more() {
        if (exhausted || fetching || now.loading || now.error != null) return
        if (!skips && (batch != null || waiting.isNotEmpty())) return
        fetching = true
        var fresh = 0
        val group = now.group
        try {
            val answer = try {
                if (skips) page(offset = 0, skip = now.queue.map { it.at("id").text } + now.decided.map { it.id })
                else page(offset = (now.queue.size - 3).coerceAtLeast(0))
            } catch (e: CancellationException) { throw e } catch (_: Exception) { return }
            // Another part was chosen meanwhile: its own first page is what counts.
            if (now.group != group || now.loading) return
            val papers = answer.at("papers").list
            if (papers.size < PAGE) exhausted = true
            set { s ->
                val held = (s.queue.map { it.at("id").text } + s.decided.map { it.id }).toSet()
                val new = papers.filter { it.at("id").text !in held }
                fresh = new.size
                s.copy(queue = s.queue + new)
            }
        } finally {
            fetching = false
        }
        // Decided through while the page was on its way: the one after it.
        if (fresh > 0 && now.queue.size < LOW) more()
    }

    private suspend fun page(offset: Int, skip: List<String>? = null): JsonElement {
        val group = now.group
        val args = jsonOf(
            "library" to library, "offset" to offset, "limit" to PAGE,
            *(if (group.isEmpty()) emptyArray() else arrayOf("group" to group)), *(if (skip == null) emptyArray() else arrayOf("skip" to skip)),
        )
        return peer.call("screening_queue", args).json
    }

    companion object {
        const val PAGE = 20
        /** Fewer papers held than this, the next page is asked for. */
        const val LOW = 10
        /** As `remote::SCREEN_MOST`: the most decisions one `screen` carries, whatever a computer says. */
        const val SCREEN_MOST = 50

        /** Whether a decision that got this is sent again: no answer, or no relay. What the computer refused stays so. */
        fun passes(error: PeerError) = error.code in setOf(PeerError.Code.AWAY, PeerError.Code.OFFLINE, PeerError.Code.BUSY, PeerError.Code.BROKEN, PeerError.Code.NOT_TAKEN)

        /** The screening of each library whose decisions may still be on their way. Read and changed on one thread. */
        private val held = mutableMapOf<String, Screening>()

        /**
         * The screening of [library] for a visit to 筛选: the one of an earlier visit when its decisions are still on
         * their way (the person left and came back on a weak network), so they are not decided and sent a second time
         * beside it; else a new one.
         */
        fun of(library: String, peer: Peer, scope: CoroutineScope): Screening {
            held[library]?.takeIf { it.peer === peer && it.state.value.sending }?.let { return it }
            return Screening(library, peer, scope).also { held[library] = it }
        }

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
