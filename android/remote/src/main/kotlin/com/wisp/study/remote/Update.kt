package com.wisp.study.remote

import java.io.File
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URI
import java.security.MessageDigest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/**
 * Whether a newer version of the app was published, and the checks its package must pass before it is installed.
 * The app has releases of its own, tagged `android-v<version>` (`.github/workflows/android-release.yml`), beside the
 * desktop's `v<version>`; GitHub's "latest release" is the desktop's and never one of these. So the tags are asked
 * for by their prefix, the highest versions taken, and the release of each read for its notes and its APK: a tag is
 * pushed before its release is published, and a release that failed has none. Nothing about the person is sent.
 */
object Update {
    const val RELEASES_URL = "https://github.com/xuzhougeng/WispStudy/releases"
    /** GitHub's API for the repository; a debug build may be pointed at a stand-in of it to try the flow. */
    const val API = "https://api.github.com/repos/xuzhougeng/WispStudy"
    /** The tags of the app's releases. The tag of a version is this and the version. */
    const val TAG_PREFIX = "android-v"
    /** At most once a day. */
    const val EVERY_MS = 24L * 60 * 60 * 1000
    /** The most an APK may be; a release's is a few megabytes. */
    const val MAX_APK = 200L shl 20

    /**
     * Every tag that begins with [TAG_PREFIX], as GitHub's API lists them (a small answer, however many releases the
     * desktop has had). Unauthenticated, as here, it answers an address sixty times an hour, ample for once a day.
     */
    fun tagsUrl(api: String = API) = "$api/git/matching-refs/tags/$TAG_PREFIX"
    /** The release of a version, with its notes and files. 404 while the tag has no published release. */
    fun releaseUrl(version: String, api: String = API) = "$api/releases/tags/$TAG_PREFIX$version"

    /** A file of a release: where it is downloaded, how large it is, and its SHA-256 when GitHub gives it. */
    data class Asset(val name: String, val url: String, val size: Long, val sha256: String?)

    /** A published release of the app: its version, its page, its notes (as written, Markdown), its APK and `SHA256SUMS`. */
    data class Release(val version: String, val page: String, val notes: String, val apk: Asset?, val sums: Asset?)

    /** The name of the APK a release carries, as the build names it. */
    fun apkName(version: String) = "WispStudy-$version.apk"

    private fun parts(version: String): List<Long>? = version.split('.').map { it.toLongOrNull() ?: return null }

    /** A version of a release: dotted numbers only (`0.4.0`); `0.4.0-rc1` or `0.4.0-debug` is none. */
    fun plain(version: String): Boolean = version.isNotEmpty() && parts(version) != null

    /** `a` is a later version than `b` (dotted numbers; a missing part is 0). */
    fun newer(a: String, b: String): Boolean {
        val x = parts(a) ?: return false
        val y = parts(b) ?: return false
        for (i in 0 until maxOf(x.size, y.size)) {
            val p = x.getOrElse(i) { 0 }
            val q = y.getOrElse(i) { 0 }
            if (p != q) return p > q
        }
        return false
    }

    /**
     * The versions of the app's tags in GitHub's answer to [tagsUrl], highest first. A tag that is not the prefix
     * and dotted numbers (`android-v0.2.0-rc1`, a desktop tag) is passed over.
     */
    fun versions(answer: String): List<String> =
        ((parseJson(answer) as? JsonArray) ?: JsonArray(emptyList()))
            .mapNotNull { it.at("ref").str?.removePrefix("refs/tags/$TAG_PREFIX")?.takeIf(::plain) }
            .distinct()
            .sortedWith { a, b -> if (newer(a, b)) -1 else if (newer(b, a)) 1 else 0 }

    /**
     * GitHub's answer for one release, read; null for one that is not a release of this app to offer: a draft, a
     * pre-release, a tag of another prefix or of a version that is not dotted numbers. The APK is the asset named as
     * the build names it ([apkName]); a release without it has `apk` null.
     */
    fun release(answer: String): Release? {
        val json = parseJson(answer) as? JsonObject ?: return null
        if (json.at("draft").bool == true || json.at("prerelease").bool == true) return null
        val version = json.at("tag_name").str?.takeIf { it.startsWith(TAG_PREFIX) }?.removePrefix(TAG_PREFIX)?.takeIf(::plain) ?: return null
        val assets = ((json.at("assets") as? JsonArray) ?: JsonArray(emptyList())).mapNotNull { a ->
            val name = a.at("name").str ?: return@mapNotNull null
            val url = a.at("browser_download_url").str ?: return@mapNotNull null
            val digest = a.at("digest").str?.takeIf { it.startsWith("sha256:") }?.removePrefix("sha256:")?.lowercase()
            Asset(name, url, a.at("size").long ?: 0, digest)
        }
        return Release(
            version,
            json.at("html_url").str ?: "$RELEASES_URL/tag/$TAG_PREFIX$version",
            json.at("body").text,
            assets.firstOrNull { it.name == apkName(version) },
            assets.firstOrNull { it.name == "SHA256SUMS" },
        )
    }

    /** Why a check or an update did not go through, each said plainly on the phone. */
    enum class Why {
        /** No answer: no network, or GitHub out of reach. */
        OFFLINE,
        /** GitHub's sixty requests an hour for an address without a token were used up (403 or 429). */
        RATE_LIMITED,
        /** GitHub answered with something else than the release. */
        SERVER,
        /** The newest release has no APK of the build's name. */
        NO_APK,
        /** The file downloaded is not what the release published (its SHA-256 differs, or it is too large). */
        CHECKSUM,
        /** The file is no APK the system can read. */
        BROKEN,
        /** It is another app's package. */
        OTHER_APP,
        /** It is signed with another certificate than this app: the system would refuse it, and it may not be ours. */
        SIGNER,
        /** It is not a later build than this one. */
        NOT_NEWER,
    }

    /** What a check found. */
    sealed class Found {
        data class Newer(val release: Release) : Found()
        /** Nothing newer than this app is published. */
        object Current : Found()
        data class Failed(val why: Why) : Found()
    }

    private fun failure(response: HttpResponse): Why =
        if (response.status == 429 || (response.status == 403 && response.headers["x-ratelimit-remaining"] == "0")) Why.RATE_LIMITED else Why.SERVER

    /**
     * The newest published release newer than `current`. The three highest tags newer than it are asked about in
     * turn: one with no published release yet (404), a pre-release or one without its APK is passed over for the
     * next. When only releases without an APK were found, that is said ([Why.NO_APK]): the person asked, and the
     * release page shows it.
     */
    suspend fun check(http: Http, current: String, api: String = API): Found {
        val headers = mapOf("Accept" to "application/vnd.github+json")
        val tags = try { http.send(HttpRequest("GET", tagsUrl(api), headers, null, 20_000)) } catch (_: IOException) { return Found.Failed(Why.OFFLINE) }
        if (tags.status != 200) return Found.Failed(failure(tags))
        var withoutApk = false
        for (version in versions(tags.body.toString(Charsets.UTF_8)).filter { newer(it, current) }.take(3)) {
            val answer = try { http.send(HttpRequest("GET", releaseUrl(version, api), headers, null, 20_000)) } catch (_: IOException) { return Found.Failed(Why.OFFLINE) }
            if (answer.status == 404) continue
            if (answer.status != 200) return Found.Failed(failure(answer))
            val release = release(answer.body.toString(Charsets.UTF_8)) ?: continue
            if (release.version != version) continue
            if (release.apk == null) { withoutApk = true; continue }
            return Found.Newer(release)
        }
        return if (withoutApk) Found.Failed(Why.NO_APK) else Found.Current
    }

    /**
     * The release of `version` read again, as it is now: an update reads it before downloading, so a file published
     * again since the check (and its new digest) is what is held against. Null when it could not be read or is no
     * longer one to offer; the release kept from the check is used then.
     */
    suspend fun reread(http: Http, version: String, api: String = API): Release? {
        val answer = try { http.send(HttpRequest("GET", releaseUrl(version, api), mapOf("Accept" to "application/vnd.github+json"), null, 20_000)) } catch (_: IOException) { return null }
        if (answer.status != 200) return null
        return release(answer.body.toString(Charsets.UTF_8))?.takeIf { it.version == version && it.apk != null }
    }

    /**
     * Whether a release found is offered: it is later than this app, the app is a release build of plain version
     * (a debug or demo build is signed with another key, so a release cannot go over it), and it is not the version
     * the person set aside, unless they asked for the check themselves.
     */
    fun offered(release: Release, current: String, setAside: String?, asked: Boolean, releaseBuild: Boolean): Boolean =
        releaseBuild && plain(current) && newer(release.version, current) && (asked || release.version != setAside)

    /** The SHA-256 a `SHA256SUMS` file gives the file `name` (`<hex>  <name>`, as `sha256sum` writes it), lowercase. */
    fun sumOf(sums: String, name: String): String? = sums.lineSequence().map { it.trim() }.mapNotNull { line ->
        val hash = line.substringBefore(' ')
        val file = line.substringAfter(' ').trim().removePrefix("*")
        if (file == name && hash.length == 64 && hash.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }) hash.lowercase() else null
    }.firstOrNull()

    /** What the system read of a package: an APK downloaded, or this app as installed. */
    data class Package(
        val name: String,
        val versionCode: Long,
        /** The SHA-256 of each certificate that signs it now, lowercase hex. */
        val signers: Set<String>,
        /** The certificates its key rotation lists before those that sign it now (empty without a rotation). */
        val past: Set<String> = emptySet(),
    )

    /**
     * Whether a downloaded APK may be handed to the system's installer, or why not. Its SHA-256 must be every one
     * the release gave (GitHub's own digest of the asset, the line of `SHA256SUMS`); then it must be a package the
     * system reads, this app's, signed by the certificates this app is signed by (or by a key rotated from them),
     * and a later build. The installer would refuse the last three too, but with a sentence that does not say why,
     * and a package that is not ours is not shown to it at all.
     */
    fun verify(sha256: String, expected: List<String>, apk: Package?, own: Package): Why? {
        if (expected.any { !it.equals(sha256, ignoreCase = true) }) return Why.CHECKSUM
        if (apk == null) return Why.BROKEN
        if (apk.name != own.name) return Why.OTHER_APP
        if (own.signers.isEmpty() || apk.signers.isEmpty() || !own.signers.all { it in apk.signers || it in apk.past }) return Why.SIGNER
        if (apk.versionCode <= own.versionCode) return Why.NOT_NEWER
        return null
    }

    /**
     * A release's notes as the phone shows them: Markdown made plain (headings, emphasis, a link's text, `-` as a
     * bullet), without the section on installing by hand, which the app now does.
     */
    fun plainNotes(notes: String): String {
        val out = StringBuilder()
        var skipping = false
        for (raw in notes.replace("\r\n", "\n").lines()) {
            val heading = Regex("^#{1,6}\\s+(.*)$").find(raw.trim())?.groupValues?.get(1)
            if (heading != null) {
                skipping = heading.trim() in setOf("安装", "Install", "Installing")
                if (!skipping) out.append(heading.trim()).append('\n')
                continue
            }
            if (skipping) continue
            var line = raw.replace(Regex("\\[([^\\]]+)\\]\\([^)]*\\)"), "$1").replace("**", "").replace("`", "")
            line = line.replace(Regex("^(\\s*)[-*]\\s+"), "$1• ")
            out.append(line).append('\n')
        }
        return out.toString().replace(Regex("\n{3,}"), "\n\n").trim()
    }

    /** The SHA-256 of a file, lowercase hex. */
    fun sha256(file: File): String = sha256Of(file)

    /**
     * Downloads `url` to `to`, following GitHub's redirect to where its files are kept, telling `progress` the bytes
     * come so far and the whole (0 when not told). Written beside `to` first and moved there whole, so a download
     * broken off leaves no APK to install. More than [MAX_APK] is refused as [Why.CHECKSUM]: no release is that size.
     * Throws [IOException] when the network fails or the answer is not the file; cancelling the coroutine breaks the
     * connection off.
     */
    suspend fun download(url: String, to: File, userAgent: String, progress: (Long, Long) -> Unit): Unit = withContext(Dispatchers.IO) {
        val part = File(to.parentFile, to.name + ".part")
        to.parentFile?.mkdirs()
        val connection = URI(url).toURL().openConnection() as HttpURLConnection
        coroutineScope {
            val guard = launch { try { awaitCancellation() } finally { connection.disconnect() } }
            try {
                connection.connectTimeout = 15_000
                connection.readTimeout = 30_000
                connection.instanceFollowRedirects = true
                connection.setRequestProperty("User-Agent", userAgent)
                val status = connection.responseCode
                if (status != 200) throw IOException("HTTP $status")
                val whole = connection.contentLengthLong.coerceAtLeast(0)
                if (whole > MAX_APK) throw TooLarge()
                var got = 0L
                connection.inputStream.use { input ->
                    part.outputStream().use { output ->
                        val buffer = ByteArray(64 * 1024)
                        while (true) {
                            val n = input.read(buffer)
                            if (n < 0) break
                            output.write(buffer, 0, n)
                            got += n
                            if (got > MAX_APK) throw TooLarge()
                            progress(got, whole)
                        }
                    }
                }
                if (whole > 0 && got != whole) throw IOException("broken off at $got of $whole")
                if (!part.renameTo(to)) { part.copyTo(to, overwrite = true); part.delete() }
            } catch (e: Exception) {
                part.delete()
                throw e
            } finally {
                guard.cancel()
                connection.disconnect()
            }
        }
    }

    /** A download larger than any release: not what was published. */
    class TooLarge : IOException("larger than any release")

    /** Fetches a small text file (`SHA256SUMS`) the way [download] does, through the redirect. */
    suspend fun text(url: String, userAgent: String): String = withContext(Dispatchers.IO) {
        val connection = URI(url).toURL().openConnection() as HttpURLConnection
        try {
            connection.connectTimeout = 15_000
            connection.readTimeout = 20_000
            connection.instanceFollowRedirects = true
            connection.setRequestProperty("User-Agent", userAgent)
            if (connection.responseCode != 200) throw IOException("HTTP ${connection.responseCode}")
            connection.inputStream.use { String(it.readNBytes(64 * 1024), Charsets.UTF_8) }
        } finally { connection.disconnect() }
    }

    /** The SHA-256 of bytes, lowercase hex (the tests' and a certificate's). */
    fun sha256(bytes: ByteArray): String = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
}
