package com.wisp.study.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.wisp.study.remote.Ink
import com.wisp.study.remote.PdfCache
import com.wisp.study.remote.RelayPeer
import com.wisp.study.remote.at
import com.wisp.study.remote.randomHex
import com.wisp.study.remote.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.File

/** Explicit transfers are local documents, separate from the library cache. */
class ReadingList(private val context: Context) {
    private val folder = File(context.noBackupFilesDir, "reading").also { it.mkdirs() }
    private val cache = PdfCache(folder)
    private val signature = File(folder, "ink")
    data class Item(val file: File, val title: String)
    var show by mutableStateOf(false)
    var items by mutableStateOf(list())
    var problem by mutableStateOf<String?>(null)
    var receiving by mutableStateOf(false)
    var ink by mutableStateOf(runCatching {
        DataInputStream(signature.inputStream()).use { input ->
            val w = input.readInt()
            val h = input.readInt()
            require(w in 1..640 && h in 1..360)
            Ink(w,h,ByteArray(w*h).also { input.readFully(it) })
        }
    }.getOrNull())

    fun save(value: Ink?) {
        if (value == null) {
            check(signature.delete())
        } else {
            val tmp = File(folder, "ink.tmp")
            DataOutputStream(tmp.outputStream()).use { out ->
                out.writeInt(value.width)
                out.writeInt(value.height)
                out.write(value.mask)
            }
            check(tmp.renameTo(signature))
        }
        ink = value
    }

    private fun title(file: File) = File(folder, file.nameWithoutExtension + ".title")
    private fun list() = folder.listFiles().orEmpty().filter { it.extension == "pdf" && title(it).isFile }
        .sortedByDescending { it.lastModified() }.map { Item(it, title(it).readText()) }

    fun remove(item: Item) {
        if (item.file.delete()) title(item.file).delete() else problem = context.getString(R.string.reading_error)
        items = list()
    }

    suspend fun receive(peer: RelayPeer) {
        receiving = true
        try {
            val pending = peer.waitingPdfs()
            problem = null
            for (item in pending) {
                val id = item.at("id").text
                require(id.matches(Regex("wisp_[0-9a-f]{48}")))
                val file = cache.fetch(id, "", "", peer, reading = true) { _, _ -> }
                withContext(Dispatchers.IO) { title(file).writeText(item.at("title").text) }
                peer.received(id)
                items = list()
            }
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) {
            problem = e.message ?: context.getString(R.string.reading_error)
            items = list()
        } finally { receiving = false }
    }

    suspend fun take(files: List<SharedFile>): Boolean {
        return try {
            withContext(Dispatchers.IO) {
                val copies = mutableListOf<File>()
                try {
                    for (source in files) {
                        val copy = File(folder, randomHex() + ".pdf")
                        copies.add(copy)
                        source.file.copyTo(copy)
                        title(copy).writeText(source.name)
                    }
                } catch (e: Exception) {
                    copies.forEach { it.delete(); title(it).delete() }
                    throw e
                }
            }
            items = list()
            problem = null
            true
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { problem = context.getString(R.string.reading_error); false }
    }

    suspend fun extract(uri: Uri): Ink? = withContext(Dispatchers.IO) {
        val bitmap = ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, uri)) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            val size = info.size
            val scale = minOf(640f/size.width, 360f/size.height)
            decoder.setTargetSize((size.width*scale).toInt().coerceIn(1,640), (size.height*scale).toInt().coerceIn(1,360))
        }
        val pixels = IntArray(bitmap.width * bitmap.height)
        bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
        Ink.extract(bitmap.width, bitmap.height, pixels)
    }
}

internal fun String.pdfStem() = if (endsWith(".pdf", true)) dropLast(4) else this

fun Ink.bitmap(): Bitmap = Bitmap.createBitmap(pixels(), width, height, Bitmap.Config.ARGB_8888)
