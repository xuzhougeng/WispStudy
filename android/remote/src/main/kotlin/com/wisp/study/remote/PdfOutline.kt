package com.wisp.study.remote

import java.io.ByteArrayOutputStream
import java.io.File
import java.util.zip.Inflater

/**
 * A heading of a PDF's outline (its bookmarks), flattened in reading order: its title, how deep it stands, its page
 * (from 0), and where on the page it begins ([top], in the page's points from its bottom; null for the page's top).
 */
data class OutlineEntry(val title: String, val depth: Int, val page: Int, val top: Float? = null)

/**
 * Reads a PDF's outline from the file itself: Android's `PdfRenderer` gives none. Objects are found by scanning for
 * them (so a broken cross-reference table does not matter) and in compressed object streams; destinations may be
 * explicit, named in the catalog's `/Dests` or in its `/Names` tree, or the `/D` of a GoTo action. An encrypted PDF's
 * titles cannot be read without its key: it has no outline here.
 */
object PdfOutline {
    /** Files larger than this are not read whole for their outline. */
    const val MAX_BYTES = 200L * 1024 * 1024

    fun read(file: File): List<OutlineEntry> =
        if (!file.isFile || file.length() > MAX_BYTES) emptyList() else runCatching { read(file.readBytes()) }.getOrDefault(emptyList())

    /** The outline, every level; an entry that goes nowhere takes its first child's page, or is left out. */
    fun read(bytes: ByteArray): List<OutlineEntry> = try {
        PdfObjects(bytes).outline()
    } catch (_: Exception) {
        emptyList()
    } catch (_: StackOverflowError) {
        emptyList()
    }

    /** The entry the page (from 0) is under: the last that starts on it or before. */
    fun current(entries: List<OutlineEntry>, page: Int): Int? = entries.indexOfLast { it.page <= page }.takeIf { it >= 0 }
}

private class PdfString(val bytes: ByteArray) {
    /** The bytes as they are, for comparing keys of a name tree. */
    val raw: String get() = String(bytes, Charsets.ISO_8859_1)
}

private data class PdfName(val name: String)
private data class Ref(val num: Int)
private data class Keyword(val word: String)
private class Stream(val dict: Map<String, Any?>, val data: ByteArray)
private object End

private fun white(b: Int) = b == 0 || b == 9 || b == 10 || b == 12 || b == 13 || b == 32
private fun delimiter(b: Int) = b == '('.code || b == ')'.code || b == '<'.code || b == '>'.code || b == '['.code || b == ']'.code ||
    b == '{'.code || b == '}'.code || b == '/'.code || b == '%'.code
private fun digit(b: Int) = b in '0'.code..'9'.code

/** The objects of a PDF in memory, each parsed when first asked for. */
private class PdfObjects(private val d: ByteArray) {
    /** Object number → the offset just after its `obj`; a later one (an incremental update) wins. */
    private val direct = HashMap<Int, Int>()
    /** Object number → the object stream holding it and its offset there. */
    private val packed = HashMap<Int, Pair<Int, Int>>()
    private val unpacked = HashMap<Int, Pair<ByteArray, Int>>()
    private val cache = HashMap<Int, Any?>()
    private val loading = HashSet<Int>()

    init {
        var i = find("obj", 0)
        while (i >= 0) {
            val after = i + 3
            if (i > 0 && white(byte(i - 1)) && (after >= d.size || white(byte(after)) || delimiter(byte(after)))) objectBefore(i)?.let { direct[it] = after }
            i = find("obj", after)
        }
        // Objects packed in object streams, the streams in the order they stand.
        for (stream in owners("/ObjStm").sortedBy { direct[it] }) unpack(stream)
    }

    private fun byte(i: Int) = d[i].toInt() and 0xFF

    /** The number of the object whose `N G obj` ends at [at], if that is what stands there. */
    private fun objectBefore(at: Int): Int? {
        var j = at - 1
        while (j >= 0 && white(byte(j))) j--
        val genEnd = j + 1
        while (j >= 0 && digit(byte(j))) j--
        if (j + 1 == genEnd) return null
        while (j >= 0 && white(byte(j))) j--
        val numEnd = j + 1
        while (j >= 0 && digit(byte(j))) j--
        val numStart = j + 1
        if (numStart == numEnd || numEnd - numStart > 9) return null
        if (j >= 0 && !white(byte(j)) && !delimiter(byte(j))) return null
        return String(d, numStart, numEnd - numStart, Charsets.ISO_8859_1).toInt()
    }

    private fun find(text: String, from: Int): Int {
        val first = text[0].code.toByte()
        var i = from
        val last = d.size - text.length
        outer@ while (i <= last) {
            if (d[i] != first) { i++; continue }
            for (k in 1 until text.length) if (d[i + k] != text[k].code.toByte()) { i++; continue@outer }
            return i
        }
        return -1
    }

    /** The direct objects in whose text [marker] stands (`/ObjStm`, `/XRef`, `/Catalog`), by where they begin. */
    private fun owners(marker: String): List<Int> {
        val starts = direct.entries.sortedBy { it.value }
        val found = LinkedHashSet<Int>()
        var i = find(marker, 0)
        while (i >= 0) {
            // The last object begun before the marker.
            var lo = 0
            var hi = starts.size - 1
            var owner = -1
            while (lo <= hi) {
                val mid = (lo + hi) ushr 1
                if (starts[mid].value <= i) { owner = mid; lo = mid + 1 } else hi = mid - 1
            }
            if (owner >= 0) found.add(starts[owner].key)
            i = find(marker, i + marker.length)
        }
        return found.toList()
    }

    private fun unpack(number: Int) {
        val stream = load(number) as? Stream ?: return
        if (name(stream.dict["Type"]) != "ObjStm") return
        val data = decode(stream) ?: return
        val count = (resolve(stream.dict["N"]) as? Double)?.toInt() ?: return
        val first = (resolve(stream.dict["First"]) as? Double)?.toInt() ?: return
        unpacked[number] = data to first
        val lexer = Lexer(data, 0)
        repeat(count) {
            val num = (lexer.next() as? Double)?.toInt() ?: return
            val offset = (lexer.next() as? Double)?.toInt() ?: return
            if (num !in direct) packed[num] = number to offset
        }
    }

    fun resolve(value: Any?, depth: Int = 0): Any? = if (value is Ref && depth < 32) resolve(load(value.num), depth + 1) else value

    private fun load(num: Int): Any? {
        if (num in cache) return cache[num]
        if (!loading.add(num)) return null
        val value = try {
            direct[num]?.let { parseAt(d, it, top = true) } ?: packed[num]?.let { (stream, offset) ->
                if (stream !in unpacked) unpack(stream)
                unpacked[stream]?.let { (data, first) -> parseAt(data, first + offset, top = false) }
            }
        } finally {
            loading.remove(num)
        }
        cache[num] = value
        return value
    }

    /** The object at [offset]; at the top of the file, a dictionary followed by `stream` is that stream. */
    private fun parseAt(data: ByteArray, offset: Int, top: Boolean): Any? {
        val lexer = Lexer(data, offset)
        val value = lexer.next()
        if (!top || value !is Map<*, *>) return value.takeUnless { it is Keyword || it === End }
        @Suppress("UNCHECKED_CAST") val dict = value as Map<String, Any?>
        lexer.skip()
        if (!lexer.startsWith("stream")) return dict
        var start = lexer.p + 6
        if (start < data.size && data[start] == '\r'.code.toByte()) start++
        if (start < data.size && data[start] == '\n'.code.toByte()) start++
        val length = (resolve(dict["Length"]) as? Double)?.toInt()
        val end = if (length != null && length >= 0 && start + length <= data.size && Lexer(data, start + length).also { it.skip() }.startsWith("endstream")) start + length
        else {
            var e = find("endstream", start).takeIf { it >= 0 } ?: data.size
            while (e > start && (data[e - 1] == '\n'.code.toByte() || data[e - 1] == '\r'.code.toByte())) e--
            e
        }
        return Stream(dict, data.copyOfRange(start, end))
    }

    private fun decode(stream: Stream): ByteArray? {
        val filters = when (val f = resolve(stream.dict["Filter"])) {
            null -> emptyList()
            is PdfName -> listOf(f.name)
            is List<*> -> f.map { name(resolve(it)) }
            else -> return null
        }
        var data = stream.data
        for (filter in filters) data = if (filter == "FlateDecode" || filter == "Fl") inflate(data) ?: return null else return null
        return data
    }

    private fun inflate(data: ByteArray): ByteArray? {
        for (nowrap in listOf(false, true)) {
            val inflater = Inflater(nowrap)
            try {
                inflater.setInput(data)
                val out = ByteArrayOutputStream(data.size * 3)
                val buffer = ByteArray(16 * 1024)
                while (!inflater.finished()) {
                    val n = inflater.inflate(buffer)
                    if (n == 0 && (inflater.needsInput() || inflater.needsDictionary())) break
                    out.write(buffer, 0, n)
                }
                if (out.size() > 0) return out.toByteArray()
            } catch (_: Exception) {
            } finally {
                inflater.end()
            }
        }
        return null
    }

    private fun name(value: Any?): String? = (value as? PdfName)?.name

    @Suppress("UNCHECKED_CAST")
    private fun dict(value: Any?): Map<String, Any?>? = when (val v = resolve(value)) {
        is Map<*, *> -> v as Map<String, Any?>
        is Stream -> v.dict
        else -> null
    }

    /** The document catalog, and whether the PDF is encrypted: from the last trailer, else the last cross-reference stream, else any catalog. */
    private fun catalog(): Pair<Map<String, Any?>?, Boolean> {
        var at = d.size
        while (true) {
            at = lastIndexOf("trailer", at - 1)
            if (at < 0) break
            val trailer = Lexer(d, at + 7).next() as? Map<*, *> ?: continue
            if (trailer["Encrypt"] != null) return null to true
            dict(trailer["Root"])?.let { return it to false }
        }
        for (number in owners("/XRef").sortedByDescending { direct[it] }) {
            val stream = load(number) as? Stream ?: continue
            if (name(stream.dict["Type"]) != "XRef") continue
            if (stream.dict["Encrypt"] != null) return null to true
            dict(stream.dict["Root"])?.let { return it to false }
        }
        for (number in owners("/Catalog").sortedByDescending { direct[it] }) {
            val catalog = dict(Ref(number)) ?: continue
            if (name(catalog["Type"]) == "Catalog") return catalog to false
        }
        return null to false
    }

    private fun lastIndexOf(text: String, before: Int): Int {
        var i = minOf(before, d.size - text.length)
        while (i >= 0) {
            var k = 0
            while (k < text.length && d[i + k] == text[k].code.toByte()) k++
            if (k == text.length) return i
            i--
        }
        return -1
    }

    /** Page object number → its index, walking the page tree in order. */
    private fun pages(catalog: Map<String, Any?>): Map<Int, Int> {
        val index = HashMap<Int, Int>()
        val seen = HashSet<Int>()
        var count = 0
        fun walk(node: Any?, depth: Int) {
            if (depth > 64) return
            val number = (node as? Ref)?.num
            if (number != null && !seen.add(number)) return
            val page = dict(node) ?: return
            val kids = resolve(page["Kids"]) as? List<*>
            if (kids != null && name(page["Type"]) != "Page") kids.forEach { walk(it, depth + 1) }
            else {
                if (number != null) index[number] = count
                count++
            }
        }
        walk(catalog["Pages"], 0)
        return index
    }

    private var names: Map<String, Any?>? = null

    /** The named destinations: the catalog's `/Dests` dictionary and its `/Names` → `/Dests` tree. */
    private fun named(catalog: Map<String, Any?>): Map<String, Any?> = names ?: HashMap<String, Any?>().also { found ->
        dict(catalog["Dests"])?.forEach { (key, value) -> found[key] = value }
        val seen = HashSet<Int>()
        fun walk(node: Any?, depth: Int) {
            if (depth > 32 || found.size > 100_000) return
            (node as? Ref)?.let { if (!seen.add(it.num)) return }
            val tree = dict(node) ?: return
            (resolve(tree["Names"]) as? List<*>)?.chunked(2)?.forEach { pair ->
                val key = resolve(pair[0])
                val text = (key as? PdfString)?.raw ?: name(key) ?: return@forEach
                if (pair.size == 2) found[text] = pair[1]
            }
            (resolve(tree["Kids"]) as? List<*>)?.forEach { walk(it, depth + 1) }
        }
        walk(dict(catalog["Names"])?.get("Dests"), 0)
        names = found
    }

    /** Where a destination goes: its page and the top of it, if it says one. */
    private fun destination(value: Any?, catalog: Map<String, Any?>, pages: Map<Int, Int>, depth: Int = 0): Pair<Int, Float?>? {
        if (depth > 8) return null
        return when (val v = resolve(value)) {
            is List<*> -> {
                val page = when (val target = v.firstOrNull()) {
                    is Ref -> pages[target.num]
                    is Double -> target.toInt().takeIf { it >= 0 && it < pages.size.coerceAtLeast(1) }
                    else -> null
                } ?: return null
                val top = when (name(v.getOrNull(1))) {
                    "XYZ" -> v.getOrNull(3)
                    "FitH", "FitBH" -> v.getOrNull(2)
                    "FitR" -> v.getOrNull(5)
                    else -> null
                }
                page to (resolve(top) as? Double)?.toFloat()
            }
            is PdfName -> destination(named(catalog)[v.name], catalog, pages, depth + 1)
            is PdfString -> destination(named(catalog)[v.raw], catalog, pages, depth + 1)
            is Map<*, *> -> destination(v["D"], catalog, pages, depth + 1)
            else -> null
        }
    }

    fun outline(): List<OutlineEntry> {
        val (catalog, encrypted) = catalog()
        if (encrypted || catalog == null) return emptyList()
        val outlines = dict(catalog["Outlines"]) ?: return emptyList()
        val pages = pages(catalog)
        val entries = ArrayList<OutlineEntry>()
        val seen = HashSet<Int>()
        fun walk(first: Any?, depth: Int) {
            var item = first
            while (item != null && depth < 16 && entries.size < 5000) {
                (item as? Ref)?.let { if (!seen.add(it.num)) return }
                val node = dict(item) ?: return
                val title = text(resolve(node["Title"]))
                val action = dict(node["A"])?.takeIf { name(it["S"]) == "GoTo" }
                val place = destination(node["Dest"] ?: action?.get("D"), catalog, pages)
                val at = entries.size
                walk(node["First"], depth + 1)
                // An entry with no page of its own goes where its first child goes.
                val page = place?.first ?: entries.getOrNull(at)?.page
                if (page != null && title.isNotEmpty()) entries.add(at, OutlineEntry(title, depth, page, place?.second))
                item = node["Next"]
            }
        }
        walk(outlines["First"], 0)
        return entries
    }
}

/** A PDF's text string as text: UTF-16 with its mark, UTF-8 with its mark, else PDFDocEncoding; white space made single. */
private fun text(value: Any?): String {
    val bytes = (value as? PdfString)?.bytes ?: return ""
    val decoded = when {
        bytes.size >= 2 && bytes[0] == 0xFE.toByte() && bytes[1] == 0xFF.toByte() -> String(bytes, 2, bytes.size - 2, Charsets.UTF_16BE)
        bytes.size >= 2 && bytes[0] == 0xFF.toByte() && bytes[1] == 0xFE.toByte() -> String(bytes, 2, bytes.size - 2, Charsets.UTF_16LE)
        bytes.size >= 3 && bytes[0] == 0xEF.toByte() && bytes[1] == 0xBB.toByte() && bytes[2] == 0xBF.toByte() -> String(bytes, 3, bytes.size - 3, Charsets.UTF_8)
        else -> buildString { for (b in bytes) append(pdfDoc(b.toInt() and 0xFF)) }
    }
    return decoded.filter { !it.isISOControl() || it.isWhitespace() }.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ")
}

/** PDFDocEncoding: Latin-1 but for the range 0x80–0x9F and a few marks below 0x20. */
private fun pdfDoc(b: Int): Char = when (b) {
    in 0x80..0x9F -> "•†‡…—–ƒ⁄‹›−‰„“”‘’‚™ﬁﬂŁŒŠŸŽıłœšž�"[b - 0x80]
    0x18 -> '˘'; 0x19 -> 'ˇ'; 0x1A -> 'ˆ'; 0x1B -> '˙'; 0x1C -> '˝'; 0x1D -> '˛'; 0x1E -> '˚'; 0x1F -> '˜'
    0xA0 -> '€'
    0xAD -> '�'
    else -> b.toChar()
}

/** The tokens and objects of a PDF's text, from [p]. */
private class Lexer(private val d: ByteArray, var p: Int) {
    private fun byte(i: Int) = d[i].toInt() and 0xFF

    fun skip() {
        while (p < d.size) {
            val b = byte(p)
            if (white(b)) p++
            else if (b == '%'.code) { while (p < d.size && byte(p) != 10 && byte(p) != 13) p++ }
            else return
        }
    }

    fun startsWith(text: String): Boolean {
        if (p + text.length > d.size) return false
        for (k in text.indices) if (d[p + k] != text[k].code.toByte()) return false
        return true
    }

    /** The next object, or a [Keyword] (`]`, `>>`, `obj`, `stream` …), or [End]. */
    fun next(depth: Int = 0): Any? {
        skip()
        if (p >= d.size || depth > 64) return End
        val b = byte(p)
        return when {
            b == '/'.code -> PdfName(nameToken())
            b == '('.code -> PdfString(literal())
            b == '<'.code && p + 1 < d.size && byte(p + 1) == '<'.code -> { p += 2; dictionary(depth) }
            b == '<'.code -> PdfString(hex())
            b == '>'.code && p + 1 < d.size && byte(p + 1) == '>'.code -> { p += 2; Keyword(">>") }
            b == '['.code -> { p++; array(depth) }
            b == ']'.code -> { p++; Keyword("]") }
            digit(b) || b == '+'.code || b == '-'.code || b == '.'.code -> number()
            else -> {
                val start = p
                while (p < d.size && !white(byte(p)) && !delimiter(byte(p))) p++
                if (p == start) p++
                when (val word = String(d, start, p - start, Charsets.ISO_8859_1)) {
                    "true" -> true
                    "false" -> false
                    "null" -> null
                    else -> Keyword(word)
                }
            }
        }
    }

    private fun dictionary(depth: Int): Map<String, Any?> {
        val map = LinkedHashMap<String, Any?>()
        while (true) {
            val key = next(depth + 1)
            if (key !is PdfName) return map
            val value = next(depth + 1)
            if (value is Keyword || value === End) return map
            map[key.name] = value
        }
    }

    private fun array(depth: Int): List<Any?> {
        val list = ArrayList<Any?>()
        while (true) {
            val item = next(depth + 1)
            if (item === End || item is Keyword) return list
            list.add(item)
        }
    }

    /** A number, or `N G R`: a reference. */
    private fun number(): Any? {
        val start = p
        p++
        while (p < d.size && (digit(byte(p)) || byte(p) == '.'.code)) p++
        val text = String(d, start, p - start, Charsets.ISO_8859_1)
        val value = text.toDoubleOrNull() ?: return null
        if (text.all { it.isDigit() }) {
            val back = p
            skip()
            val genStart = p
            while (p < d.size && digit(byte(p))) p++
            if (p > genStart) {
                skip()
                if (p < d.size && byte(p) == 'R'.code && (p + 1 >= d.size || white(byte(p + 1)) || delimiter(byte(p + 1)))) {
                    p++
                    return Ref(text.toIntOrNull() ?: return null)
                }
            }
            p = back
        }
        return value
    }

    private fun nameToken(): String {
        p++
        val out = ByteArrayOutputStream()
        while (p < d.size && !white(byte(p)) && !delimiter(byte(p))) {
            if (byte(p) == '#'.code && p + 2 < d.size) {
                val code = String(d, p + 1, 2, Charsets.ISO_8859_1).toIntOrNull(16)
                if (code != null) { out.write(code); p += 3; continue }
            }
            out.write(byte(p)); p++
        }
        return String(out.toByteArray(), Charsets.ISO_8859_1)
    }

    private fun literal(): ByteArray {
        p++
        val out = ByteArrayOutputStream()
        var nest = 1
        while (p < d.size) {
            val b = byte(p++)
            when (b) {
                '('.code -> { nest++; out.write(b) }
                ')'.code -> { if (--nest == 0) return out.toByteArray(); out.write(b) }
                '\\'.code -> {
                    if (p >= d.size) break
                    val e = byte(p++)
                    when (e) {
                        'n'.code -> out.write(10)
                        'r'.code -> out.write(13)
                        't'.code -> out.write(9)
                        'b'.code -> out.write(8)
                        'f'.code -> out.write(12)
                        13 -> if (p < d.size && byte(p) == 10) p++
                        10 -> {}
                        in '0'.code..'7'.code -> {
                            var code = e - '0'.code
                            var k = 0
                            while (k < 2 && p < d.size && byte(p) in '0'.code..'7'.code) { code = code * 8 + (byte(p) - '0'.code); p++; k++ }
                            out.write(code and 0xFF)
                        }
                        else -> out.write(e)
                    }
                }
                else -> out.write(b)
            }
        }
        return out.toByteArray()
    }

    private fun hex(): ByteArray {
        p++
        val digits = StringBuilder()
        while (p < d.size && byte(p) != '>'.code) {
            val c = byte(p++).toChar()
            if (c.isLetterOrDigit()) digits.append(c)
        }
        p++
        if (digits.length % 2 == 1) digits.append('0')
        return ByteArray(digits.length / 2) { digits.substring(it * 2, it * 2 + 2).toIntOrNull(16)?.toByte() ?: 0 }
    }
}
