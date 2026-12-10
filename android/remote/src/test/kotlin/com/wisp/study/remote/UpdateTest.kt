package com.wisp.study.remote

import com.sun.net.httpserver.HttpServer
import java.io.File
import java.io.IOException
import java.net.InetSocketAddress
import java.nio.file.Files
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class UpdateTest {
    private val tags = """[{"ref":"refs/tags/android-v0.1.0"},{"ref":"refs/tags/android-v0.10.0"},{"ref":"refs/tags/android-v0.9.2"},
        {"ref":"refs/tags/android-v0.11.0-rc1"},{"ref":"refs/tags/android-v"},{"ref":"refs/tags/v9.9.9"},{"ref":7}]"""

    /** GitHub's answer for the release of `version`, as its API gives it (fields trimmed to those read). */
    private fun releaseJson(version: String, prerelease: Boolean = false, draft: Boolean = false, apk: Boolean = true, tag: String = "android-v$version") = """
        {"tag_name":"$tag","draft":$draft,"prerelease":$prerelease,"html_url":"https://github.com/xuzhougeng/WispStudy/releases/tag/$tag",
         "body":"## 新的\n\n- **播客**：见 [发布页](https://x)\n\n## 安装\n\n下载 `WispStudy-$version.apk`。\n",
         "assets":[${if (apk) """{"name":"WispStudy-$version.apk","size":6073944,"digest":"sha256:E7819DB058DD8DC96FB85311815F0ED73AF1A280F5AEE329B4DF43C149BDF7EB","browser_download_url":"https://github.com/xuzhougeng/WispStudy/releases/download/$tag/WispStudy-$version.apk"},""" else ""}
                   {"name":"SHA256SUMS","size":86,"browser_download_url":"https://github.com/xuzhougeng/WispStudy/releases/download/$tag/SHA256SUMS"}]}"""

    private val asked = mutableListOf<String>()

    /** GitHub played: the tags above, and a release for each version of `published` (a pre-release for those of `pre`, no APK for `bare`). */
    private fun github(published: Set<String>, pre: Set<String> = emptySet(), bare: Set<String> = emptySet(), tagsStatus: Int = 200, releaseStatus: Int = 200, headers: Map<String, String> = emptyMap()) = Http { request ->
        asked += request.url
        val version = request.url.substringAfter("/releases/tags/android-v", "")
        when {
            request.url == Update.tagsUrl() -> HttpResponse(tagsStatus, headers, tags.toByteArray())
            version.isNotEmpty() && releaseStatus != 200 -> HttpResponse(releaseStatus, headers, ByteArray(0))
            version in published -> HttpResponse(200, emptyMap(), releaseJson(version, prerelease = version in pre, apk = version !in bare).toByteArray())
            else -> HttpResponse(404, emptyMap(), """{"message":"Not Found"}""".toByteArray())
        }
    }

    @Test
    fun tagsAreTheAppsOwnAndDottedNumbers() {
        assertEquals(listOf("0.10.0", "0.9.2", "0.1.0"), Update.versions(tags))
        assertEquals(emptyList<String>(), Update.versions("""{"message":"Not Found"}"""))
        assertEquals(emptyList<String>(), Update.versions("<html>"))
    }

    @Test
    fun versionsCompareAsNumbers() {
        assertTrue(Update.newer("0.10.0", "0.9.2"))
        assertTrue(Update.newer("0.33.0", "0.32.9"))
        assertTrue(Update.newer("1.0", "0.99.99"))
        assertFalse(Update.newer("0.32.0", "0.32"))
        assertFalse(Update.newer("0.9.2", "0.10.0"))
        assertFalse(Update.newer("x", "0.1"))
        assertFalse(Update.newer("0.4.0", "0.4.0-debug"))
        assertTrue(Update.plain("0.4.0"))
        assertFalse(Update.plain("0.4.0-debug"))
        assertFalse(Update.plain(""))
    }

    @Test
    fun aReleaseIsReadWithItsNotesAndFiles() {
        val release = Update.release(releaseJson("0.10.0"))!!
        assertEquals("0.10.0", release.version)
        assertEquals("https://github.com/xuzhougeng/WispStudy/releases/tag/android-v0.10.0", release.page)
        assertEquals("WispStudy-0.10.0.apk", release.apk!!.name)
        assertEquals(6073944L, release.apk!!.size)
        assertEquals("e7819db058dd8dc96fb85311815f0ed73af1a280f5aee329b4df43c149bdf7eb", release.apk!!.sha256)
        assertEquals("https://github.com/xuzhougeng/WispStudy/releases/download/android-v0.10.0/SHA256SUMS", release.sums!!.url)
        assertNull(release.sums!!.sha256)
        // Without its APK it is still a release, and says so.
        assertNull(Update.release(releaseJson("0.10.0", apk = false))!!.apk)
        // Not one to offer: a pre-release, a draft, the desktop's, a version that is not dotted numbers, no JSON.
        assertNull(Update.release(releaseJson("0.10.0", prerelease = true)))
        assertNull(Update.release(releaseJson("0.10.0", draft = true)))
        assertNull(Update.release(releaseJson("0.10.0", tag = "v0.10.0")))
        assertNull(Update.release(releaseJson("0.10.0-rc1")))
        assertNull(Update.release("<html>"))
    }

    @Test
    fun theUpdateIsTheHighestPublishedRelease() = runBlocking {
        val found = Update.check(github(setOf("0.10.0", "0.9.2")), "0.9.2")
        assertEquals("0.10.0", ((found as Update.Found.Newer).release).version)
        assertEquals(listOf(Update.tagsUrl(), Update.releaseUrl("0.10.0")), asked)
        // The newest tag has no published release yet, or a pre-release, or one without its APK: the one before it.
        for (newest in listOf(github(setOf("0.9.2")), github(setOf("0.10.0", "0.9.2"), pre = setOf("0.10.0")), github(setOf("0.10.0", "0.9.2"), bare = setOf("0.10.0")))) {
            assertEquals("0.9.2", (Update.check(newest, "0.1.0") as Update.Found.Newer).release.version)
        }
        // Nothing newer: as new as the newest, or newer than any (a build of the next version).
        assertEquals(Update.Found.Current, Update.check(github(setOf("0.10.0")), "0.10.0"))
        assertEquals(Update.Found.Current, Update.check(github(setOf("0.10.0")), "0.11.0"))
        assertEquals(Update.Found.Current, Update.check(github(emptySet()), "0.1.0"))
        assertEquals(Update.Found.Current, Update.check(github(setOf("0.10.0"), pre = setOf("0.10.0")), "0.9.2"))
        // The only newer release has no APK: said, not passed over in silence.
        assertEquals(Update.Found.Failed(Update.Why.NO_APK), Update.check(github(setOf("0.10.0"), bare = setOf("0.10.0")), "0.9.2"))
    }

    @Test
    fun anUpdateReadsTheReleaseAgain() = runBlocking {
        assertEquals("0.10.0", Update.reread(github(setOf("0.10.0")), "0.10.0")!!.version)
        // Gone, without its APK, a pre-release now, or GitHub out of reach: the release kept from the check is used.
        assertNull(Update.reread(github(emptySet()), "0.10.0"))
        assertNull(Update.reread(github(setOf("0.10.0"), bare = setOf("0.10.0")), "0.10.0"))
        assertNull(Update.reread(github(setOf("0.10.0"), pre = setOf("0.10.0")), "0.10.0"))
        assertNull(Update.reread(Http { throw IOException("offline") }, "0.10.0"))
    }

    @Test
    fun failuresAreToldApart() = runBlocking {
        val limited = mapOf("x-ratelimit-remaining" to "0")
        assertEquals(Update.Found.Failed(Update.Why.OFFLINE), Update.check(Http { throw IOException("offline") }, "0.1.0"))
        assertEquals(Update.Found.Failed(Update.Why.RATE_LIMITED), Update.check(github(setOf("0.10.0"), tagsStatus = 403, headers = limited), "0.1.0"))
        assertEquals(Update.Found.Failed(Update.Why.RATE_LIMITED), Update.check(github(setOf("0.10.0"), tagsStatus = 429), "0.1.0"))
        assertEquals(Update.Found.Failed(Update.Why.RATE_LIMITED), Update.check(github(setOf("0.10.0"), releaseStatus = 403, headers = limited), "0.1.0"))
        assertEquals(Update.Found.Failed(Update.Why.SERVER), Update.check(github(setOf("0.10.0"), tagsStatus = 403), "0.1.0"))
        assertEquals(Update.Found.Failed(Update.Why.SERVER), Update.check(github(setOf("0.10.0"), releaseStatus = 502), "0.1.0"))
    }

    @Test
    fun aVersionSetAsideIsNotOfferedUnlessAskedFor() {
        val release = Update.release(releaseJson("0.10.0"))!!
        assertTrue(Update.offered(release, "0.9.2", setAside = null, asked = false, releaseBuild = true))
        assertFalse(Update.offered(release, "0.9.2", setAside = "0.10.0", asked = false, releaseBuild = true))
        // A later version than the one set aside is offered again; the person's own check shows the one set aside.
        assertTrue(Update.offered(release, "0.9.2", setAside = "0.9.3", asked = false, releaseBuild = true))
        assertTrue(Update.offered(release, "0.9.2", setAside = "0.10.0", asked = true, releaseBuild = true))
        // Never over itself, an older one, a debug build or a version with a suffix.
        assertFalse(Update.offered(release, "0.10.0", setAside = null, asked = true, releaseBuild = true))
        assertFalse(Update.offered(release, "0.11.0", setAside = null, asked = true, releaseBuild = true))
        assertFalse(Update.offered(release, "0.9.2", setAside = null, asked = true, releaseBuild = false))
        assertFalse(Update.offered(release, "0.9.2-debug", setAside = null, asked = true, releaseBuild = true))
    }

    @Test
    fun theChecksumFileGivesTheApksLine() {
        val a = "e7819db058dd8dc96fb85311815f0ed73af1a280f5aee329b4df43c149bdf7eb"
        val sums = "${"0".repeat(64)}  other.apk\n${a.uppercase()}  WispStudy-0.10.0.apk\n"
        assertEquals(a, Update.sumOf(sums, "WispStudy-0.10.0.apk"))
        assertEquals(a, Update.sumOf("$a *WispStudy-0.10.0.apk", "WispStudy-0.10.0.apk"))
        assertNull(Update.sumOf(sums, "WispStudy-0.9.0.apk"))
        assertNull(Update.sumOf("abc  WispStudy-0.10.0.apk", "WispStudy-0.10.0.apk"))
    }

    @Test
    fun onlyThisAppsLaterBuildByTheSameKeyIsInstalled() {
        val key = Update.sha256("release key".toByteArray())
        val other = Update.sha256("debug key".toByteArray())
        val own = Update.Package("com.wisp.study.android", 3000, setOf(key))
        val apk = Update.Package("com.wisp.study.android", 4000, setOf(key))
        val sum = "ab".repeat(32)
        assertNull(Update.verify(sum, listOf(sum, sum.uppercase()), apk, own))
        assertNull(Update.verify(sum, emptyList(), apk, own))
        assertEquals(Update.Why.CHECKSUM, Update.verify(sum, listOf("cd".repeat(32)), apk, own))
        assertEquals(Update.Why.CHECKSUM, Update.verify(sum, listOf(sum, "cd".repeat(32)), apk, own))
        assertEquals(Update.Why.BROKEN, Update.verify(sum, listOf(sum), null, own))
        assertEquals(Update.Why.OTHER_APP, Update.verify(sum, listOf(sum), apk.copy(name = "com.example.evil"), own))
        assertEquals(Update.Why.SIGNER, Update.verify(sum, listOf(sum), apk.copy(signers = setOf(other)), own))
        assertEquals(Update.Why.SIGNER, Update.verify(sum, listOf(sum), apk.copy(signers = emptySet()), own))
        // A debug build (signed with the debug key) never takes the release.
        assertEquals(Update.Why.SIGNER, Update.verify(sum, listOf(sum), apk, own.copy(signers = setOf(other))))
        // A key rotated from this app's: the new certificate signs it, the old is in its lineage.
        assertNull(Update.verify(sum, listOf(sum), apk.copy(signers = setOf(other), past = setOf(key)), own))
        assertEquals(Update.Why.NOT_NEWER, Update.verify(sum, listOf(sum), apk.copy(versionCode = 3000), own))
        assertEquals(Update.Why.NOT_NEWER, Update.verify(sum, listOf(sum), apk.copy(versionCode = 2000), own))
    }

    @Test
    fun notesAreMadePlainWithoutTheInstallSection() {
        val notes = Update.plainNotes(Update.release(releaseJson("0.10.0"))!!.notes)
        assertEquals("新的\n\n• 播客：见 发布页", notes)
    }

    @Test
    fun aDownloadFollowsTheRedirectAndLeavesNothingWhenBrokenOff() = runBlocking {
        val body = ByteArray(300_000) { (it % 251).toByte() }
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/download") { ex -> ex.responseHeaders.add("Location", "/file"); ex.sendResponseHeaders(302, -1); ex.close() }
        server.createContext("/file") { ex -> ex.sendResponseHeaders(200, body.size.toLong()); ex.responseBody.use { it.write(body) } }
        server.createContext("/short") { ex -> ex.sendResponseHeaders(200, body.size.toLong()); ex.responseBody.write(body, 0, 1000); ex.close() }
        server.createContext("/missing") { ex -> ex.sendResponseHeaders(404, -1); ex.close() }
        server.start()
        val base = "http://127.0.0.1:${server.address.port}"
        val folder = Files.createTempDirectory("update").toFile()
        try {
            val to = File(folder, "WispStudy-0.10.0.apk")
            var last = 0L to 0L
            Update.download("$base/download", to, "test") { got, whole -> last = got to whole }
            assertEquals(Update.sha256(body), Update.sha256(to))
            assertEquals(body.size.toLong() to body.size.toLong(), last)
            to.delete()
            for (path in listOf("/short", "/missing")) {
                try { Update.download("$base$path", to, "test") { _, _ -> }; fail(path) } catch (_: IOException) {}
                assertFalse(to.exists())
                assertEquals(emptyList<String>(), folder.list()!!.toList())
            }
        } finally {
            server.stop(0)
            folder.deleteRecursively()
        }
    }
}
