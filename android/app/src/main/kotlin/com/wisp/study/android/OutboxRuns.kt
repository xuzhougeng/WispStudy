package com.wisp.study.android

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import com.wisp.study.remote.OutboxItem
import java.util.concurrent.TimeUnit

/**
 * Sends the 待发箱 while the app is not open: one job a pairing, run by WorkManager once a network is there
 * (`CONNECTED`), which asks the relay whether the computer is there and, if it is, sends what waits. Tried again later
 * (WorkManager's backoff, from a minute) while something waits. docs/dev/mobile.md, "待发箱 and what is shared in".
 */
class OutboxWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val state = (applicationContext as WispApp).state
        val room = inputData.getString(ROOM) ?: return Result.success()
        return if (state.sendOutboxInBackground(room)) Result.success() else Result.retry()
    }

    companion object {
        private const val ROOM = "room"

        private fun name(room: String) = "outbox-" + room.take(12)

        /** Has what waits for this pairing sent once a network is there; a job already waiting is kept. */
        fun schedule(context: Context, room: String) {
            val work = OneTimeWorkRequestBuilder<OutboxWorker>()
                .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
                .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 1, TimeUnit.MINUTES)
                .setInputData(workDataOf(ROOM to room))
                .build()
            try { WorkManager.getInstance(context).enqueueUniqueWork(name(room), ExistingWorkPolicy.KEEP, work) } catch (_: Exception) {}
        }

        fun cancel(context: Context, room: String) {
            try { WorkManager.getInstance(context).cancelUniqueWork(name(room)) } catch (_: Exception) {}
        }
    }
}

/** The notification of items the computer took while the app was not in front: 「已加入：…」, or one for several. */
object OutboxNotes {
    /** The intent of the notification tapped: the 待发箱. */
    const val OPEN = "com.wisp.study.android.OPEN_OUTBOX"
    private const val TAG = "outbox"

    fun post(context: Context, notices: Notices, done: List<OutboxItem>) {
        if (done.isEmpty() || !notices.allowed()) return
        val manager = NotificationManagerCompat.from(context)
        manager.createNotificationChannel(NotificationChannel(Notices.CHANNEL, context.getString(R.string.notices_channel), NotificationManager.IMPORTANCE_DEFAULT))
        val said = if (done.size == 1) context.getString(R.string.outbox_done_one, done[0].shown.ifEmpty { context.getString(R.string.untitled) })
        else context.resources.getQuantityString(R.plurals.outbox_done_many, done.size, done.size)
        val title = done.map { it.libraryName }.distinct().singleOrNull() ?: context.getString(R.string.outbox)
        val open = Intent(context, MainActivity::class.java).setAction(OPEN).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val tap = PendingIntent.getActivity(context, TAG.hashCode(), open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val shown = NotificationCompat.Builder(context, Notices.CHANNEL)
            .setSmallIcon(R.drawable.ic_notice)
            .setContentTitle(title)
            .setContentText(said)
            .setStyle(NotificationCompat.BigTextStyle().bigText(said))
            .setContentIntent(tap)
            .setAutoCancel(true)
            .build()
        try { manager.notify(TAG, 0, shown) } catch (_: SecurityException) {}
    }
}
