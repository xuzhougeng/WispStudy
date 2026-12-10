package com.wisp.study.remote

/**
 * The page each PDF was left at, kept on the phone (never told to the computer) by library, paper and file, so a PDF
 * opened again without a page of its own (a citation's) opens where it was left. The demo's are kept apart. Kept as
 * one text through [load] and [save] (the app's preferences), a line a PDF, the one left last at the end.
 */
class PdfPlaces(private val load: () -> String?, private val save: (String) -> Unit, private val cap: Int = CAP) {
    companion object {
        /** The most kept: the PDFs left longest ago go first. */
        const val CAP = 500

        fun key(library: String, paper: String, file: String, demo: Boolean): String =
            (if (demo) "demo/" else "") + listOf(library, paper, file).joinToString("/") { it.filter { c -> c != '\t' && c != '\n' } }
    }

    private fun read(): LinkedHashMap<String, Int> {
        val pages = LinkedHashMap<String, Int>()
        for (line in load().orEmpty().lineSequence()) {
            val tab = line.lastIndexOf('\t')
            if (tab <= 0) continue
            line.substring(tab + 1).toIntOrNull()?.let { pages[line.substring(0, tab)] = it }
        }
        return pages
    }

    /** The page (from 1) the PDF was left at. */
    fun page(library: String, paper: String, file: String, demo: Boolean): Int? = read()[key(library, paper, file, demo)]

    fun keep(page: Int, library: String, paper: String, file: String, demo: Boolean) {
        if (page <= 0 || file.isEmpty()) return
        val key = key(library, paper, file, demo)
        val pages = read()
        if (pages[key] == page && pages.keys.lastOrNull() == key) return
        pages.remove(key)
        pages[key] = page
        while (pages.size > cap) pages.remove(pages.keys.first())
        save(pages.entries.joinToString("\n") { "${it.key}\t${it.value}" })
    }
}

/** Which of a search's matches is shown, by the pages (from 0) they are on, in document order. */
data class Finds(val pages: List<Int> = emptyList(), val index: Int? = null) {
    companion object {
        /**
         * The matches of a new search, the first shown being the first on the page being read or after it (else the
         * first of all): a search does not take the reader back to page 1.
         */
        fun from(pages: List<Int>, page: Int): Finds =
            Finds(pages, if (pages.isEmpty()) null else pages.indexOfFirst { it >= page }.takeIf { it >= 0 } ?: 0)
    }

    /** The next (1) or previous (-1) match, round the end. */
    fun step(by: Int): Finds {
        val index = index ?: return this
        if (pages.isEmpty()) return this
        return copy(index = ((index + by) % pages.size + pages.size) % pages.size)
    }
}

/**
 * A selection made by a finger widened to whole words, as a text field's is: [start] and [end] are places between
 * characters of a page's [text] (a long press without moving is one place). Each end that stands in or against a word
 * takes the whole word; a Han character is a word of its own. Null when there is nothing but white space.
 */
fun wordSpan(text: String, start: Int, end: Int): IntRange? {
    if (text.isEmpty()) return null
    val point = start == end
    var s = minOf(start, end).coerceIn(0, text.length)
    var e = maxOf(start, end).coerceIn(0, text.length)
    fun inWord(i: Int): Boolean {
        if (i !in text.indices) return false
        val c = text[i]
        if (c.isLetterOrDigit()) return Character.UnicodeScript.of(c.code) != Character.UnicodeScript.HAN
        // An apostrophe or hyphen inside a word ("cell's", "stem-cell") is part of it.
        return (c == '\'' || c == '’' || c == '-') && i > 0 && i + 1 < text.length && text[i - 1].isLetter() && text[i + 1].isLetter()
    }
    // The start: the word it stands in, or (a point at a word's end) the word just before it.
    if (inWord(s)) { while (inWord(s - 1)) s-- }
    else if (point && inWord(s - 1)) { s--; while (inWord(s - 1)) s--; e = s }
    // The end: the word it stands against.
    if (inWord(e - 1) || (point && inWord(e))) { if (point && !inWord(e - 1)) e++; while (inWord(e)) e++ }
    if (e <= s) {
        // A point on a sign or a Han character: that character.
        if (s < text.length && !text[s].isWhitespace()) e = s + 1 else return null
    }
    if (text.substring(s, e).isBlank()) return null
    return s until e
}
