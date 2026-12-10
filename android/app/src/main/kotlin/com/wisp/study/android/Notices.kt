package com.wisp.study.android

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import com.wisp.study.remote.Notice
import com.wisp.study.remote.encoded
import com.wisp.study.remote.list
import com.wisp.study.remote.parseJson
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray

/**
 * What the computer told of by itself ([Notice]): shown as a notification, kept on the shelf under 电脑上刚做完 until it
 * is opened or put away, and opened where it leads (接力: the conversation, the paper a run names, or the library). docs/dev/mobile.md, "Told
 * when something is done". [store] is null in tests: nothing is kept or posted.
 */
class Notices(private val context: Context?, private val store: Store? = context?.let { Store.of(it) }) {
    /** Where notices are kept between launches. */
    interface Store {
        var recent: String
        var heard: String

        companion object {
            fun of(context: Context): Store = object : Store {
                private val prefs = context.getSharedPreferences("notices", Context.MODE_PRIVATE)
                override var recent: String
                    get() = prefs.getString("recent", "") ?: ""
                    set(value) { prefs.edit().putString("recent", value).apply() }
                override var heard: String
                    get() = prefs.getString("heard", "") ?: ""
                    set(value) { prefs.edit().putString("heard", value).apply() }
            }
        }
    }

    /** Not opened yet, the latest first. */
    var recent by mutableStateOf(store?.recent?.let(::parseJson).list.mapNotNull { Notice.of(it) }); private set
    /** The one to open next: a notification tapped, a row of the shelf. The shell opens it and clears it. */
    var toOpen by mutableStateOf<Notice?>(null)
    /** The conversation on screen, which a notice about is not shown. */
    @Volatile var showing: String? = null
    /** The paper on screen whose podcast the phone follows (`library/paper`): a run's notice about it is not shown. */
    @Volatile var showingPaper: String? = null
    /** The last notice about the conversation on screen: it reads itself again, to show what was added. */
    var freshened by mutableStateOf<Notice?>(null); private set
    /** The ids of notices already heard, so one read again from another relay, or after a launch, is not shown twice. */
    private val heard = ArrayDeque(store?.heard?.split(',')?.filter { it.isNotEmpty() } ?: emptyList())

    /** A notice came. Shown unless it was heard before, or is about the conversation on screen while the app is in front. */
    fun take(notice: Notice, active: Boolean): Boolean {
        if (notice.id in heard) return false
        heard.addLast(notice.id)
        while (heard.size > 200) heard.removeFirst()
        store?.heard = heard.joinToString(",")
        if (active && notice.conversation.isNotEmpty() && notice.conversation == showing) {
            freshened = notice
            return false
        }
        // A podcast asked from the phone ended: its paper on screen says so itself.
        if (active && notice.what == Notice.What.RUN && notice.paper.isNotEmpty() && "${notice.library}/${notice.paper}" == showingPaper) return false
        // A newer word of the same conversation takes the place of the one before.
        recent = (listOf(notice) + recent.filterNot { notice.conversation.isNotEmpty() && it.conversation == notice.conversation && it.library == notice.library }).take(KEPT)
        save()
        post(notice)
        return true
    }

    /** Opened: off the shelf, its notification gone, and where it leads opened by the shell. */
    fun open(notice: Notice) {
        putAway(notice)
        toOpen = notice
    }

    /** Put away without opening. */
    fun putAway(notice: Notice) {
        recent = recent.filterNot { it.id == notice.id }
        save()
        context?.let { NotificationManagerCompat.from(it).cancel(tag(notice), 0) }
    }

    fun clear() {
        val gone = recent
        recent = emptyList()
        save()
        context?.let { context -> gone.forEach { NotificationManagerCompat.from(context).cancel(tag(it), 0) } }
    }

    /** The pairing ended: nothing of that computer is kept. */
    fun forget() {
        clear()
        heard.clear()
        store?.heard = ""
        toOpen = null
    }

    /** Whether the system lets the app post notifications (on Android 13 and later, once the person allowed it). */
    fun allowed(): Boolean = context != null && NotificationManagerCompat.from(context).areNotificationsEnabled() &&
        (Build.VERSION.SDK_INT < 33 || ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED)

    private fun save() {
        store?.recent = JsonArray(recent.map { it.json() }).encoded()
    }

    private fun post(notice: Notice) {
        val context = context ?: return
        if (!allowed()) return
        val manager = NotificationManagerCompat.from(context)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, context.getString(R.string.notices_channel), NotificationManager.IMPORTANCE_DEFAULT))
        val open = Intent(context, MainActivity::class.java).setAction(OPEN).putExtra(EXTRA, notice.json().encoded()).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val tap = PendingIntent.getActivity(context, tag(notice).hashCode(), open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val shown = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notice)
            .setContentTitle(notice.libraryName)
            .setContentText(notice.said)
            .setStyle(NotificationCompat.BigTextStyle().bigText(notice.said))
            .setContentIntent(tap)
            .setAutoCancel(true)
            .build()
        try { manager.notify(tag(notice), 0, shown) } catch (_: SecurityException) {}
    }

    companion object {
        /** How many the shelf keeps. */
        const val KEPT = 20
        const val CHANNEL = "done"
        /** The intent of a notification tapped, and the notice it carries. */
        const val OPEN = "com.wisp.study.android.OPEN_NOTICE"
        const val EXTRA = "notice"

        /** A notice's notification: one per conversation, which a newer word of it replaces, else one per notice. */
        fun tag(notice: Notice): String = notice.library + "/" + notice.conversation.ifEmpty { notice.id }

        /** The notice an intent of a tapped notification carries. */
        fun of(intent: Intent?): Notice? = intent?.takeIf { it.action == OPEN }?.getStringExtra(EXTRA)?.let(::parseJson)?.let { Notice.of(it) }
    }
}

/**
 * Looks at the relay for notices now and then while the app is not open: a periodic job of the system's, at most every
 * 15 minutes and only with a network (the system decides when). Scheduled while a computer is paired.
 */
class NoticeJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        val state = (application as WispApp).state
        state.scope.launch {
            state.lookForNotices()
            jobFinished(params, false)
        }
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean = true

    companion object {
        private const val ID = 4911

        fun schedule(context: Context) {
            val scheduler = context.getSystemService(JobScheduler::class.java) ?: return
            if (scheduler.getPendingJob(ID) != null) return
            val job = JobInfo.Builder(ID, ComponentName(context, NoticeJob::class.java))
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setPeriodic(15 * 60 * 1000L)
                .setPersisted(false)
                .build()
            scheduler.schedule(job)
        }

        fun cancel(context: Context) {
            context.getSystemService(JobScheduler::class.java)?.cancel(ID)
        }
    }
}
