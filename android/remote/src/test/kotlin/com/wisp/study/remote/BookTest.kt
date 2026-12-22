package com.wisp.study.remote

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class BookTest {
    private fun record(vararg files: Triple<String, String, String>) =
        jsonOf("files" to files.map { (id, format, kind) -> mapOf("id" to id, "format" to format, "kind" to kind) })

    @Test
    fun aPapersMainTextIsReadAsAtTheDesk() {
        fun main(vararg files: Triple<String, String, String>) = mainFile(record(*files))?.at("id")?.text
        assertEquals("b", main(Triple("a", "pdf", "supplement"), Triple("b", "epub", "fulltext"), Triple("c", "pdf", "fulltext")))
        assertEquals("c", main(Triple("a", "epub", "supplement"), Triple("b", "txt", "fulltext"), Triple("c", "pdf", "supplement")))
        assertEquals("a", main(Triple("a", "epub", "")))
        assertNull(main(Triple("a", "docx", "fulltext")))
        assertNull(mainFile(null))
    }

    @Test
    fun theContentsSayTheirPages() {
        val book = Book(jsonOf(
            "pages" to listOf(0, 4, 9), "pieces" to listOf(mapOf("kind" to "text")),
            "contents" to listOf(mapOf("depth" to 0, "title" to "One", "piece" to 0), mapOf("depth" to 1, "title" to "Two", "piece" to 4), mapOf("depth" to 0, "title" to "Three", "piece" to 12)),
        ))
        assertEquals(listOf(1, 2, 3), book.headings.map { it.page })
        assertEquals(1, book.current(11))
        assertNull(Book(jsonOf("pages" to listOf(0))).current(3))
        assertEquals(true, Book(jsonOf()).empty)
    }

    @Test
    fun aPictureIsReadOutOfTheBook() {
        val file = File.createTempFile("book", ".pdf")
        try {
            ZipOutputStream(file.outputStream()).use { zip ->
                zip.putNextEntry(ZipEntry("OEBPS/图 1.png"))
                zip.write(ByteArray(100_000) { (it % 7).toByte() })
            }
            EpubFile.open(file)!!.use { book ->
                assertArrayEquals(ByteArray(100_000) { (it % 7).toByte() }, book.file("OEBPS/图 1.png"))
                assertNull(book.file("OEBPS/none.png"))
                assertNull(book.file("../secret"))
            }
            file.writeText("%PDF-1.7")
            assertNull(EpubFile.open(file))
        } finally {
            file.delete()
        }
        assertEquals("image/svg+xml", EpubFile.type("a/b.SVG"))
        assertEquals("application/octet-stream", EpubFile.type("a.b/c"))
    }
}
