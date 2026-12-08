package com.wisp.study.remote

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/** The keys and the sealing against `crates/core/data/remote_vectors.json`, read from the repository as it is. */
class VectorTest {
    private val vectors = parseJson(File(System.getProperty("wisp.vectors")).readBytes())!!

    @Test
    fun theSaltIsThePages() {
        assertEquals(vectors.at("salt").text, RemoteKeys.SALT.toString(Charsets.US_ASCII))
    }

    @Test
    fun everySecretDerivesItsRoomTokenAndKeys() {
        val cases = vectors.at("cases").list
        assertEquals(2, cases.size)
        for (case in cases) {
            val secret = Base64Url.decode(case.at("secret").text)!!
            assertEquals(case.at("secretHex").text, hex(secret))
            val keys = RemoteKeys(secret)
            assertEquals(case.at("room").text, keys.room)
            assertEquals(case.at("relayToken").text, keys.relayToken)
            assertEquals(case.at("keyToDesk").text, hex(keys.toDesk))
            assertEquals(case.at("keyToPhone").text, hex(keys.toPhone))
        }
    }

    @Test
    fun everyFrameOpensReadsAndSealsAgainWithItsNonce() {
        for (case in vectors.at("cases").list) {
            val keys = RemoteKeys(Base64Url.decode(case.at("secret").text)!!)
            for (frame in case.at("frames").list) {
                val to = if (frame.at("to").text == "desk") Side.DESK else Side.PHONE
                val key = if (to == Side.DESK) keys.toDesk else keys.toPhone
                val sealed = unhex(frame.at("sealed").text)
                val plain = Seal.open(sealed, key, keys.room, to)
                assertEquals(frame.at("plain").text, hex(plain))
                val parsed = assertNotNull(Frame.parse(plain)).let { Frame.parse(plain)!! }
                assertEquals(parseJson(frame.at("head").text), parsed.head)
                assertEquals(frame.at("body").text, hex(parsed.body))
                // The head's bytes as the vector gives them, with the body: the same frame.
                assertArrayEquals(plain, Frame.bytes(frame.at("head").text.toByteArray(), unhex(frame.at("body").text)))
                assertEquals(frame.at("sealed").text, hex(Seal.seal(plain, key, keys.room, to, unhex(frame.at("nonce").text))))
            }
        }
    }

    @Test
    fun aFrameDoesNotOpenForTheOtherSideOrWithAByteChanged() {
        val case = vectors.at("cases").at(0)
        val keys = RemoteKeys(Base64Url.decode(case.at("secret").text)!!)
        val sealed = unhex(case.at("frames").at(0).at("sealed").text)
        assertTrue(runCatching { Seal.open(sealed, keys.toDesk, keys.room, Side.PHONE) }.isFailure)
        assertTrue(runCatching { Seal.open(sealed, keys.toPhone, keys.room, Side.DESK) }.isFailure)
        val changed = sealed.copyOf().also { it[20] = (it[20].toInt() xor 1).toByte() }
        assertTrue(runCatching { Seal.open(changed, keys.toDesk, keys.room, Side.DESK) }.isFailure)
        // A fresh nonce each time: two seals of one frame differ and both open.
        val plain = Seal.open(sealed, keys.toDesk, keys.room, Side.DESK)
        val a = Seal.seal(plain, keys.toDesk, keys.room, Side.DESK)
        val b = Seal.seal(plain, keys.toDesk, keys.room, Side.DESK)
        assertTrue(!a.contentEquals(b))
        assertArrayEquals(plain, Seal.open(b, keys.toDesk, keys.room, Side.DESK))
    }

    @Test
    fun relayFramesAreReadAndABrokenAnswerIsNot() {
        val one = byteArrayOf(0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 2, 9, 9)
        val two = byteArrayOf(0, 0x1f, 0, 0, 0, 0, 0, 8, 0, 0, 0, 1, 5)
        val frames = relayFrames(one + two)!!
        assertEquals(listOf(7L, 0x001f000000000008L), frames.map { it.seq })
        assertArrayEquals(byteArrayOf(9, 9), frames[0].bytes)
        assertEquals(null, relayFrames(one.copyOf(13)))
        assertEquals(0, relayFrames(ByteArray(0))!!.size)
        assertEquals(null, Frame.parse(byteArrayOf(0, 0, 0, 9, '{'.code.toByte(), '}'.code.toByte())))
        assertEquals(null, Frame.parse(byteArrayOf(0, 0, 0, 2, '['.code.toByte(), ']'.code.toByte())))
    }
}
