package com.wisp.study.android

import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.FileProvider
import com.wisp.study.remote.Update
import com.wisp.study.remote.UrlHttp
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Whether a newer release of the app was published, asked at most once a day by its own tags (`Update.check`), and
 * the update itself on the person's 更新: the APK downloaded into the cache with its progress shown, held against the
 * release's checksums, this app's package name and this app's signing certificate (`Update.verify`), and handed to
 * the system's installer through a `FileProvider` address. Nothing updates an APK installed from outside a store,
 * so the app does; the system still asks the person before it installs, and the first time asks whether the app may
 * install apps at all. A debug build is signed with another key and is offered nothing. Off in 设置 if the person
 * wants no request but the relay's.
 */
class Updates(private val context: Context, private val scope: CoroutineScope) {
    private val prefs = context.getSharedPreferences("updates", Context.MODE_PRIVATE)
    private val userAgent = "WispStudy-Android/${BuildConfig.VERSION_NAME}"

    /** Where the releases are asked for: GitHub, or in a debug build a stand-in of its API (`-e updates <base>`) to try the flow. */
    private val api: String get() = (if (BuildConfig.DEBUG) prefs.getString("api", null) else null) ?: Update.API
    /** A build that may install a release over itself: a release build, or a debug build pointed at a stand-in. */
    val releaseBuild: Boolean get() = !BuildConfig.DEBUG || api != Update.API

    var enabled by mutableStateOf(prefs.getBoolean("enabled", true))
        private set
    /** A release newer than this app that the person has not set aside. */
    var offered by mutableStateOf<Update.Release?>(null)
        private set
    /** Where the update of [offered] is. */
    var step by mutableStateOf<Step>(Step.Idle)
        private set
    /** What 设置's 检查更新 found, while it is on screen; null before it is pressed. */
    var asked by mutableStateOf<Asked?>(null)
        private set

    sealed class Step {
        object Idle : Step()
        data class Downloading(val got: Long, val whole: Long) : Step()
        object Verifying : Step()
        /** The system does not let the app install apps yet: the person is to allow it in the setting the card opens. */
        object Permission : Step()
        /** Handed to the system's installer, which asks the person. */
        object Handed : Step()
        data class Failed(val why: Update.Why) : Step()
    }

    sealed class Asked {
        object Checking : Asked()
        object Current : Asked()
        /** A debug build: releases are signed with another key and cannot go over it. */
        object DebugBuild : Asked()
        data class Failed(val why: Update.Why) : Asked()
    }

    private var job: Job? = null
    private var checking: Job? = null

    init {
        if (enabled) load()?.let(::show)
        // An APK of a version this app already is (or passed) was installed, or is no longer wanted.
        folder().listFiles()?.forEach { file ->
            val version = file.name.removePrefix("WispStudy-").substringBefore(".apk")
            if (!Update.newer(version, BuildConfig.VERSION_NAME)) file.delete()
        }
    }

    fun turn(on: Boolean) {
        enabled = on
        prefs.edit().putBoolean("enabled", on).apply()
        if (!on && step == Step.Idle) offered = null else checkIfDue()
    }

    /** Asks GitHub when the last answer is older than a day. Quiet: a failure is not shown. */
    fun checkIfDue() {
        if (!enabled || !releaseBuild) return
        val now = System.currentTimeMillis()
        val last = prefs.getLong("checkedAt", 0)
        if (now - last < Update.EVERY_MS && now >= last) return
        if (checking?.isActive == true) return
        checking = scope.launch { check(byHand = false) }
    }

    /** 检查更新 in 设置: now, whatever the day's check found, a version set aside included; what it found is said. */
    fun checkNow() {
        if (asked == Asked.Checking) return
        if (!releaseBuild) { asked = Asked.DebugBuild; return }
        asked = Asked.Checking
        scope.launch { asked = check(byHand = true) }
    }

    /** 设置 was left: what its check said is not kept. */
    fun forgetAsked() { if (asked != Asked.Checking) asked = null }

    private suspend fun check(byHand: Boolean): Asked? {
        val found = try { Update.check(UrlHttp(userAgent), BuildConfig.VERSION_NAME, api) } catch (e: CancellationException) { throw e } catch (_: Exception) { Update.Found.Failed(Update.Why.OFFLINE) }
        return when (found) {
            is Update.Found.Newer -> {
                prefs.edit().putLong("checkedAt", System.currentTimeMillis()).apply()
                save(found.release)
                if (byHand && prefs.getString("setAside", null) == found.release.version) prefs.edit().remove("setAside").apply()
                show(found.release, byHand)
                null
            }
            Update.Found.Current -> {
                prefs.edit().putLong("checkedAt", System.currentTimeMillis()).apply()
                Asked.Current
            }
            // Not counted as the day's check: it is tried again on the next start.
            is Update.Found.Failed -> Asked.Failed(found.why)
        }
    }

    private fun show(release: Update.Release, asked: Boolean = false) {
        if (!Update.offered(release, BuildConfig.VERSION_NAME, prefs.getString("setAside", null), asked, releaseBuild)) return
        if (offered?.version != release.version) step = Step.Idle
        offered = release
    }

    /** 以后再说: this version is not offered again; a later one is, and 检查更新 shows it. */
    fun setAside() {
        job?.cancel()
        offered?.let { prefs.edit().putString("setAside", it.version).apply() }
        offered = null
        step = Step.Idle
    }

    /** 取消 during the download. */
    fun stop() {
        job?.cancel()
        step = Step.Idle
    }

    /**
     * 更新: the APK downloaded (or taken from the cache when an earlier download of it is whole), checked, and
     * handed to the installer. `activity` opens the installer and the system's setting over the app.
     */
    fun update(activity: Context) {
        val kept = offered ?: return
        job?.cancel()
        job = scope.launch {
            step = Step.Downloading(0, kept.apk?.size ?: 0)
            val release = Update.reread(UrlHttp(userAgent), kept.version, api)?.also { save(it); offered = it } ?: kept
            val apk = release.apk ?: run { step = Step.Failed(Update.Why.NO_APK); return@launch }
            val file = File(folder(), apk.name)
            val why = try {
                val expected = expected(release)
                // An earlier download of it, whole and as published (the person came back after the installer was closed).
                val kept = file.isFile && expected.isNotEmpty() && withContext(Dispatchers.IO) { Update.sha256(file) }.let { sum -> expected.all { it.equals(sum, ignoreCase = true) } }
                if (!kept) {
                    file.delete()
                    var shown = -1L
                    Update.download(apk.url, file, userAgent) { got, whole ->
                        // A step a percent (or a megabyte when the whole is not told), not one a buffer.
                        val mark = if (whole > 0) got * 100 / whole else got shr 20
                        if (mark != shown) { shown = mark; scope.launch { if (job?.isActive == true) step = Step.Downloading(got, whole.takeIf { it > 0 } ?: apk.size) } }
                    }
                }
                step = Step.Verifying
                withContext(Dispatchers.IO) { Update.verify(Update.sha256(file), expected, archive(file), own()) }
            } catch (e: CancellationException) { throw e } catch (_: Update.TooLarge) { Update.Why.CHECKSUM } catch (_: IOException) { Update.Why.OFFLINE }
            if (why != null) {
                if (why != Update.Why.OFFLINE) file.delete()
                step = Step.Failed(why)
                return@launch
            }
            install(activity, file)
        }
    }

    /** The SHA-256s the release gives its APK: GitHub's digest of the asset, and its line in `SHA256SUMS`. */
    private suspend fun expected(release: Update.Release): List<String> {
        val apk = release.apk ?: return emptyList()
        val sums = release.sums?.let { Update.sumOf(Update.text(it.url, userAgent), apk.name) }
        return listOfNotNull(apk.sha256, sums)
    }

    private fun install(activity: Context, file: File) {
        if (!context.packageManager.canRequestPackageInstalls()) { step = Step.Permission; return }
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", file)
        val intent = Intent(Intent.ACTION_VIEW).setDataAndType(uri, "application/vnd.android.package-archive")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        if (activity !is android.app.Activity) intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        activity.startActivity(intent)
        step = Step.Handed
    }

    /** 去允许: the system's page where this app may be let install apps. Coming back goes on by itself ([cameBack]). */
    fun allow(activity: Context) {
        val intent = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
        if (activity !is android.app.Activity) intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        activity.startActivity(intent)
    }

    /** The app came to the front again: back from the setting, the update goes on if it was allowed. */
    fun cameBack(activity: Context) {
        if (step != Step.Permission || !context.packageManager.canRequestPackageInstalls()) return
        val file = offered?.apk?.let { File(folder(), it.name) }?.takeIf { it.isFile } ?: return
        install(activity, file)
    }

    /** A debug build: the address of a stand-in of GitHub's API (`adb … -e updates http://10.0.2.2:8766`), or empty for GitHub. */
    fun tryAgainst(base: String) {
        if (!BuildConfig.DEBUG) return
        val edit = prefs.edit().remove("checkedAt").remove("version").remove("setAside")
        if (base.isEmpty()) edit.remove("api") else edit.putString("api", base.trimEnd('/'))
        edit.apply()
        offered = null
        step = Step.Idle
        checkIfDue()
    }

    private fun folder() = File(context.cacheDir, "update")

    private fun own(): Update.Package = pkg(context.packageManager.getPackageInfo(context.packageName, SIGNING))!!

    private fun archive(file: File): Update.Package? = try { pkg(context.packageManager.getPackageArchiveInfo(file.path, SIGNING)) } catch (_: Exception) { null }

    @Suppress("DEPRECATION")
    private fun pkg(info: PackageInfo?): Update.Package? {
        info ?: return null
        val signing = info.signingInfo
        val (now, past) = when {
            // Before Android 13 an archive read is sometimes given only the old field.
            signing == null -> (info.signatures?.toList() ?: emptyList()) to emptyList()
            signing.hasMultipleSigners() -> signing.apkContentsSigners.toList() to emptyList()
            // Oldest first, the one that signs it now last.
            else -> signing.signingCertificateHistory.toList().let { it.takeLast(1) to it.dropLast(1) }
        }
        return Update.Package(info.packageName, info.longVersionCode, now.map { Update.sha256(it.toByteArray()) }.toSet(), past.map { Update.sha256(it.toByteArray()) }.toSet())
    }

    /** The release found last, kept so the notice is there on the next start without asking again. */
    private fun save(release: Update.Release) {
        prefs.edit()
            .putString("version", release.version).putString("page", release.page).putString("notes", release.notes)
            .putString("apkName", release.apk?.name).putString("apkUrl", release.apk?.url).putLong("apkSize", release.apk?.size ?: 0).putString("apkSha", release.apk?.sha256)
            .putString("sumsUrl", release.sums?.url)
            .apply()
    }

    private fun load(): Update.Release? {
        val version = prefs.getString("version", null) ?: return null
        val apk = prefs.getString("apkUrl", null)?.let { Update.Asset(prefs.getString("apkName", null) ?: Update.apkName(version), it, prefs.getLong("apkSize", 0), prefs.getString("apkSha", null)) }
        val sums = prefs.getString("sumsUrl", null)?.let { Update.Asset("SHA256SUMS", it, 0, null) }
        return Update.Release(version, prefs.getString("page", null) ?: "${Update.RELEASES_URL}/tag/${Update.TAG_PREFIX}$version", prefs.getString("notes", null) ?: "", apk, sums)
    }

    private companion object {
        @Suppress("DEPRECATION")
        val SIGNING = PackageManager.GET_SIGNING_CERTIFICATES or PackageManager.GET_SIGNATURES
    }
}
