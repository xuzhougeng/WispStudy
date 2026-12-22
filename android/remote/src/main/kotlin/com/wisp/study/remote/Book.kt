package com.wisp.study.remote

import kotlinx.serialization.json.JsonElement
import java.io.File
import java.util.zip.ZipFile

/**
 * The paper's main text among the files `get_paper` lists, as the desk has it: the first full text that is a PDF or an
 * EPUB, the one its citations count pages by; without one the first PDF, then the first EPUB.
 */
fun mainFile(record: JsonElement?): JsonElement? {
    val files = record.at("files").list
    fun isPdf(file: JsonElement) = file.at("format").text == "pdf"
    return files.firstOrNull { it.at("kind").text == "fulltext" && (isPdf(it) || it.isEpub) } ?: files.firstOrNull(::isPdf) ?: files.firstOrNull { it.isEpub }
}

/** A file of a paper that is an EPUB. */
val JsonElement.isEpub: Boolean get() = at("format").text == "epub"

/**
 * A book as the computer read it (`read_book`): its pages (each the piece it begins at, pieces from 0), its contents,
 * and the whole answer, which the page that draws it is given (docs/dev/mobile.md, "The EPUB reader").
 */
class Book(val json: JsonElement) {
    val pages: List<Int> = json.at("pages").list.map { it.int ?: 0 }
    val headings: List<Heading> = json.at("contents").list.map { entry ->
        val piece = entry.at("piece").int ?: 0
        Heading(entry.at("title").text, entry.at("depth").int ?: 0, piece, maxOf(pages.indexOfLast { it <= piece }, 0) + 1)
    }
    val empty: Boolean get() = json.at("pieces").list.isEmpty()

    /** A heading of the contents, the piece it leads to and that piece's page (from 1). */
    data class Heading(val title: String, val depth: Int, val piece: Int, val page: Int)

    /** The heading [piece] is under: the last that starts at it or before. */
    fun current(piece: Int): Int? = headings.indexOfLast { it.piece <= piece }.takeIf { it >= 0 }
}

/** An EPUB's file, which is a zip: the pictures of a book are read out of it as its page asks for them. */
class EpubFile private constructor(private val zip: ZipFile) : AutoCloseable {
    companion object {
        /** A picture larger than this is not drawn on a phone. */
        const val MAX_BYTES = 64 * 1024 * 1024

        /** The book's file; null when it is no zip. */
        fun open(file: File): EpubFile? = try { EpubFile(ZipFile(file)) } catch (_: Exception) { null }

        /** What a picture is, by its name's ending. */
        fun type(name: String): String = when (name.substringAfterLast('.', "").lowercase()) {
            "jpg", "jpeg" -> "image/jpeg"
            "png" -> "image/png"
            "gif" -> "image/gif"
            "webp" -> "image/webp"
            "svg" -> "image/svg+xml"
            "bmp" -> "image/bmp"
            "avif" -> "image/avif"
            else -> "application/octet-stream"
        }
    }

    /** A file of the book by its path; null when it has none, or a broken or too large one. */
    fun file(path: String): ByteArray? = try {
        zip.getEntry(path)?.takeIf { !it.isDirectory }?.let { entry ->
            zip.getInputStream(entry).use { input ->
                // The size a zip says is not to be trusted: what comes out is counted.
                val out = java.io.ByteArrayOutputStream()
                val part = ByteArray(64 * 1024)
                while (true) {
                    val count = input.read(part)
                    if (count < 0) break
                    if (out.size() + count > MAX_BYTES) return null
                    out.write(part, 0, count)
                }
                out.toByteArray()
            }
        }
    } catch (_: Exception) {
        null
    }

    override fun close() { runCatching { zip.close() } }
}
