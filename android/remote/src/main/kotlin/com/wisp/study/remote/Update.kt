package com.wisp.study.remote

import java.io.IOException
import kotlinx.serialization.json.JsonArray

/**
 * Whether a newer version of the app was published. The app has releases of its own, tagged `android-v<version>`
 * (`.github/workflows/android-release.yml`), beside the desktop's `v<version>`; GitHub's "latest release" is the
 * desktop's and never one of these. So the tags are asked for by their prefix, the highest version taken, and its APK
 * looked for before it is offered: a tag is pushed before its release is published, and a release that failed has
 * none. Nothing about the person is sent. An APK installed from outside a store is updated by nobody; the app only
 * offers the release's APK, which the browser downloads and the person opens, and never downloads or installs
 * anything itself.
 */
object Update {
    const val RELEASES_URL = "https://github.com/xuzhougeng/WispStudy/releases"
    /** The tags of the app's releases. The tag of a version is this and the version. */
    const val TAG_PREFIX = "android-v"
    /**
     * Every tag that begins with [TAG_PREFIX], as GitHub's API lists them (a small answer, however many releases the
     * desktop has had). Unauthenticated, as here, it answers an address sixty times an hour, ample for once a day.
     */
    const val TAGS_URL = "https://api.github.com/repos/xuzhougeng/WispStudy/git/matching-refs/tags/$TAG_PREFIX"
    /** At most once a day. */
    const val EVERY_MS = 24L * 60 * 60 * 1000

    /** A release: its version and its page. */
    data class Release(val version: String, val url: String) {
        /** The APK the release carries: the page's address with `download` for `tag`, and the file's name. */
        val apk: String get() = url.replaceFirst("/releases/tag/", "/releases/download/") + "/" + apkName(version)
    }

    /** The name of the APK a release carries, as the build names it. */
    fun apkName(version: String) = "WispStudy-$version.apk"

    /** The release of `version`. */
    fun release(version: String) = Release(version, "$RELEASES_URL/tag/$TAG_PREFIX$version")

    private fun parts(version: String): List<Long>? = version.split('.').map { it.toLongOrNull() ?: return null }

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
     * The versions of the app's tags in GitHub's answer to [TAGS_URL], highest first. A tag that is not the prefix
     * and dotted numbers (`android-v0.2.0-rc1`, a desktop tag) is passed over.
     */
    fun versions(answer: String): List<String> =
        ((parseJson(answer) as? JsonArray) ?: JsonArray(emptyList()))
            .mapNotNull { it.at("ref").str?.removePrefix("refs/tags/$TAG_PREFIX")?.takeIf { v -> v.isNotEmpty() && parts(v) != null } }
            .distinct()
            .sortedWith { a, b -> if (newer(a, b)) -1 else if (newer(b, a)) 1 else 0 }

    /**
     * The newest published release, when it is newer than `current`; null otherwise, and when GitHub could not be
     * asked. The highest tag counts only once its APK is there (GitHub answers a HEAD of its address with a redirect
     * to the file, without sending it); a newer tag still without one is passed over for the next.
     */
    suspend fun check(http: Http, current: String): Release? {
        val answer = try {
            http.send(HttpRequest("GET", TAGS_URL, mapOf("Accept" to "application/vnd.github+json"), null, 20_000))
        } catch (_: IOException) { return null }
        if (answer.status != 200) return null
        for (version in versions(answer.body.toString(Charsets.UTF_8)).take(3)) {
            if (!newer(version, current)) return null
            val release = release(version)
            val apk = try { http.send(HttpRequest("HEAD", release.apk, emptyMap(), null, 20_000)) } catch (_: IOException) { return null }
            if (apk.status in 300..399) return release
        }
        return null
    }
}
