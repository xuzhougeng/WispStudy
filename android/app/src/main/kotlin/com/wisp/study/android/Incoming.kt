package com.wisp.study.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.OpenableColumns
import com.wisp.study.remote.FileKinds
import com.wisp.study.remote.Outbox
import com.wisp.study.remote.randomHex
import java.io.File

/** A file shared in or chosen, copied into the app's storage at once: what another app lends is not lent for long. */
data class SharedFile(val name: String, val file: File, val size: Long)

/** What was shared in (or chosen in the add sheet), waiting for its library: a text, files, and why some were left out. */
data class Shared(val text: String, val files: List<SharedFile> = emptyList(), val notes: List<String> = emptyList())

/** Shared files, read from the addresses other apps lend and copied under `files/incoming` until they go into the 待发箱. */
object Incoming {
    fun folder(context: Context) = File(context.filesDir, "incoming")

    /** The addresses of the files an intent carries: `EXTRA_STREAM` (one or many), or its data for `ACTION_VIEW`. */
    fun uris(intent: Intent): List<Uri> {
        if (intent.action == Intent.ACTION_VIEW) return listOfNotNull(intent.data)
        @Suppress("DEPRECATION")
        val many = if (Build.VERSION.SDK_INT >= 33) intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java) else intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)
        if (!many.isNullOrEmpty()) return many
        @Suppress("DEPRECATION")
        val one = if (Build.VERSION.SDK_INT >= 33) intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java) else intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
        return listOfNotNull(one)
    }

    /** How many files an intent carries, for [Sharing.what]. */
    fun count(intent: Intent): Int = if (intent.action == Intent.ACTION_VIEW) 0 else uris(intent).size

    /**
     * Copies the bytes of [uri] into the app's storage, and checks that the computer would take them (a PDF, or a file
     * of references). The file, or the sentence that says why not. Called off the main thread.
     */
    fun copy(context: Context, uri: Uri): Pair<SharedFile?, String?> {
        val resolver = context.contentResolver
        var display: String? = null
        var declared: Long? = null
        try {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) {
                    cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME).takeIf { it >= 0 && !cursor.isNull(it) }?.let { display = cursor.getString(it) }
                    cursor.getColumnIndex(OpenableColumns.SIZE).takeIf { it >= 0 && !cursor.isNull(it) }?.let { declared = cursor.getLong(it) }
                }
            }
        } catch (_: Exception) {}
        val named = Sharing.name(display, uri.lastPathSegment, pdf = false)
        if ((declared ?: 0) > Outbox.UPLOAD_MOST) return null to context.getString(R.string.add_file_too_large, named)
        val target = File(folder(context).also { it.mkdirs() }, randomHex())
        val head = ByteArray(1024)
        var headSize = 0
        var size = 0L
        try {
            val input = resolver.openInputStream(uri) ?: return null to context.getString(R.string.add_file_unreadable, named)
            input.use { source ->
                target.outputStream().use { out ->
                    val buffer = ByteArray(64 * 1024)
                    while (true) {
                        val n = source.read(buffer)
                        if (n < 0) break
                        if (headSize < head.size) { val take = minOf(n, head.size - headSize); System.arraycopy(buffer, 0, head, headSize, take); headSize += take }
                        size += n
                        if (size > Outbox.UPLOAD_MOST) { target.delete(); return null to context.getString(R.string.add_file_too_large, named) }
                        out.write(buffer, 0, n)
                    }
                }
            }
        } catch (_: Exception) {
            target.delete()
            return null to context.getString(R.string.add_file_unreadable, named)
        }
        val kind = FileKinds.of(named, head.copyOf(headSize))
        if (kind == null || size == 0L) {
            target.delete()
            return null to context.getString(R.string.add_file_refused, named)
        }
        return SharedFile(Sharing.name(display, uri.lastPathSegment, pdf = kind == FileKinds.Kind.PDF), target, size) to null
    }

    /** Copies of what was shared and not added (the sheet left): let go. */
    fun letGo(files: List<SharedFile>) = files.forEach { it.file.delete() }

    /** Copies left behind by a sheet the app was stopped under, a day old or more. */
    fun sweep(context: Context, nowMs: Long = System.currentTimeMillis()) {
        folder(context).listFiles()?.filter { nowMs - it.lastModified() > 24 * 60 * 60 * 1000L }?.forEach { it.delete() }
    }
}
