package com.wisp.study.remote

import java.io.ByteArrayOutputStream
import java.net.URI

/**
 * `wisp-study://open?library=…&paper=…&page=…&file=…&quote=…`: where a citation in an answer points (`remote::shown`),
 * or `&figure=…` for a figure of the 图片库. Read as `openlink::parse` reads it: `%XX` and `+` undone, a library and a
 * paper or a figure required.
 */
data class OpenLink(
    val library: String,
    val paper: String = "",
    /** From 1; 0 when the link names no page. */
    val page: Int = 0,
    /** The PDF's id, as `get_paper` gives a file; empty for the paper's first PDF. */
    val file: String = "",
    val quote: String = "",
    val figure: String = "",
) {
    val address: String
        get() {
            val parts = mutableListOf("library=${percentEncode(library)}")
            if (paper.isNotEmpty()) parts += "paper=${percentEncode(paper)}"
            if (page > 0) parts += "page=$page"
            if (file.isNotEmpty()) parts += "file=${percentEncode(file)}"
            if (quote.isNotEmpty()) parts += "quote=${percentEncode(quote)}"
            if (figure.isNotEmpty()) parts += "figure=${percentEncode(figure)}"
            return "wisp-study://open?" + parts.joinToString("&")
        }

    companion object {
        fun parse(address: String): OpenLink? {
            val query = schemeQuery(address, "open", plusIsSpace = true) ?: return null
            val link = OpenLink(
                library = query["library"] ?: "",
                paper = query["paper"] ?: "",
                page = query["page"]?.trim()?.toIntOrNull() ?: 0,
                file = query["file"] ?: "",
                quote = query["quote"] ?: "",
                figure = query["figure"] ?: "",
            )
            if (link.library.isBlank() || (link.paper.isBlank() && link.figure.isBlank())) return null
            return link
        }
    }
}

/**
 * `wisp-study://pair?relay=…&secret=…&name=…[&near=…]`, the link the computer shows as a QR code. [near] is the relay
 * the computer runs itself on the local network (step 5, "Two relays"); one this app may not reach is passed over and
 * the link still pairs by [relay]. A parameter this app does not know is passed over.
 */
data class PairingLink(val relay: String, val secret: ByteArray, val name: String, val near: String? = null) {
    enum class Problem {
        /** Not a pairing link at all. */
        NOT_A_LINK,
        /** The secret is not 32 bytes of base64url. */
        BAD_SECRET,
        /** The relay is not an address this app may reach: `https`, or plain `http` only on the local network. */
        BAD_RELAY,
    }

    sealed class Read {
        data class Ok(val link: PairingLink) : Read()
        data class Bad(val problem: Problem) : Read()
    }

    override fun equals(other: Any?): Boolean = other is PairingLink && relay == other.relay && secret.contentEquals(other.secret) && name == other.name && near == other.near
    override fun hashCode(): Int = relay.hashCode() * 31 + secret.contentHashCode()

    companion object {
        fun parse(text: String): Read {
            val query = schemeQuery(text.trim(), "pair", plusIsSpace = false) ?: return Read.Bad(Problem.NOT_A_LINK)
            val secret = query["secret"]?.let(Base64Url::decode)
            if (secret == null || secret.size != 32) return Read.Bad(Problem.BAD_SECRET)
            val relay = query["relay"] ?: return Read.Bad(Problem.BAD_RELAY)
            if (!Relays.allowed(relay)) return Read.Bad(Problem.BAD_RELAY)
            val near = query["near"]?.takeIf(Relays::allowed)?.trimEnd('/')
            return Read.Ok(PairingLink(relay.trimEnd('/'), secret, query["name"] ?: "", near))
        }
    }
}

/** Which relay addresses the app goes to. The frames are sealed either way; `https` keeps who talks to whom from the network in between. */
object Relays {
    /** `https` anywhere; plain `http` only to a host on the local network: a private or loopback address, a `.local` name. */
    fun allowed(address: String): Boolean {
        val uri = try { URI(address) } catch (_: Exception) { return false }
        val host = uri.host?.lowercase() ?: return false
        if (uri.rawQuery != null || uri.rawFragment != null || uri.userInfo != null) return false
        return when (uri.scheme?.lowercase()) {
            "https" -> true
            "http" -> isLocal(host)
            else -> false
        }
    }

    /**
     * A host on this network: `localhost`, a `.local` name (mDNS), or an address literal that is private (10/8,
     * 172.16/12, 192.168/16, which takes in the emulator's 10.0.2.2), loopback, link-local or a unique-local IPv6 one.
     * Decided from the address as written, with no lookup.
     */
    fun isLocal(host: String): Boolean {
        val h = host.trim('[', ']').lowercase()
        if (h == "localhost" || h.endsWith(".local")) return true
        val v4 = h.split('.')
        if (v4.size == 4 && v4.all { p -> p.isNotEmpty() && p.length <= 3 && p.all(Char::isDigit) && p.toInt() <= 255 }) {
            val (a, b) = v4[0].toInt() to v4[1].toInt()
            return a == 10 || a == 127 || (a == 172 && b in 16..31) || (a == 192 && b == 168) || (a == 169 && b == 254)
        }
        if (h.contains(':')) {
            if (h == "::1") return true
            val first = h.substringBefore(':').toIntOrNull(16) ?: return false
            return (first and 0xfe00) == 0xfc00 || (first and 0xffc0) == 0xfe80
        }
        return false
    }
}

/**
 * The query of `wisp-study://<host>?…` as names and values, or null for another address. An `open` link's `+` is a
 * space, as the desktop's `openlink::decode` reads it; a pairing link's is itself (docs/dev/mobile.md, "Pairing and
 * keys"). Neither side writes a bare `+`.
 */
internal fun schemeQuery(address: String, host: String, plusIsSpace: Boolean): Map<String, String>? {
    val prefix = "wisp-study:"
    if (address.length <= prefix.length || !address.substring(0, prefix.length).equals(prefix, ignoreCase = true)) return null
    val rest = address.substring(prefix.length).trimStart('/')
    val question = rest.indexOf('?')
    val head = if (question >= 0) rest.substring(0, question) else rest
    val query = if (question >= 0) rest.substring(question + 1) else ""
    if (!head.trim('/').equals(host, ignoreCase = true)) return null
    val values = LinkedHashMap<String, String>()
    for (pair in query.substringBefore('#').split('&')) {
        if (pair.isEmpty()) continue
        val key = pair.substringBefore('=')
        val raw = if (pair.contains('=')) pair.substringAfter('=') else ""
        val value = percentDecode(if (plusIsSpace) raw.replace('+', ' ') else raw) ?: continue
        values[key] = value
    }
    return values
}

/** `%XX` undone as UTF-8; null for a broken escape or bytes that are not UTF-8. */
fun percentDecode(text: String): String? {
    val out = ByteArrayOutputStream()
    var i = 0
    while (i < text.length) {
        val c = text[i]
        if (c == '%') {
            if (i + 2 >= text.length) return null
            val byte = text.substring(i + 1, i + 3).toIntOrNull(16) ?: return null
            out.write(byte)
            i += 3
        } else {
            out.write(c.toString().toByteArray(Charsets.UTF_8))
            i++
        }
    }
    val bytes = out.toByteArray()
    val decoder = Charsets.UTF_8.newDecoder()
    return try { decoder.decode(java.nio.ByteBuffer.wrap(bytes)).toString() } catch (_: Exception) { null }
}

/** Percent-encodes everything but the unreserved characters of RFC 3986, as UTF-8 with upper-case hex. */
fun percentEncode(text: String): String {
    val out = StringBuilder()
    for (b in text.toByteArray(Charsets.UTF_8)) {
        val c = (b.toInt() and 0xff).toChar()
        if (c in 'A'..'Z' || c in 'a'..'z' || c in '0'..'9' || c == '-' || c == '.' || c == '_' || c == '~') out.append(c)
        else out.append('%').append("%02X".format(b.toInt() and 0xff))
    }
    return out.toString()
}
