package com.wisp.study.remote

import java.io.IOException

/**
 * Whether a newer version was published, read as the desktop reads it (`wisp_net::latest_release`,
 * `wisp_core::update`): GitHub's `releases/latest` answers with a redirect to the newest release's page, and the
 * version is read off that address, so nothing about the person is sent. An APK installed from outside a store is
 * updated by nobody; the app only offers the release's APK, which the browser downloads and the person opens, and
 * never downloads or installs anything itself.
 */
object Update {
    const val RELEASES_URL = "https://github.com/xuzhougeng/WispStudy/releases"
    const val LATEST_URL = "$RELEASES_URL/latest"
    /** At most once a day. */
    const val EVERY_MS = 24L * 60 * 60 * 1000

    /** A release: its version and its page. */
    data class Release(val version: String, val url: String) {
        /**
         * The APK the release workflow attaches to it (`.github/workflows/release.yml`, job `android`): the same address
         * with `download` for `tag` and the file's name, `WispStudy-<version>.apk`.
         */
        val apk: String get() = url.replaceFirst("/releases/tag/", "/releases/download/") + "/" + apkName(version)
    }

    /** The name of the APK a release carries. */
    fun apkName(version: String) = "WispStudy-$version.apk"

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

    /** The release a `releases/latest` redirect points to; null when it points anywhere else (no release yet, another site). */
    fun releaseFromLocation(location: String): Release? {
        val trimmed = location.trim()
        val tag = trimmed.removePrefix("$RELEASES_URL/tag/").takeIf { it != trimmed && it.isNotEmpty() && '/' !in it } ?: return null
        val version = tag.removePrefix("v")
        parts(version) ?: return null
        return Release(version, "$RELEASES_URL/tag/$tag")
    }

    /** Asks `releases/latest` without following its redirect; null when nothing newer than `current` was published. */
    suspend fun check(http: Http, current: String): Release? {
        val response = try { http.send(HttpRequest("GET", LATEST_URL, emptyMap(), null, 20_000)) } catch (_: IOException) { return null }
        if (response.status !in 300..399) return null
        val release = releaseFromLocation(response.headers["location"] ?: return null) ?: return null
        return release.takeIf { newer(it.version, current) }
    }
}
