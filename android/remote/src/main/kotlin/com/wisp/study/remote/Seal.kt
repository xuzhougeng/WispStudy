package com.wisp.study.remote

import kotlinx.serialization.json.JsonObject
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * What a pairing's secret gives, by HKDF-SHA256 with the salt `wisp-study-remote-v1`
 * (docs/dev/mobile.md, "Pairing and keys").
 */
class RemoteKeys(secret: ByteArray) {
    /** The room's id on the relay: 32 lowercase hex digits. */
    val room: String = hex(Hkdf.sha256(secret, SALT, "room", 16))
    /** The bearer token both sides show the relay: base64url without padding. */
    val relayToken: String = Base64Url.encode(Hkdf.sha256(secret, SALT, "relay-token", 32))
    /** The key of frames the phone sends. */
    val toDesk: ByteArray = Hkdf.sha256(secret, SALT, "to-desk", 32)
    /** The key of frames the computer sends. */
    val toPhone: ByteArray = Hkdf.sha256(secret, SALT, "to-phone", 32)

    companion object {
        val SALT = "wisp-study-remote-v1".toByteArray(Charsets.US_ASCII)
    }
}

object Hkdf {
    /** RFC 5869 with HMAC-SHA256: extract with the salt, expand with the info to `length` bytes. */
    fun sha256(ikm: ByteArray, salt: ByteArray, info: String, length: Int): ByteArray {
        val extract = Mac.getInstance("HmacSHA256").apply { init(SecretKeySpec(salt, "HmacSHA256")) }.doFinal(ikm)
        val mac = Mac.getInstance("HmacSHA256").apply { init(SecretKeySpec(extract, "HmacSHA256")) }
        val out = ByteArray(length)
        var block = ByteArray(0)
        var at = 0
        var counter = 1
        while (at < length) {
            mac.update(block)
            mac.update(info.toByteArray(Charsets.UTF_8))
            mac.update(counter.toByte())
            block = mac.doFinal()
            val n = minOf(block.size, length - at)
            System.arraycopy(block, 0, out, at, n)
            at += n
            counter++
        }
        return out
    }
}

enum class Side(val wire: String) { DESK("desk"), PHONE("phone") }

/**
 * ChaCha20-Poly1305 (RFC 8439) of a frame: 12 bytes of nonce, the ciphertext, 16 bytes of tag; the associated data
 * is `<room>:<to>` in ASCII. The platform's own cipher: Android has it from API 28 (Conscrypt), the JVM from 11.
 */
object Seal {
    private val random = SecureRandom()

    private fun cipher(): Cipher {
        // The JVM names it one way, Android's Conscrypt the other.
        for (name in listOf("ChaCha20-Poly1305", "ChaCha20/Poly1305/NoPadding")) {
            try { return Cipher.getInstance(name) } catch (_: Exception) {}
        }
        throw IllegalStateException("ChaCha20-Poly1305 is not available")
    }

    fun seal(plain: ByteArray, key: ByteArray, room: String, to: Side, nonce: ByteArray? = null): ByteArray {
        val iv = nonce ?: ByteArray(12).also(random::nextBytes)
        require(iv.size == 12)
        val c = cipher()
        c.init(Cipher.ENCRYPT_MODE, SecretKeySpec(key, "ChaCha20"), IvParameterSpec(iv))
        c.updateAAD("$room:${to.wire}".toByteArray(Charsets.US_ASCII))
        return iv + c.doFinal(plain)
    }

    /** The plain bytes, or an exception when the frame does not open (another key, a changed byte). */
    fun open(sealed: ByteArray, key: ByteArray, room: String, to: Side): ByteArray {
        require(sealed.size >= 12 + 16)
        val c = cipher()
        c.init(Cipher.DECRYPT_MODE, SecretKeySpec(key, "ChaCha20"), IvParameterSpec(sealed.copyOfRange(0, 12)))
        c.updateAAD("$room:${to.wire}".toByteArray(Charsets.US_ASCII))
        return c.doFinal(sealed, 12, sealed.size - 12)
    }
}

/** An opened frame: a `u32` (big-endian) length of its head, the head (UTF-8 JSON), then a body of raw bytes. */
class Frame(val head: JsonObject, val body: ByteArray = ByteArray(0)) {
    fun bytes(): ByteArray = bytes(head.encoded().toByteArray(Charsets.UTF_8), body)

    companion object {
        /** The newest `v` this app reads. */
        const val VERSION = 1

        fun bytes(head: ByteArray, body: ByteArray): ByteArray =
            ByteBuffer.allocate(4 + head.size + body.size).putInt(head.size).put(head).put(body).array()

        /** Null for bytes that are not a frame: too short, a length past the end, a head that is not a JSON object. */
        fun parse(bytes: ByteArray): Frame? {
            if (bytes.size < 4) return null
            val length = ByteBuffer.wrap(bytes, 0, 4).int.toLong() and 0xffffffffL
            if (length > bytes.size - 4) return null
            val head = parseJson(bytes.copyOfRange(4, 4 + length.toInt())) as? JsonObject ?: return null
            return Frame(head, bytes.copyOfRange(4 + length.toInt(), bytes.size))
        }
    }
}

/** One frame of a relay's answer to a `GET`: its seq (opaque, increasing, below 2^53) and its sealed bytes. */
class RelayFrame(val seq: Long, val bytes: ByteArray)

/** The frames of a relay's answer to a `GET`: for each, a `u64` seq and a `u32` length (both big-endian), then the bytes. Null when the bytes end inside a frame. */
fun relayFrames(data: ByteArray): List<RelayFrame>? {
    val out = ArrayList<RelayFrame>()
    val buffer = ByteBuffer.wrap(data)
    while (buffer.hasRemaining()) {
        if (buffer.remaining() < 12) return null
        val seq = buffer.long
        val length = buffer.int.toLong() and 0xffffffffL
        if (buffer.remaining() < length) return null
        val bytes = ByteArray(length.toInt())
        buffer.get(bytes)
        out.add(RelayFrame(seq, bytes))
    }
    return out
}

fun sha256Hex(data: ByteArray): String = hex(MessageDigest.getInstance("SHA-256").digest(data))

fun hex(bytes: ByteArray): String = bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }

fun unhex(text: String): ByteArray = ByteArray(text.length / 2) { text.substring(it * 2, it * 2 + 2).toInt(16).toByte() }

private val idRandom = SecureRandom()

/** The lowercase hex digits of random bytes: request ids (16 bytes, 32 digits) and the phone's device id. */
fun randomHex(bytes: Int = 16): String = hex(ByteArray(bytes).also(idRandom::nextBytes))

object Base64Url {
    fun encode(data: ByteArray): String = java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(data)

    /** Null for anything but base64url without padding. */
    fun decode(text: String): ByteArray? {
        if (text.any { it == '+' || it == '/' || it == '=' }) return null
        return try { java.util.Base64.getUrlDecoder().decode(text) } catch (_: IllegalArgumentException) { null }
    }
}
