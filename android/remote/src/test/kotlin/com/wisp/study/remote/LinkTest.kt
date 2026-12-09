package com.wisp.study.remote

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import kotlinx.coroutines.runBlocking
import org.junit.Test

class LinkTest {
    private val secret = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"

    private fun ok(text: String) = (PairingLink.parse(text) as PairingLink.Read.Ok).link
    private fun bad(text: String) = (PairingLink.parse(text) as PairingLink.Read.Bad).problem

    @Test
    fun aPairingLinkAsTheComputerWritesIt() {
        val link = ok("wisp-study://pair?relay=https%3A%2F%2Frelay.example.org%2Fwisp&secret=$secret&name=%E4%B9%A6%E6%88%BF%E7%9A%84%20Mac")
        assertEquals("https://relay.example.org/wisp", link.relay)
        assertEquals(32, link.secret.size)
        assertEquals("书房的 Mac", link.name)
    }

    @Test
    fun unknownParametersArePassedOverAndPlusIsItself() {
        val link = ok("WISP-STUDY:pair?near=http%3A%2F%2F192.168.1.4%3A4879&relay=https%3A%2F%2Fr.example&secret=$secret&name=A+B&later=1")
        assertEquals("https://r.example", link.relay)
        assertEquals("A+B", link.name)
        assertEquals("http://192.168.1.4:4879", link.near)
    }

    @Test
    fun theComputersOwnRelayIsReadAndOneThatMayNotBeReachedIsPassedOver() {
        assertNull(ok("wisp-study://pair?relay=https%3A%2F%2Fr.example&secret=$secret&name=A").near)
        assertEquals("http://Mac.local:4880", ok("wisp-study://pair?relay=https%3A%2F%2Fr.example&secret=$secret&name=A&near=http%3A%2F%2FMac.local%3A4880%2F").near)
        val far = ok("wisp-study://pair?relay=https%3A%2F%2Fr.example&secret=$secret&name=A&near=http%3A%2F%2Fexample.org%3A4880")
        assertNull("plain http off the local network is passed over", far.near)
        assertEquals("the link still pairs by its relay", "https://r.example", far.relay)
    }

    @Test
    fun whatIsNotAPairingLink() {
        assertEquals(PairingLink.Problem.NOT_A_LINK, bad("https://example.org"))
        assertEquals(PairingLink.Problem.NOT_A_LINK, bad("wisp-study://open?library=L&paper=P"))
        assertEquals(PairingLink.Problem.BAD_SECRET, bad("wisp-study://pair?relay=https%3A%2F%2Fr.example&secret=AAEC"))
        assertEquals(PairingLink.Problem.BAD_SECRET, bad("wisp-study://pair?relay=https%3A%2F%2Fr.example&secret=${secret.replace('A', '+')}"))
        assertEquals(PairingLink.Problem.BAD_RELAY, bad("wisp-study://pair?relay=ftp%3A%2F%2Fr.example&secret=$secret"))
        assertEquals(PairingLink.Problem.BAD_RELAY, bad("wisp-study://pair?secret=$secret"))
    }

    @Test
    fun plainHttpOnlyOnTheLocalNetwork() {
        for (relay in listOf("http://127.0.0.1:4879", "http://10.0.2.2:4879", "http://192.168.1.20:4879", "http://172.20.0.3", "http://mac-mini.local:4879", "http://[fd12::1]:4879", "http://[fe80::1]", "http://localhost:4879")) {
            assertTrue(relay, Relays.allowed(relay))
        }
        for (relay in listOf("http://relay.example.org", "http://8.8.8.8", "http://172.32.0.1", "http://192.169.0.1", "http://[2001:db8::1]", "http://10.0.0.1.example.com", "javascript:alert(1)")) {
            assertFalse(relay, Relays.allowed(relay))
        }
        assertTrue(Relays.allowed("https://relay.example.org"))
        assertEquals(PairingLink.Problem.BAD_RELAY, bad("wisp-study://pair?relay=http%3A%2F%2Frelay.example.org&secret=$secret"))
        assertEquals("http://10.0.2.2:4879", ok("wisp-study://pair?relay=http%3A%2F%2F10.0.2.2%3A4879&secret=$secret").relay)
    }

    @Test
    fun anOpenLinkReadsAsTheDesktopWritesIt() {
        val link = OpenLink.parse("wisp-study://open?library=L-1&paper=P-2&page=5&file=R-3&quote=Cells+were%20clustered%E2%80%A6")!!
        assertEquals(OpenLink("L-1", "P-2", 5, "R-3", "Cells were clustered…"), link)
        assertEquals(link, OpenLink.parse(link.address))
        assertEquals("wisp-study://open?library=%E6%A0%B9&paper=P&quote=a%2Bb%20c", OpenLink("根", "P", quote = "a+b c").address)
        assertEquals("F-1", OpenLink.parse("wisp-study://open?library=L&figure=F-1")!!.figure)
        assertNull(OpenLink.parse("wisp-study://open?library=L"))
        assertNull(OpenLink.parse("wisp-study://open?paper=P"))
        assertNull(OpenLink.parse("wisp-study://open?library=L&paper=%E4%B9"))
    }

    @Test
    fun theUpdateIsTheHighestAndroidTagWithItsApk() = runBlocking {
        val tags = """[{"ref":"refs/tags/android-v0.1.0"},{"ref":"refs/tags/android-v0.10.0"},{"ref":"refs/tags/android-v0.9.2"},
            {"ref":"refs/tags/android-v0.11.0-rc1"},{"ref":"refs/tags/android-v"},{"ref":"refs/tags/v9.9.9"},{"ref":7}]"""
        assertEquals(listOf("0.10.0", "0.9.2", "0.1.0"), Update.versions(tags))
        assertEquals(emptyList<String>(), Update.versions("""{"message":"Not Found"}"""))
        assertEquals(emptyList<String>(), Update.versions("<html>"))
        val release = Update.release("0.10.0")
        assertEquals("https://github.com/xuzhougeng/WispStudy/releases/tag/android-v0.10.0", release.url)
        assertEquals("https://github.com/xuzhougeng/WispStudy/releases/download/android-v0.10.0/WispStudy-0.10.0.apk", release.apk)

        val asked = mutableListOf<String>()
        fun github(published: Set<String>, tagsStatus: Int = 200) = Http { request ->
            asked += "${request.method} ${request.url}"
            when {
                request.url == Update.TAGS_URL -> HttpResponse(tagsStatus, emptyMap(), tags.toByteArray())
                request.method == "HEAD" && published.any { request.url.endsWith("/WispStudy-$it.apk") } -> HttpResponse(302, mapOf("location" to "https://objects.githubusercontent.com/x"), ByteArray(0))
                else -> HttpResponse(404, emptyMap(), ByteArray(0))
            }
        }
        assertEquals(release, Update.check(github(setOf("0.10.0", "0.9.2")), "0.9.2"))
        assertEquals(listOf("GET ${Update.TAGS_URL}", "HEAD ${release.apk}"), asked)
        // The newest tag's release is not out yet: the one before it is offered.
        assertEquals(Update.release("0.9.2"), Update.check(github(setOf("0.9.2")), "0.1.0"))
        assertNull(Update.check(github(setOf("0.10.0")), "0.10.0"))
        assertNull(Update.check(github(setOf("0.9.2")), "0.9.2"))
        assertNull(Update.check(github(emptySet()), "0.1.0"))
        assertNull(Update.check(github(setOf("0.10.0"), tagsStatus = 403), "0.1.0"))
        assertNull(Update.check(Http { throw java.io.IOException("offline") }, "0.1.0"))

        assertTrue(Update.newer("0.33.0", "0.32.9"))
        assertTrue(Update.newer("1.0", "0.99.99"))
        assertFalse(Update.newer("0.32.0", "0.32"))
        assertFalse(Update.newer("x", "0.1"))
    }
}
