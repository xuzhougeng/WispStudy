package com.wisp.study.remote

import kotlinx.coroutines.delay
import java.io.IOException
import java.nio.ByteBuffer

/**
 * The relay of docs/dev/mobile.md played in memory, with a desk answering in it: rooms opened by `PUT` and checked by
 * their token, frames queued by side with seqs as the relay numbers them, `after` forgetting what was received, 204
 * when nothing came, 404 for a room it does not know. Faults are switched on by the tests: a lost answer, a frame
 * delivered again, a post lost on the network, a busy relay, a restart that forgets every room.
 */
class FakeRelay(secret: ByteArray, var desk: (Frame) -> List<Frame>) : Http {
    val keys = RemoteKeys(secret)

    private class Room(val token: String, opened: Long) {
        val queues = mutableMapOf("desk" to mutableListOf<RelayFrame>(), "phone" to mutableListOf<RelayFrame>())
        /** The second the room was opened times 2^20, plus 1 (`SEQ_BITS`): never small. */
        val next = (opened shl 20).let { mutableMapOf("desk" to it + 1, "phone" to it + 1) }
    }

    /** The second a room is opened in. A real relay takes longer than a second to start again, so a room opened anew numbers past the old one's seqs; here each opening is a second later. */
    private var clock = System.currentTimeMillis() / 1000

    private val lock = Any()
    private val rooms = HashMap<String, Room>()
    private val log = mutableListOf<String>()
    private val asked = mutableListOf<kotlinx.serialization.json.JsonObject>()
    private var delivered = listOf<RelayFrame>()

    /** The next `GET` of the phone's frames is answered and then lost on the way (the frames stay unreceived). */
    @Volatile var loseNextAnswer = false
    /** The next `GET` also gives the frames already received (a relay that delivers again). */
    @Volatile var repeatNext = false
    /** How many `POST`s fail on the network before one goes through. */
    @Volatile var failPosts = 0
    /** So many of the next requests are answered 503 with `retryAfter`, as a full relay answers. */
    @Volatile var busyNext = 0
    /** Every request is lost on the network, as when the relay is down. */
    @Volatile var down = false
    @Volatile var deskSeen: Double? = 3.0
    /** Every `POST` hangs unanswered, as on a relay gone silent. */
    @Volatile var silentPosts = false
    /** How long `GET /` takes to answer. */
    @Volatile var greetDelayMs = 0L
    /** The relay's key: when set, only a `PUT` that carries it opens a room; others are answered 401 with code `key`. */
    @Volatile var key: String? = null
    /** Whether every `GET` asked to wait 25 seconds. */
    @Volatile var badWait = false

    fun restart() = synchronized(lock) { rooms.clear() }
    fun roomExists() = synchronized(lock) { rooms.containsKey(keys.room) }
    /** The computer opens the room, with the relay's key, as it does on its `PUT`s. */
    fun deskOpens() = deskOpensAs(keys.relayToken)
    fun deskOpensAs(token: String) = synchronized(lock) { rooms.getOrPut(keys.room) { Room(token, clock++) }; Unit }
    val requests: List<String> get() = synchronized(lock) { log.toList() }
    val heads: List<kotlinx.serialization.json.JsonObject> get() = synchronized(lock) { asked.toList() }

    /** Sends a frame from the desk by itself (a note). */
    fun deskSays(frame: Frame) = synchronized(lock) { enqueue(frame) }

    private fun enqueue(frame: Frame) {
        val room = rooms[keys.room] ?: return
        val seq = room.next.getValue("phone")
        room.next["phone"] = seq + 1
        room.queues.getValue("phone") += RelayFrame(seq, Seal.seal(frame.bytes(), keys.toPhone, keys.room, Side.PHONE))
    }

    override suspend fun send(request: HttpRequest): HttpResponse {
        if (down) throw IOException("the relay is down")
        val path = request.url.substringAfter("://").substringAfter('/', "").substringBefore('?')
        val parts = path.split('/').filter { it.isNotEmpty() }
        // `GET /` needs neither header nor token: whether a relay is there.
        if (request.method == "GET" && parts.isEmpty()) {
            delay(greetDelayMs)
            return HttpResponse(200, emptyMap(), "{\"relay\":\"wisp-study\",\"version\":1,\"key\":${key != null}}".toByteArray())
        }
        synchronized(lock) { log += "${request.method} /${parts.joinToString("/")}" }
        if (request.headers["Wisp-Relay"] != "1") return HttpResponse(426, emptyMap(), "Wisp-Relay 1 only".toByteArray())
        if (synchronized(lock) { if (busyNext > 0) { busyNext--; true } else false }) {
            return HttpResponse(503, mapOf("retry-after" to "0"), "{\"error\":\"中转服务器正忙，请稍后再试。\",\"retryAfter\":0}".toByteArray())
        }
        val token = request.headers["Authorization"]?.removePrefix("Bearer ") ?: ""
        val roomAt = parts.indexOf("rooms") + 1
        if (roomAt == 0 || roomAt >= parts.size) return HttpResponse(404, emptyMap(), ByteArray(0))
        val roomId = parts[roomAt]
        val side = parts.getOrNull(roomAt + 1)

        if (request.method == "PUT" && side == null) {
            return synchronized(lock) {
                val existing = rooms[roomId]
                if (existing != null && existing.token != token) HttpResponse(401, emptyMap(), ByteArray(0))
                // A relay with a key opens a room only for the computer, which sends the key.
                else if (existing == null && key != null && request.headers["Wisp-Relay-Key"] != key) {
                    HttpResponse(401, emptyMap(), "{\"error\":\"这个中转服务器只为电脑开房间。\",\"code\":\"key\"}".toByteArray())
                } else {
                    if (existing == null) rooms[roomId] = Room(token, clock++)
                    HttpResponse(200, emptyMap(), "{\"room\":\"$roomId\"}".toByteArray())
                }
            }
        }
        val room = synchronized(lock) { rooms[roomId] } ?: return HttpResponse(404, emptyMap(), ByteArray(0))
        if (room.token != token) return HttpResponse(401, emptyMap(), ByteArray(0))

        return when (request.method to side) {
            "DELETE" to null -> { synchronized(lock) { rooms.remove(roomId) }; HttpResponse(204, emptyMap(), ByteArray(0)) }
            "GET" to null -> HttpResponse(200, emptyMap(), "{\"desk\":${deskSeen ?: "null"},\"phone\":0}".toByteArray())
            "POST" to "desk" -> {
                if (synchronized(lock) { if (failPosts > 0) { failPosts--; true } else false }) throw IOException("lost on the way")
                // A relay gone silent: the post is taken and never answered.
                if (silentPosts) kotlinx.coroutines.awaitCancellation()
                val frame = try { Frame.parse(Seal.open(request.body!!, keys.toDesk, keys.room, Side.DESK)) } catch (_: Exception) { null }
                if (frame != null) {
                    synchronized(lock) { asked += frame.head }
                    val answers = desk(frame)
                    synchronized(lock) { answers.forEach(::enqueue) }
                }
                HttpResponse(200, emptyMap(), "{\"seq\":1}".toByteArray())
            }
            "GET" to "phone" -> {
                val query = request.url.substringAfter('?', "").split('&').associate { it.substringBefore('=') to it.substringAfter('=') }
                val after = query["after"]?.toLongOrNull() ?: 0
                if (query["wait"] != "25") badWait = true
                // Waits a little for a frame, as the relay waits up to `wait` seconds (shortened for the tests).
                for (i in 0 until 15) {
                    val any = synchronized(lock) {
                        val r = rooms[roomId] ?: return@synchronized false
                        r.queues.getValue("phone").removeAll { it.seq <= after }
                        r.queues.getValue("phone").isNotEmpty()
                    }
                    if (any) break
                    delay(20)
                }
                // A relay that went down while the request waited never answers it.
                if (down) throw IOException("the relay is down")
                val answer = synchronized(lock) {
                    val r = rooms[roomId] ?: return@synchronized HttpResponse(404, emptyMap(), ByteArray(0))
                    var frames = r.queues.getValue("phone").toList()
                    if (repeatNext) { repeatNext = false; frames = delivered + frames }
                    if (frames.isEmpty()) return@synchronized HttpResponse(204, emptyMap(), ByteArray(0))
                    delivered = r.queues.getValue("phone").toList()
                    val out = ByteBuffer.allocate(frames.sumOf { 12 + it.bytes.size })
                    for (f in frames) out.putLong(f.seq).putInt(f.bytes.size).put(f.bytes)
                    HttpResponse(200, emptyMap(), out.array())
                }
                if (loseNextAnswer && answer.status == 200) { loseNextAnswer = false; throw IOException("the answer was lost") }
                answer
            }
            else -> HttpResponse(400, emptyMap(), ByteArray(0))
        }
    }
}
