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
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.catch
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.onCompletion
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.flow.transformWhile
import kotlinx.coroutines.launch
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import java.util.concurrent.atomic.AtomicInteger

/**
 * A pairing as the phone keeps it. [relay] is the relay it was paired through, or the far relay a `hello` moved it to
 * since; [near] the relay the computer runs itself on the local network, from the link and then from each `hello`
 * (step 5, "Two relays"), or null.
 */
data class Pairing(
    val relay: String,
    /** The 32 bytes of the secret, base64url as the link carried them. */
    val secret: String,
    /** The computer's name, from the link and then from its `hello`. */
    val name: String,
    val pairedAtMs: Long,
    val near: String? = null,
) {
    val secretBytes: ByteArray? get() = Base64Url.decode(secret)

    fun json(): JsonObject = jsonOf("relay" to relay, "secret" to secret, "name" to name, "pairedAt" to pairedAtMs, "near" to near)

    companion object {
        fun of(link: PairingLink, nowMs: Long) = Pairing(link.relay, Base64Url.encode(link.secret), link.name, nowMs, link.near)
        fun read(json: kotlinx.serialization.json.JsonElement?): Pairing? {
            val relay = json.at("relay").str ?: return null
            val secret = json.at("secret").str ?: return null
            return Pairing(relay, secret, json.at("name").text, json.at("pairedAt").long ?: 0, json.at("near").str?.takeIf(Relays::allowed))
        }
    }
}

/** The relay a pairing goes by now: the computer's own on the local network ([near]), or the one it was paired through. */
data class Route(val near: Boolean, val url: String)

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
 *
 * Of the relay the pairing was made through and the computer's own on the local network (`near`, step 5, "Two
 * relays") one is used at a time: the near one when the phone is on Wi-Fi or Ethernet ([localNetwork]) and its
 * `GET /` answers within 1.5 s, else the far one. It is chosen again when the network changes, when the app comes to
 * the front, and after two failures in a row; on a change the room is opened there, `hello` said again, and the
 * requests not answered yet sent again with their ids. `after` is kept per relay.
 */
class RelayPeer(
    val pairing: Pairing,
    private val http: Http,
    /** This phone's id: the computer answers only the device that said `hello` first. */
    deviceId: String,
    deviceName: String,
    appVersion: String,
    private val timing: Timing = Timing(),
    /** Whether the phone is on Wi-Fi or Ethernet now: only then is the computer's own relay tried. */
    private val localNetwork: () -> Boolean = { true },
    /** The computer's own relay as a `hello` told it (null: it runs none now), for the pairing to keep. */
    private val nearLearnt: (String?) -> Unit = {},
    /** The far relay a `hello` moved the pairing to, for the pairing to keep as its relay. */
    private val relayLearnt: (String) -> Unit = {},
    /** Where the shelves of kept answers are (the app's `files/offline`); null, a folder of its own in the temporary directory (the tests). */
    offline: java.io.File? = null,
) : Peer {
    override val isDemo = false
    val keys = RemoteKeys(requireNotNull(pairing.secretBytes?.takeIf { it.size == 32 }) { "a pairing's secret is 32 bytes" })
    /** What this computer answered, kept on the phone for when it cannot be reached. */
    val shelf = OfflineShelf(offline ?: kotlin.io.path.createTempDirectory("offline").toFile(), keys.room)
    private val device = jsonOf("id" to deviceId, "name" to deviceName, "app" to appVersion, "platform" to "android", "reading" to true)

    /** One relay of the pairing as the phone reaches it: the room there, and the last frame read from it (under `lock`). */
    private inner class Way(val url: String) {
        val client = RelayClient(url, keys.room, keys.relayToken, http)
        @Volatile var opened = false
        var after = 0L
        suspend fun open() { client.open(); opened = true }
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val lock = Any()
    /** The far relay: the one paired through, until a `hello` names another the computer goes through now ([learnRelay]). */
    @Volatile private var far = Way(pairing.relay)
    @Volatile private var near: Way? = pairing.near?.let { Way(it) }
    /** The relay used now: [far] until the first choice. */
    private val wayNow = MutableStateFlow(far)
    private val way: Way get() = wayNow.value
    @Volatile private var chosen = false
    private val choosing = Mutex()
    private val failures = AtomicInteger(0)
    private val routeState = MutableStateFlow<Route?>(null)
    /** The requests sent and not answered yet, sealed, by their ids: sent again on a change of relay. */
    private val pending = LinkedHashMap<String, ByteArray>()
    @Volatile private var saidHello = false
    /** The relay taken last that has not yet been told what it must carry ([announce]). */
    @Volatile private var owed: Way? = null
    private val waiting = HashMap<String, Channel<Frame>>()
    /**
     * Answers of one frame that came for an id nobody waited for any more (the phone gave up on an away computer, or
     * the app started again and read what the relay still held), the last few: given to the request sent again with
     * that id, as the 待发箱 sends its items. The computer passes over an id it already read by the same relay.
     */
    private val late = LinkedHashMap<String, Frame>()
    /** The computer's notices, waiting for their collector ([notices]). */
    private val noticed = Channel<Notice>(Channel.UNLIMITED)
    private var poll: Job? = null
    private var look: Job? = null
    private var watchers = 0
    private val state = MutableStateFlow(Presence.CONNECTING)
    @Volatile private var closed = false
    private val backoff = Backoff(timing.backoffFirstMs)

    /** Frames that did not open or did not parse: dropped and counted, never answered. */
    @Volatile var dropped = 0
        private set

    override suspend fun hello(): Hello {
        saidHello = true
        val answer = shelf.answer("hello", JsonObject(emptyMap()), { state.value }) {
            request(mapOf("do" to "hello", "device" to device)).also {
                // The far relay first: the near one is then learnt beside it, the old far one's place included.
                (it.json as? JsonObject)?.get("relay")?.let(::learnRelay)
                (it.json as? JsonObject)?.get("near")?.let(::learnNear)
            }
        }
        return Hello.of(answer.json)
    }

    override suspend fun call(tool: String, args: JsonObject): CallAnswer {
        // A tool the computer would refuse is not sent: the phone only reads (`remote::ALLOWED`).
        if (tool !in ALLOWED) throw PeerError(PeerError.Code.REFUSED)
        return shelf.answer(tool, args, { state.value }) { whenNotBusy { request(mapOf("do" to "call", "tool" to tool, "args" to args)) } }
    }

    private val hints = Channel<Unit>(Channel.CONFLATED)
    val readingHints = hints.receiveAsFlow()
    fun checkReading() { hints.trySend(Unit) }
    suspend fun waitingPdfs() = request(mapOf("do" to "reading")).json.at("items").list
    suspend fun received(id: String) { request(mapOf("do" to "received", "file" to id)) }
    suspend fun sendSignature(ink: Ink) {
        request(mapOf("do" to "signature", "width" to ink.width, "height" to ink.height), body = ink.mask)
    }

    /** The signature kept on the computer. */
    suspend fun takeSignature(): Ink {
        var body = ByteArray(0)
        val said = request(mapOf("do" to "takeSignature"), read = { body = it.body }).json
        return try { Ink(said.at("width").int ?: 0, said.at("height").int ?: 0, body) } catch (_: IllegalArgumentException) { throw PeerError(PeerError.Code.BROKEN) }
    }

    fun readingFile(file: String, from: Long) = parts(mapOf("do" to "readingFile", "file" to file, "from" to from))

    override fun file(library: String, paper: String, file: String, from: Long) =
        parts(mapOf("do" to "file", "library" to library, "paper" to paper, "file" to file, "from" to from))

    private fun parts(head: Map<String, Any?>): Flow<FilePart> = flow { whenNotBusy { emitAll(parts(head, randomHex())) } }

    /**
     * Something read from the computer, asked again when it said `busy`, which passes: a computer of 0.37.0 or earlier
     * says it of the fifth thing asked at once, and a paper with its PDF beside it asks five. Each time under a new id,
     * since the computer passes over one it read.
     */
    private suspend fun <T> whenNotBusy(ask: suspend () -> T): T {
        for (wait in BUSY_WAITS_MS) {
            try { return ask() } catch (e: PeerError) { if (e.code != PeerError.Code.BUSY) throw e }
            delay(wait)
        }
        return ask()
    }

    private fun parts(head: Map<String, Any?>, id: String): Flow<FilePart> {
        // Where the next byte goes. A part from before it came again (the request was sent again by another relay, and
        // answered there from its start): what is already here of it is passed over.
        var at = -1L
        return stream(head, id).transformWhile { frame ->
            error(frame)?.let { throw it }
            val part = frame.head.at("part")
            val start = part.at("from").long ?: throw PeerError(PeerError.Code.BROKEN)
            val total = part.at("total").long ?: throw PeerError(PeerError.Code.BROKEN)
            val last = part.at("last").bool ?: false
            if (at < 0) at = start
            if (start > at) throw PeerError(PeerError.Code.BROKEN)
            val known = (at - start).toInt()
            if (known >= frame.body.size && !last) return@transformWhile true
            val bytes = if (known > 0) frame.body.copyOfRange(minOf(known, frame.body.size), frame.body.size) else frame.body
            emit(FilePart(at, bytes.size.toLong(), total, part.at("sha256").str, last, bytes))
            at += bytes.size
            !last
        }.onCompletion { cause ->
            // Left before its end (another paper opened in its place): the computer need not send the rest, which would
            // hold up what is asked next. A computer of 0.37.0 or earlier passes over a `stop` of a file.
            if (cause is CancellationException) scope.launch { stop(id) }
        }
    }

    /**
     * An `ask` sent again by another relay is not asked twice (rule 8): its events go on where the phone is now, or,
     * when it had ended, its last frame alone comes again. Either way it ends with `done` (which carries the whole
     * answer) or `failed`.
     */
    override fun ask(question: Question): Asking {
        val id = randomHex()
        val (head, body) = question.wire()
        val events = stream(head, id, body = body).transformWhile { frame ->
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

    /**
     * Waited for as a stream is (the computer looks the paper up and then its PDF, up to two minutes), and kept with
     * the requests not answered, so that a change of relay sends it again; the computer does not add it twice.
     */
    override suspend fun add(library: String, text: String, id: String, article: ArticleRead?, keeping: Keeping?): Added {
        val head = mapOf("do" to "add", "library" to library, "text" to text) + (article?.let { mapOf("article" to it.json()) } ?: emptyMap()) +
            (if (keeping?.whole == true) mapOf("whole" to true) else emptyMap()) + (keeping?.tag?.takeIf { it.isNotBlank() }?.let { mapOf("tag" to it) } ?: emptyMap())
        return Added.of(request(head, silenceMs = timing.streamWaitMs, id = id).json)
    }

    /**
     * One part, waited for as a call is; the last as an `add` is, since the computer then takes the file in (a PDF's
     * record looked up). Each part is a request of its own; the upload's id is what the computer keeps it by.
     */
    override suspend fun put(upload: String, library: String, name: String, part: PutPart, bytes: ByteArray, page: String, tag: String): Put {
        require(bytes.size.toLong() == part.size && bytes.size <= PART_MOST)
        val head = mapOf(
            "do" to "put", "upload" to upload, "library" to library, "name" to name,
            "part" to mapOf("from" to part.from, "size" to part.size, "total" to part.total, "sha256" to part.sha256, "last" to part.last),
        ) + (if (page.isNotEmpty()) mapOf("page" to mapOf("url" to page)) else emptyMap()) + (if (tag.isNotBlank()) mapOf("tag" to tag) else emptyMap())
        val answer = request(head, silenceMs = if (part.last) timing.streamWaitMs else timing.answerWaitMs, body = bytes)
        return Put.of(answer.json) ?: throw PeerError(PeerError.Code.BROKEN)
    }

    /**
     * Decisions of 筛选: one answer, as a `call`'s; the computer keeps it by its id, so the same sent again (on another
     * relay, or by [Screening] after no answer came) is not written twice. One decision goes as `paper` and `status`,
     * which every computer reads; several as `decisions`. Not through the offline shelf: a decision is never answered
     * from what was kept.
     */
    override suspend fun screen(library: String, decisions: List<Choice>, write: Int?, id: String): Screened {
        val made = decisions.singleOrNull()?.let { mapOf("paper" to it.paper, "status" to it.status) }
            ?: mapOf("decisions" to decisions.map { mapOf("paper" to it.paper, "status" to it.status) })
        val head = mapOf("do" to "screen", "library" to library) + made + (write?.let { mapOf("write" to it) } ?: emptyMap())
        return Screened.of(request(head, id = id).json)
    }

    override suspend fun unscreen(library: String, write: Int): Screened =
        Screened.of(request(mapOf("do" to "unscreen", "library" to library, "write" to write)).json)

    /** As an `ask`: sent again on a change of relay without being made twice, ending with `done` or `failed`. */
    override fun podcast(library: String, paper: String): Flow<PodcastEvent> =
        stream(mapOf("do" to "podcast", "library" to library, "paper" to paper)).transformWhile { frame ->
            val error = error(frame)
            if (error != null) {
                emit(PodcastEvent.Failed(error))
                return@transformWhile false
            }
            val event = PodcastEvent.of(frame.head.at("event")) ?: return@transformWhile true
            emit(event)
            event !is PodcastEvent.Done && event !is PodcastEvent.Failed
        }.catch { e ->
            when (e) {
                is PeerError -> emit(PodcastEvent.Failed(e))
                is CancellationException -> throw e
                else -> emit(PodcastEvent.Failed(PeerError(PeerError.Code.AWAY)))
            }
        }

    override suspend fun stop(ask: String) {
        try { send(mapOf("do" to "stop", "ask" to ask), randomHex(), answered = false) } catch (e: CancellationException) { throw e } catch (_: Exception) {}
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

    override fun route(): Flow<Route?> = routeState

    override fun notices(): Flow<Notice> = noticed.receiveAsFlow()

    /** One look at the relay used now, waiting for nothing; what came is taken as the poll takes it (the seqs keep a
     *  frame from being taken twice beside a poll on its way). */
    override suspend fun lookOnce() {
        if (closed) return
        try {
            if (!chosen) choose()
            val way = way
            if (!way.opened) way.open()
            for (frame in way.client.receive(Side.PHONE, synchronized(lock) { way.after }, wait = 0)) take(frame, way)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {}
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
            if (!chosen) choose()
            val way = way
            if (!way.opened) way.open()
            way.client.post(Side.DESK, sealed)
        } catch (e: CancellationException) { throw e } catch (_: Exception) {}
        close()
    }

    override fun networkChanged() {
        backoff.wake()
        if (!closed) scope.launch { choose() }
    }

    override fun cameToFront() {
        if (!closed) scope.launch { choose() }
    }

    override fun close() {
        closed = true
        failAll(CancellationException("closed"))
        scope.cancel()
    }

    /** What the presence is now, for tests and the first frame of a screen. */
    val presenceNow: Presence get() = state.value

    /** The relay used now, for tests. */
    val routeNow: Route? get() = routeState.value

    // The relay

    /**
     * Chooses the relay again: the computer's own when the phone is on the local network and it answers `GET /`
     * within 1.5 s, else the far one. On a change the room is opened there, `hello` is said again and the requests not
     * answered are sent again, with their ids (the computer passes over what it already read by that relay), and the
     * poll goes on there. Whether it changed.
     */
    suspend fun choose(): Boolean = choosing.withLock {
        failures.set(0)
        val near = near
        val next = if (near != null && localNetwork() && RelayClient.greet(http, near.url)) near else far
        val first = !chosen
        chosen = true
        if (next === way) {
            if (first || routeState.value == null) routeState.value = Route(next === near, next.url)
            return@withLock false
        }
        wayNow.value = next
        routeState.value = Route(next === near, next.url)
        owed = next
        try {
            announce(next)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            // The network is often changing under it: the poll says it again by this relay until it goes through.
        }
        restartPoll()
        true
    }

    /**
     * Tells a relay just taken what the computer must hear by it: the room opened, `hello` said again, the requests not
     * answered sent again. Owed until it went through whole, which a change of network often keeps from the first try.
     */
    private suspend fun announce(to: Way) {
        if (owed !== to) return
        to.open()
        if (saidHello) to.client.post(Side.DESK, seal(mapOf("do" to "hello", "device" to device), randomHex()))
        for (sealed in synchronized(lock) { pending.values.toList() }) to.client.post(Side.DESK, sealed)
        if (owed === to) owed = null
    }

    /** One more failure to reach the relay; the second in a row chooses again. Whether the relay changed. */
    private suspend fun failed(): Boolean = failures.incrementAndGet() >= FAILURES_MOST && choose()

    /**
     * What a `hello` said of the computer's own relay: kept, `null` forgetting it. One this app may not reach is passed
     * over. The relay is chosen again: a phone paired before the computer ran its own relay takes it at once.
     */
    private fun learnNear(said: JsonElement) {
        val url = when {
            said is JsonNull -> null
            else -> said.str?.trimEnd('/')?.takeIf(Relays::allowed) ?: return
        }
        val old = near
        if (old?.url == url) return
        near = url?.let { Way(it) }
        nearLearnt(url)
        if (!closed && (url != null || way === old)) scope.launch { choose() }
    }

    /**
     * What a `hello` said of the far relay the computer goes through now: one this pairing does not use yet takes the
     * far one's place (a pairing made on the local network alone, or through an earlier relay), is kept with the
     * pairing, and the relay is chosen again, so a phone on the far one moves to it at once. The computer answers the
     * pairing there already, and keeps it there once it hears the phone by it. `null`, none, or one this app may not
     * reach: nothing changes.
     */
    private fun learnRelay(said: JsonElement) {
        val url = said.str?.trimEnd('/')?.takeIf(Relays::allowed) ?: return
        if (url == far.url || url == near?.url) return
        far = Way(url)
        relayLearnt(url)
        if (!closed && chosen) scope.launch { choose() }
    }

    /** Whether the pairing knows no relay but the computer's own on the local network: away from it, nothing reaches it. */
    private val localOnly: Boolean get() = runCatching { java.net.URI(far.url).host }.getOrNull()?.let(Relays::isLocal) ?: false

    // Requests

    /** Sends a request and waits for the one answer: a frame, or the parts of an answer too large for one. */
    private suspend fun request(head: Map<String, Any?>, silenceMs: Long = timing.answerWaitMs, id: String = randomHex(), body: ByteArray = ByteArray(0), read: (Frame) -> Unit = {}): CallAnswer {
        val frames = stream(head, id, silenceMs = silenceMs, body = body).transformWhile { frame ->
            emit(frame)
            val part = frame.head.at("part")
            !part.isNull && part.at("last").bool != true
        }.toList()
        val frame = whole(frames)
        error(frame)?.let { throw it }
        read(frame)
        val image = frame.head.at("image")
        return if (!image.isNull) CallAnswer(frame.head.at("ok"), frame.body, image.at("mimeType").str) else CallAnswer(frame.head.at("ok"))
    }

    /** Sends a request when collected and gives the frames that answer it as they come; ends with `away` when the computer is silent for `silenceMs`. */
    private fun stream(head: Map<String, Any?>, id: String = randomHex(), silenceMs: Long = timing.streamWaitMs, body: ByteArray = ByteArray(0)): Flow<Frame> = flow {
        val channel = Channel<Frame>(Channel.UNLIMITED)
        synchronized(lock) {
            waiting[id] = channel
            late.remove(id)?.let { channel.trySend(it) }
        }
        startPolling()
        try {
            send(head, id, body = body)
            while (true) {
                val next = withTimeoutOrNull(silenceMs) { channel.receiveCatching() } ?: throw PeerError(PeerError.Code.AWAY)
                if (next.isClosed) {
                    next.exceptionOrNull()?.let { throw it }
                    throw PeerError(PeerError.Code.AWAY)
                }
                emit(next.getOrThrow())
            }
        } finally {
            synchronized(lock) {
                waiting.remove(id)
                pending.remove(id)
            }
        }
    }

    /** A request sealed for the desk: [fields] its head, [body] the frame's body (the pictures of an `ask`). */
    private fun seal(fields: Map<String, Any?>, id: String, body: ByteArray = ByteArray(0)): ByteArray {
        val head = jsonOf("v" to Frame.VERSION, "id" to id, *fields.map { it.key to it.value }.toTypedArray())
        return Seal.seal(Frame(head, body).bytes(), keys.toDesk, keys.room, Side.DESK)
    }

    /**
     * Seals a request for the desk and posts it; a room the relay forgot is opened again first. A request that waits
     * for its answer ([answered]) is kept until it comes, to be sent again by another relay.
     */
    private suspend fun send(fields: Map<String, Any?>, id: String, answered: Boolean = true, body: ByteArray = ByteArray(0)) {
        val sealed = seal(fields, id, body)
        // The pairing was ended (by the computer, or the relay refused the token): nothing more is sent.
        if (state.value == Presence.UNPAIRED) throw PeerError(PeerError.Code.UNPAIRED)
        if (!chosen) choose()
        if (answered) synchronized(lock) { pending[id] = sealed }
        var tries = 0
        while (true) {
            val way = way
            try {
                val posted = onWay(way) {
                    if (!way.opened) way.open()
                    way.client.post(Side.DESK, sealed)
                }
                // The relay changed while the post was on its way, and the post was broken off: a request waiting for
                // its answer was sent again by the change; one that does not is sent now by the relay in use.
                if (posted == null) {
                    if (answered) return
                    continue
                }
                failures.set(0)
                return
            } catch (e: RelayFailure) {
                if (this.way !== way && answered) return
                when (e) {
                    RelayFailure.Gone -> { way.opened = false; synchronized(lock) { way.after = 0 } }
                    is RelayFailure.Busy -> delay((minOf(e.retryAfter, 30.0) * 1000).toLong())
                    RelayFailure.Unauthorized -> { set(Presence.UNPAIRED); throw PeerError(PeerError.Code.UNPAIRED) }
                    RelayFailure.NotOpened -> {
                        // Only the computer opens a room on this relay, and it has not yet: a request waiting for its
                        // answer goes with the others once the poll finds the room open; one that does not is let go.
                        notOpened(way)
                        if (!answered) throw PeerError(PeerError.Code.AWAY)
                        return
                    }
                    is RelayFailure.OtherVersion -> throw PeerError(PeerError.Code.APP_TOO_OLD)
                    is RelayFailure.Network -> {
                        set(Presence.OFFLINE)
                        // Another relay was taken: the request went there with the others not answered.
                        if (failed() && answered) return
                        if (tries >= 2) throw PeerError(PeerError.Code.OFFLINE, localOnly = localOnly)
                        delay(1000L shl tries)
                    }
                    else -> throw PeerError(PeerError.Code.NOT_TAKEN)
                }
            }
            tries++
            if (tries > 4) throw PeerError(PeerError.Code.OFFLINE, localOnly = localOnly)
        }
    }

    /**
     * Runs [work] by the relay [way] for as long as that is the relay in use: when another is taken meanwhile it is
     * broken off and null given back, so that a relay gone silent does not hold a request to its timeout.
     */
    private suspend fun <T> onWay(way: Way, work: suspend () -> T): T? = coroutineScope {
        val running = async { work() }
        val watch = launch { wayNow.first { it !== way }; running.cancel() }
        try {
            running.await()
        } catch (e: CancellationException) {
            currentCoroutineContext().ensureActive()
            null
        } finally {
            watch.cancel()
        }
    }

    // The poll

    private fun startPolling() = synchronized(lock) {
        if (poll == null && !closed) poll = scope.launch { pollLoop() }
    }

    /** The poll goes on by the relay chosen now: the one waiting on the other is broken off. */
    private fun restartPoll() = synchronized(lock) {
        val running = poll ?: return@synchronized
        poll = if (closed) null else scope.launch { pollLoop() }
        running.cancel()
    }

    private suspend fun pollLoop() {
        val me = currentCoroutineContext()[Job]
        while (!closed) {
            var way = way
            try {
                if (!chosen) { choose(); way = this.way }
                if (!way.opened) way.open()
                announce(way)
                val frames = way.client.receive(Side.PHONE, synchronized(lock) { way.after })
                backoff.reset()
                failures.set(0)
                if (state.value == Presence.OFFLINE || state.value == Presence.CONNECTING) set(Presence.AWAY)
                for (frame in frames) take(frame, way)
            } catch (e: CancellationException) {
                throw e
            } catch (e: RelayFailure.Gone) {
                // The relay was restarted or the room was deleted: opened again, received from 0.
                way.opened = false
                synchronized(lock) { way.after = 0 }
            } catch (e: RelayFailure.Unauthorized) {
                set(Presence.UNPAIRED)
                failAll(PeerError(PeerError.Code.UNPAIRED))
                synchronized(lock) { if (poll === me) poll = null }
                return
            } catch (e: RelayFailure.NotOpened) {
                // The relay was restarted and keeps rooms for the computer to open: tried again, less and less often.
                notOpened(way)
                backoff.waitOnce()
            } catch (e: RelayFailure.OtherVersion) {
                failAll(PeerError(PeerError.Code.APP_TOO_OLD))
                backoff.waitOnce()
            } catch (e: RelayFailure.Busy) {
                delay((minOf(e.retryAfter, 60.0) * 1000).toLong())
            } catch (e: Exception) {
                set(Presence.OFFLINE)
                if (!failed()) backoff.waitOnce()
            }
            synchronized(lock) {
                if (poll !== me) return
                if (waiting.isEmpty() && watchers == 0) {
                    poll = null
                    return
                }
            }
        }
    }

    /**
     * One frame from a relay: a repeated one (its seq already received from that relay) is passed over; one that does
     * not open is dropped and counted; an answer goes to whoever waits for its `re`.
     */
    internal fun take(frame: RelayFrame) = take(frame, way)

    private fun take(frame: RelayFrame, from: Way) {
        synchronized(lock) {
            if (frame.seq <= from.after) return
            from.after = frame.seq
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
        if (opened.head.at("note").at("kind").str == "reading") { checkReading(); return }
        if (opened.head.at("note").at("kind").str == "notice") {
            Notice.of(opened.head.at("note"))?.let { noticed.trySend(it) }
            return
        }
        if (opened.head.at("note").at("kind").str == "unpaired") {
            // The side that reads the note deletes the room (the computer left it for this), on every relay it knows.
            set(Presence.UNPAIRED)
            failAll(PeerError(PeerError.Code.UNPAIRED))
            for (way in listOfNotNull(far, near)) scope.launch { try { way.client.delete() } catch (e: CancellationException) { throw e } catch (_: Exception) {} }
            return
        }
        if (re == null) return
        synchronized(lock) {
            val waiter = waiting[re]
            if (waiter != null) {
                waiter.trySend(opened)
            } else if (opened.head.at("part").isNull && opened.head.at("event").isNull) {
                late[re] = opened
                while (late.size > LATE_MOST) late.remove(late.keys.first())
            }
        }
    }

    /**
     * A relay set up with a key answered that the room is not open, which only the computer may do (a 401 with code
     * `key`): the computer is not there yet. The relay used now owes the room what it lost, sent once it is open.
     */
    private fun notOpened(way: Way) {
        way.opened = false
        synchronized(lock) { way.after = 0 }
        set(Presence.AWAY)
        if (this.way === way) owed = way
    }

    private fun failAll(error: Throwable) {
        val all = synchronized(lock) { waiting.values.toList().also { waiting.clear(); pending.clear() } }
        for (channel in all) channel.close(error)
    }

    // Presence

    private fun startLooking() = synchronized(lock) {
        if (look == null && !closed) look = scope.launch { lookLoop() }
    }

    /** Asks the relay used now when the computer was last seen, every [Timing.lookEveryMs] while someone watches. */
    private suspend fun lookLoop() {
        try {
            while (!closed && synchronized(lock) { watchers > 0 }) {
                look(way)
                delay(timing.lookEveryMs)
            }
        } finally {
            synchronized(lock) { look = null }
        }
    }

    /** Asks [way] once when the computer was last seen, and sets the presence by it. */
    private suspend fun look(way: Way) {
        try {
            if (!way.opened) way.open()
            val (desk, _) = way.client.seen()
            if (state.value != Presence.UNPAIRED) set(if ((desk ?: Double.MAX_VALUE) < timing.hereWithinSeconds) Presence.HERE else Presence.AWAY)
        } catch (e: CancellationException) {
            throw e
        } catch (e: RelayFailure.Gone) {
            way.opened = false
        } catch (e: RelayFailure.Unauthorized) {
            set(Presence.UNPAIRED)
        } catch (e: RelayFailure.NotOpened) {
            set(Presence.AWAY)
        } catch (e: Exception) {
            set(Presence.OFFLINE)
        }
    }

    /**
     * Whether the computer is there now, asked of the relay once (the job that sends the 待发箱 while the app is closed,
     * where no screen watches the presence).
     */
    suspend fun seenNow(): Presence {
        if (closed) return state.value
        try { if (!chosen) choose() } catch (e: CancellationException) { throw e } catch (_: Exception) {}
        look(way)
        return state.value
    }

    private fun set(presence: Presence) {
        if (state.value == Presence.UNPAIRED) return
        state.value = presence
    }

    companion object {
        /** How many failures in a row make the phone choose its relay again. */
        const val FAILURES_MOST = 2

        /** How long a read the computer was too busy for waits before each time it is asked again. */
        val BUSY_WAITS_MS = longArrayOf(300, 600, 1200, 2400)

        /** How many answers that came late are kept for their requests sent again. */
        const val LATE_MOST = 16

        /** The most bytes of a file one frame carries, either way (`remote::PART_MOST`). */
        const val PART_MOST = 256 * 1024

        /** The answer an answer's frames hold: the one frame, or the frame the parts' bytes make together, in order and checked against the hash every part carries. */
        fun whole(frames: List<Frame>): Frame {
            val first = frames.firstOrNull() ?: throw PeerError(PeerError.Code.AWAY)
            val part = first.head.at("part")
            if (part.isNull) return first
            if (frames.last().head.at("part").at("last").bool != true) throw PeerError(PeerError.Code.AWAY)
            var all = ByteArray(0)
            for (frame in frames) {
                val from = frame.head.at("part").at("from").long ?: throw PeerError(PeerError.Code.BROKEN)
                // A part from before what is held: the answer came again from its beginning, by another relay.
                if (from > all.size) throw PeerError(PeerError.Code.BROKEN)
                all = all.copyOf(from.toInt()) + frame.body
            }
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
