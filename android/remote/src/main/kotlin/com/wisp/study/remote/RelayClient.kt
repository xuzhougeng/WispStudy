package com.wisp.study.remote

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.IOException
import java.net.HttpURLConnection
import java.net.Proxy
import java.net.URI

/** One HTTP request as the relay's client makes it. */
class HttpRequest(val method: String, val url: String, val headers: Map<String, String>, val body: ByteArray?, val timeoutMs: Int)

class HttpResponse(val status: Int, val headers: Map<String, String>, val body: ByteArray)

/** Where requests go: the network ([UrlHttp]), or a relay played in memory in the tests. Throws [IOException] when the request did not reach the relay or its answer did not come back. */
fun interface Http {
    suspend fun send(request: HttpRequest): HttpResponse
}

/**
 * HTTP over `HttpURLConnection` (OkHttp underneath on Android), one request a connection as the relay answers them.
 * A request whose coroutine is cancelled is broken off: the connection is closed under the blocked read.
 */
class UrlHttp(private val userAgent: String = "WispStudy-Android") : Http {
    override suspend fun send(request: HttpRequest): HttpResponse = withContext(Dispatchers.IO) {
        val uri = URI(request.url)
        // A relay on the local network is reached directly: a proxy of the system could not reach it.
        val connection = (if (Relays.isLocal(uri.host ?: "")) uri.toURL().openConnection(Proxy.NO_PROXY) else uri.toURL().openConnection()) as HttpURLConnection
        coroutineScope {
            val guard = launch { try { awaitCancellation() } finally { connection.disconnect() } }
            try {
                connection.requestMethod = request.method
                connection.connectTimeout = 15_000
                connection.readTimeout = request.timeoutMs
                connection.useCaches = false
                connection.instanceFollowRedirects = false
                connection.setRequestProperty("User-Agent", userAgent)
                connection.setRequestProperty("Connection", "close")
                for ((name, value) in request.headers) connection.setRequestProperty(name, value)
                if (request.body != null) {
                    connection.doOutput = true
                    connection.setFixedLengthStreamingMode(request.body.size)
                    connection.outputStream.use { it.write(request.body) }
                }
                val status = connection.responseCode
                val stream = if (status >= 400) connection.errorStream else connection.inputStream
                val body = stream?.use { it.readBytes() } ?: ByteArray(0)
                val headers = connection.headerFields.filterKeys { it != null }.mapKeys { it.key.lowercase() }.mapValues { it.value.firstOrNull() ?: "" }
                HttpResponse(status, headers, body)
            } finally {
                guard.cancel()
                connection.disconnect()
            }
        }
    }
}

/** What went wrong with a request to the relay (docs/dev/mobile.md, "The relay's wire"). */
sealed class RelayFailure : Exception() {
    /** 404: the relay does not know the room (it was restarted, or the room was deleted). */
    object Gone : RelayFailure()
    /** 401: another token holds the room. */
    object Unauthorized : RelayFailure()
    /**
     * 401 with code `key`, to a `PUT` for a room the relay does not hold: the relay was set up with a key, which only
     * the computer has, so the room is opened by the computer. Not the end of a pairing: the computer is not there yet.
     */
    object NotOpened : RelayFailure()
    /** 429 or 503: try again after this many seconds. */
    class Busy(val retryAfter: Double) : RelayFailure()
    /** 413: a frame above `FRAME_MOST`. */
    object TooLarge : RelayFailure()
    /** 426: the relay speaks another version of its wire. */
    class OtherVersion(val said: String) : RelayFailure()
    /** Another status, or an answer that is not what the wire says. */
    class Unexpected(val status: Int) : RelayFailure()
    /** The request did not reach the relay or its answer did not come back. */
    class Network(override val cause: Throwable?) : RelayFailure()
}

/** The relay's requests, with `Wisp-Relay: 1` and the room's bearer token. It reads nothing of what it carries. */
class RelayClient(base: String, val room: String, private val token: String, private val http: Http) {
    private val base = base.trimEnd('/')

    companion object {
        const val WIRE_VERSION = "1"
        /** The longest a `GET` waits on the relay for a frame. */
        const val LONGEST_WAIT = 25
        /** How soon the computer's own relay must answer `GET /` for the phone to take it (`remote::NEAR_WITHIN`). */
        const val NEAR_WITHIN_MS = 1_500L

        /** `GET /`: whether a relay of Wisp Study answers at `base` within `withinMs`. Needs neither header nor token. */
        suspend fun greet(http: Http, base: String, withinMs: Long = NEAR_WITHIN_MS): Boolean = withTimeoutOrNull(withinMs) {
            try {
                val response = http.send(HttpRequest("GET", base.trimEnd('/') + "/", emptyMap(), null, withinMs.toInt()))
                response.status == 200 && parseJson(response.body).at("relay").str == "wisp-study"
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (_: Exception) {
                false
            }
        } ?: false
    }

    private fun url(tail: String, query: String = ""): String =
        "$base/v1/rooms/$room" + (if (tail.isEmpty()) "" else "/$tail") + (if (query.isEmpty()) "" else "?$query")

    private suspend fun send(method: String, url: String, body: ByteArray? = null, timeoutMs: Int = 30_000): HttpResponse {
        val headers = buildMap {
            put("Wisp-Relay", WIRE_VERSION)
            put("Authorization", "Bearer $token")
            if (body != null) put("Content-Type", "application/octet-stream")
        }
        val response = try {
            http.send(HttpRequest(method, url, headers, body, timeoutMs))
        } catch (e: IOException) {
            throw RelayFailure.Network(e)
        }
        return when (response.status) {
            200, 204 -> response
            404 -> throw RelayFailure.Gone
            401 -> throw if (parseJson(response.body).at("code").str == "key") RelayFailure.NotOpened else RelayFailure.Unauthorized
            413 -> throw RelayFailure.TooLarge
            426 -> throw RelayFailure.OtherVersion(response.body.toString(Charsets.UTF_8))
            429, 503 -> {
                val after = parseJson(response.body).at("retryAfter").double ?: response.headers["retry-after"]?.toDoubleOrNull() ?: 5.0
                throw RelayFailure.Busy(after)
            }
            else -> throw RelayFailure.Unexpected(response.status)
        }
    }

    /** `PUT /v1/rooms/<room>`: opens the room, or checks the token of the one there; [RelayFailure.NotOpened] when only the computer may open it. */
    suspend fun open() { send("PUT", url("")) }

    /** `POST /v1/rooms/<room>/<side>`: one sealed frame for `side`; answers its seq. */
    suspend fun post(to: Side, sealed: ByteArray): Long = parseJson(send("POST", url(to.wire), sealed).body).at("seq").long ?: 0

    /** `GET /v1/rooms/<room>/<side>?after=&wait=`: forgets the frames up to `after` and answers those after it, waiting up to `wait` seconds for one. */
    suspend fun receive(side: Side, after: Long, wait: Int = LONGEST_WAIT): List<RelayFrame> {
        val response = send("GET", url(side.wire, "after=$after&wait=$wait"), timeoutMs = (wait + 15) * 1000)
        if (response.status == 204) return emptyList()
        return relayFrames(response.body) ?: throw RelayFailure.Unexpected(response.status)
    }

    /** `GET /v1/rooms/<room>`: seconds since each side was seen, null for a side never seen. */
    suspend fun seen(): Pair<Double?, Double?> {
        val json = parseJson(send("GET", url("")).body)
        return json.at("desk").double to json.at("phone").double
    }

    /** `DELETE /v1/rooms/<room>`: the room and what waits in it are gone. */
    suspend fun delete() { send("DELETE", url("")) }
}

/** Waits between tries when the relay cannot be reached: 1 s doubling to 60 s; a network that comes back ends the wait. */
class Backoff(private val firstMs: Long = 1_000, private val mostMs: Long = 60_000) {
    private val lock = Mutex()
    private var next = firstMs
    @Volatile private var woken = CompletableDeferred<Unit>()

    suspend fun reset() = lock.withLock { next = firstMs }

    suspend fun waitOnce() {
        val wait = lock.withLock { next.also { next = minOf(next * 2, mostMs) } }
        val wake = woken
        withTimeoutOrNull(wait) { wake.await() }
    }

    /** Ends the present wait at once. */
    fun wake() {
        val old = woken
        woken = CompletableDeferred()
        old.complete(Unit)
    }
}
