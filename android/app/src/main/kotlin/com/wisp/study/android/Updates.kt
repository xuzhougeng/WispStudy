package com.wisp.study.android

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.wisp.study.remote.Update
import com.wisp.study.remote.UrlHttp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * Whether a newer release of the app was published, asked at most once a day by its own tags (`Update.check`): nothing
 * updates an APK installed from outside a store, so the app says so and offers the release's page. It never
 * downloads or installs anything itself. Off in 设置 if the person wants no request but the relay's.
 */
class Updates(context: Context, private val scope: CoroutineScope) {
    private val prefs = context.getSharedPreferences("updates", Context.MODE_PRIVATE)

    var enabled by mutableStateOf(prefs.getBoolean("enabled", true))
        private set
    /** A release newer than this app that the person has not set aside. */
    var offered by mutableStateOf<Update.Release?>(null)
        private set

    fun turn(on: Boolean) {
        enabled = on
        prefs.edit().putBoolean("enabled", on).apply()
        if (!on) offered = null else checkIfDue()
    }

    /** Asks GitHub when the last answer is older than a day. */
    fun checkIfDue() {
        if (!enabled) return
        val now = System.currentTimeMillis()
        val last = prefs.getLong("checkedAt", 0)
        prefs.getString("latest", null)?.let { latest -> show(Update.Release(latest, prefs.getString("url", "") ?: "")) }
        if (now - last < Update.EVERY_MS && now >= last) return
        scope.launch {
            val release = try { Update.check(UrlHttp("WispStudy-Android/${BuildConfig.VERSION_NAME}"), BuildConfig.VERSION_NAME) } catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (_: Exception) { return@launch }
            prefs.edit().putLong("checkedAt", System.currentTimeMillis()).apply()
            if (release != null) {
                prefs.edit().putString("latest", release.version).putString("url", release.url).apply()
                show(release)
            }
        }
    }

    private fun show(release: Update.Release) {
        if (release.url.isEmpty() || !Update.newer(release.version, BuildConfig.VERSION_NAME)) return
        if (prefs.getString("setAside", null) == release.version) return
        offered = release
    }

    /** 以后再说: this version is not offered again; a later one is. */
    fun setAside() {
        offered?.let { prefs.edit().putString("setAside", it.version).apply() }
        offered = null
    }
}

// Throwaway: CI narrowing proof, never merged.
