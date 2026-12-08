package com.wisp.study.remote

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.flow.transformWhile
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject

/**
 * A pairing as the phone keeps it. [relay] is the relay this pairing goes through: a property of the pairing, so that
 * a pairing that one day holds a second one (a link's `near`, step 5) changes this type and nothing that asks it.
 */
data class Pairing(
    val relay: String,
    /** The 32 bytes of the secret, base64url as the link carried them. */
    val secret: String,
    /** The computer's name, from the link and then from its `hello`. */
    val name: String,
    val pairedAtMs: Long,
) {
    val secretBytes: ByteArray? get() = Base64Url.decode(secret)

    fun json(): JsonObject = jsonOf("relay" to relay, "secret" to secret, "name" to name, "pairedAt" to pairedAtMs)

    companion object {
        fun of(link: PairingLink, nowMs: Long) = Pairing(link.relay, Base64Url.encode(link.secret), link.name, nowMs)
        fun read(json: kotlinx.serialization.json.JsonElement?): Pairing? {
            val relay = json.at("relay").str ?: return null
            val secret = json.at("secret").str ?: return null
            return Pairing(relay, secret, json.at("name").text, json.at("pairedAt").long ?: 0)
        }
    }
}

/** How long things may take; the tests shorten them. */
data class Timing(
    /** How long a `call` or a `hello` waits for its answer before the computer counts as away. */
    val answerWaitMs: Long = 40_000,
    /** How long an `ask` or a file may be silent between two of its frames. */
    val streamWaitMs: Long = 180_000,
    /** How often the relay is asked when the computer was last seen, while a screen shows it. */
    val lookEveryMs: Long = 15_000,
    /** The computer polls with `wait=25`: seen within this many seconds, it is there. */
    val hereWithinSeconds: Double = 60.0,
    /** The first wait when the relay cannot be reached; it doubles to a minute. */
    val backoffFirstMs: Long = 1_000,
)

/**
 * The computer through the relay: requests sealed for the desk and `POST`ed, answers fetched by a long poll
 * (`wait=25`, `after` acknowledging what came), opened and handed to whoever asked by `re`.
 * docs/dev/mobile.md, "The relay's wire" and "What passes: frames".
 */
class RelayPeer(
    val pairing: Pairing,
    http: Http,
    /** This phone's id: the computer answers only the device that said `hello` first. */
    deviceId: String,
    deviceName: String,
    appVersion: String,
    private val timing: Timing = Timing(),
) : Peer {
    override val isDemo = false
    val keys = RemoteKeys(requireNotNull(pairing.secretBytes?.takeIf { it.size == 32 }) { "a pairing's secret is 32 bytes" })
    private val client = RelayClient(pairing.relay, keys.room, keys.relayToken, http)
    private val device = jsonOf("id" to deviceId, "name" to deviceName, "app" to appVersion, "platform" to "android")

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lock = Any()
    private var after = 0L
    private val waiting = HashMap<String, Channel<Frame>>()
    private var poll: Job? = null
    private var look: Job? = null
    private var watchers = 0
    private val state = MutableStateFlow(Presence.CONNECTING)
    @Volatile private var opened = false
    @Volatile private var closed = false
    private val backoff = Backoff(timing.backoffFirstMs)

    /** Frames that did not open or did not parse: dropped and counted, never answered. */
    @Volatile var dropped = 0
        private set

    override suspend fun hello(): Hello = Hello.of(request(mapOf("do" to "hello", "device" to device)).json)

    override suspend fun call(tool: String, args: JsonObject): CallAnswer {
        // A tool the computer would refuse is not sent: the phone only reads (`remote::ALLOWED`).
        if (tool !in ALLOWED) throw PeerError(PeerError.Code.REFUSED)
        return request(mapOf("do" to "call", "tool" to tool, "args" to args))
    }

    override fun file(library: String, paper: String, file: String, from: Long): Flow<FilePart> =
        stream(mapOf("do" to "file", "library" to library, "paper" to paper, "file" to file, "from" to from)).transformWhile { frame ->
            error(frame)?.let { throw it }
            val part = frame.head.at("part")
            val at = part.at("from").long ?: throw PeerError(PeerError.Code.BROKEN)
            val total = part.at("total").long ?: throw PeerError(PeerError.Code.BROKEN)
            val last = part.at("last").bool ?: false
            emit(FilePart(at, part.at("size").long ?: frame.body.size.toLong(), total, part.at("sha256").str, last, frame.body))
            !last
        }

    override fun ask(question: Question): Asking {
        val id = randomHex()
        val head = mapOf("do" to "ask", "library" to question.library, "paper" to question.paper, "conversation" to question.conversation, "text" to question.text)
        val events = stream(head, id).transformWhile { frame ->
            val error = error(frame)
            if (error != null) {
                emit(AskEvent.Failed(error))
                return@transformWhile false
            }
            val event = AskEvent.of(frame.head.at("event")) ?: return@transformWhile true
            emit(event)
            event !is AskEvent.Done && event !is AskEvent.Failed
        }.catch { e ->
            when (e) {
                is PeerError -> emit(AskEvent.Failed(e))
                is CancellationException -> throw e
                else -> emit(AskEvent.Failed(PeerError(PeerError.Code.AWAY)))
            }
        }
        return Asking(id, events)
    }

    override suspend fun stop(ask: String) {
        try { send(mapOf("do" to "stop", "ask" to ask), randomHex()) } catch (e: CancellationException) { throw e } catch (_: Exception) {}
    }

    override fun presence(): Flow<Presence> = channelFlow {
        synchronized(lock) { watchers++ }
        startPolling()
        startLooking()
        try {
            state.collect { send(it) }
        } finally {
            synchronized(lock) { watchers-- }
        }
    }

    /**
     * Unpairing from the phone: the computer is told by a sealed note and deletes the room once it read it. The room is
     * left for it: deleted here, a computer away would open it again on its return and never learn. Said once, as well
     * as it can be; the secret is forgotten anyway.
     */
    override suspend fun unpair() {
        val note = Frame(jsonOf("v" to Frame.VERSION, "note" to mapOf("kind" to "unpaired"))).bytes()
        try {
            val sealed = Seal.seal(note, keys.toDesk, keys.room, Side.DESK)
            if (!opened) openRoom()
            client.post(Side.DESK, sealed)
        } catch (e: CancellationException) { throw e } catch (_: Exception) {}
        close()
    }

    override fun networkChanged() = backoff.wake()

    override fun close() {
        closed = true
        failAll(CancellationException("closed"))
        scope.cancel()
    }

    /** What the presence is now, for tests and the first frame of a screen. */
    val presenceNow: Presence get() = state.value

    // Requests

    /** Sends a request and waits for the one answer: a frame, or the parts of an answer too large for one. */
    private suspend fun request(head: Map<String, Any?>): CallAnswer {
        val frames = stream(head, silenceMs = timing.answerWaitMs).transformWhile { frame ->
            emit(frame)
            val part = frame.head.at("part")
            !part.isNull && part.at("last").bool != true
        }.toList()
        val frame = whole(frames)
        error(frame)?.let { throw it }
        val image = frame.head.at("image")
        return if (!image.isNull) CallAnswer(frame.head.at("ok"), frame.body, image.at("mimeType").str) else CallAnswer(frame.head.at("ok"))
    }

    /** Sends a request when collected and gives the frames that answer it as they come; ends with `away` when the computer is silent for `silenceMs`. */
    private fun stream(head: Map<String, Any?>, id: String = randomHex(), silenceMs: Long = timing.streamWaitMs): Flow<Frame> = flow {
        val channel = Channel<Frame>(Channel.UNLIMITED)
        synchronized(lock) { waiting[id] = channel }
        startPolling()
        try {
            send(head, id)
            while (true) {
                val next = withTimeoutOrNull(silenceMs) { channel.receiveCatching() } ?: throw PeerError(PeerError.Code.AWAY)
                if (next.isClosed) {
                    next.exceptionOrNull()?.let { throw it }
                    throw PeerError(PeerError.Code.AWAY)
                }
                emit(next.getOrThrow())
            }
        } finally {
            synchronized(lock) { waiting.remove(id) }
        }
    }

    /** Seals a request for the desk and posts it; a room the relay forgot is opened again first. */
    private suspend fun send(body: Map<String, Any?>, id: String) {
        val head = jsonOf("v" to Frame.VERSION, "id" to id, *body.map { it.key to it.value }.toTypedArray())
        val sealed = Seal.seal(Frame(head).bytes(), keys.toDesk, keys.room, Side.DESK)
        // The pairing was ended (by the computer, or the relay refused the token): nothing more is sent.
        if (state.value == Presence.UNPAIRED) throw PeerError(PeerError.Code.UNPAIRED)
        var tries = 0
        while (true) {
            try {
                if (!opened) openRoom()
                client.post(Side.DESK, sealed)
                return
            } catch (e: RelayFailure) {
                when (e) {
                    RelayFailure.Gone -> { opened = false; synchronized(lock) { after = 0 } }
                    is RelayFailure.Busy -> delay((minOf(e.retryAfter, 30.0) * 1000).toLong())
                    RelayFailure.Unauthorized -> { set(Presence.UNPAIRED); throw PeerError(PeerError.Code.UNPAIRED) }
                    is RelayFailure.OtherVersion -> throw PeerError(PeerError.Code.APP_TOO_OLD)
                    is RelayFailure.Network -> {
                        set(Presence.OFFLINE)
                        if (tries >= 2) throw PeerError(PeerError.Code.OFFLINE)
                        delay(1000L shl tries)
                    }
                    else -> throw PeerError(PeerError.Code.NOT_TAKEN)
                }
            }
            tries++
            if (tries > 4) throw PeerError(PeerError.Code.OFFLINE)
        }
    }

    private suspend fun openRoom() {
        client.open()
        opened = true
    }

    // The poll

    private fun startPolling() = synchronized(lock) {
        if (poll == null && !closed) poll = scope.launch { pollLoop() }
    }

    private suspend fun pollLoop() {
        while (!closed) {
            try {
                if (!opened) openRoom()
                val frames = client.receive(Side.PHONE, synchronized(lock) { after })
                backoff.reset()
                if (state.value == Presence.OFFLINE || state.value == Presence.CONNECTING) set(Presence.AWAY)
                for (frame in frames) take(frame)
            } catch (e: CancellationException) {
                throw e
            } catch (e: RelayFailure.Gone) {
                // The relay was restarted or the room was deleted: opened again, received from 0.
                opened = false
                synchronized(lock) { after = 0 }
            } catch (e: RelayFailure.Unauthorized) {
                set(Presence.UNPAIRED)
                failAll(PeerError(PeerError.Code.UNPAIRED))
                synchronized(lock) { poll = null }
                return
            } catch (e: RelayFailure.OtherVersion) {
                failAll(PeerError(PeerError.Code.APP_TOO_OLD))
                backoff.waitOnce()
            } catch (e: RelayFailure.Busy) {
                delay((minOf(e.retryAfter, 60.0) * 1000).toLong())
            } catch (e: Exception) {
                set(Presence.OFFLINE)
                backoff.waitOnce()
            }
            synchronized(lock) {
                if (waiting.isEmpty() && watchers == 0) {
                    poll = null
                    return
                }
            }
        }
    }

    /**
     * One frame from the relay: a repeated one (its seq already received) is passed over; one that does not open is
     * dropped and counted; an answer goes to whoever waits for its `re`.
     */
    internal fun take(frame: RelayFrame) {
        synchronized(lock) {
            if (frame.seq <= after) return
            after = frame.seq
        }
        val opened = try { Frame.parse(Seal.open(frame.bytes, keys.toPhone, keys.room, Side.PHONE)) } catch (_: Exception) { null }
        if (opened == null) {
            dropped++
            return
        }
        set(Presence.HERE)
        val re = opened.head.at("re").str
        if ((opened.head.at("v").int ?: 1) > Frame.VERSION) {
            if (re != null) synchronized(lock) { waiting[re] }?.close(PeerError(PeerError.Code.APP_TOO_OLD))
            return
        }
        if (opened.head.at("note").at("kind").str == "unpaired") {
            // The side that reads the note deletes the room (the computer left it for this).
            set(Presence.UNPAIRED)
            failAll(PeerError(PeerError.Code.UNPAIRED))
            scope.launch { try { client.delete() } catch (e: CancellationException) { throw e } catch (_: Exception) {} }
            return
        }
        if (re == null) return
        synchronized(lock) { waiting[re] }?.trySend(opened)
    }

    private fun failAll(error: Throwable) {
        val all = synchronized(lock) { waiting.values.toList().also { waiting.clear() } }
        for (channel in all) channel.close(error)
    }

    // Presence

    private fun startLooking() = synchronized(lock) {
        if (look == null && !closed) look = scope.launch { lookLoop() }
    }

    /** Asks the relay when the computer was last seen, every [Timing.lookEveryMs] while someone watches. */
    private suspend fun lookLoop() {
        try {
            while (!closed && synchronized(lock) { watchers > 0 }) {
                try {
                    if (!opened) openRoom()
                    val (desk, _) = client.seen()
                    if (state.value != Presence.UNPAIRED) set(if ((desk ?: Double.MAX_VALUE) < timing.hereWithinSeconds) Presence.HERE else Presence.AWAY)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: RelayFailure.Gone) {
                    opened = false
                } catch (e: RelayFailure.Unauthorized) {
                    set(Presence.UNPAIRED)
                } catch (e: Exception) {
                    set(Presence.OFFLINE)
                }
                delay(timing.lookEveryMs)
            }
        } finally {
            synchronized(lock) { look = null }
        }
    }

    private fun set(presence: Presence) {
        if (state.value == Presence.UNPAIRED) return
        state.value = presence
    }

    companion object {
        /** The answer an answer's frames hold: the one frame, or the frame the parts' bytes make together, in order and checked against the hash every part carries. */
        fun whole(frames: List<Frame>): Frame {
            val first = frames.firstOrNull() ?: throw PeerError(PeerError.Code.AWAY)
            val part = first.head.at("part")
            if (part.isNull) return first
            if (frames.last().head.at("part").at("last").bool != true) throw PeerError(PeerError.Code.AWAY)
            val bytes = java.io.ByteArrayOutputStream()
            for (frame in frames) {
                if (frame.head.at("part").at("from").long != bytes.size().toLong()) throw PeerError(PeerError.Code.BROKEN)
                bytes.write(frame.body)
            }
            val all = bytes.toByteArray()
            part.at("total").long?.let { if (it != all.size.toLong()) throw PeerError(PeerError.Code.BROKEN) }
            part.at("sha256").str?.let { if (it.lowercase() != sha256Hex(all)) throw PeerError(PeerError.Code.BROKEN) }
            return Frame.parse(all) ?: throw PeerError(PeerError.Code.BROKEN)
        }

        /** The error a frame says, or null: the computer's sentence with its code; `too_new` asks for an update of this app. */
        fun error(frame: Frame): PeerError? {
            val message = frame.head.at("error").str ?: return null
            val code = PeerError.Code.of(frame.head.at("code").text)
            if (code == PeerError.Code.TOO_NEW) return PeerError(PeerError.Code.APP_TOO_OLD)
            return PeerError(code, message)
        }
    }
}
