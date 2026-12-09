package com.wisp.study.remote

import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject

/**
 * 笔记 as the desktop's page lists them (`list_notes`): a paper's own notes, and the marks on its PDFs that say
 * something (a comment, a highlight, an underline), the latest written first. As the iPhone reads them.
 */
object Notebook {
    enum class Kind(val key: String) {
        NOTES("notes"), COMMENTS("comments"), HIGHLIGHTS("highlights"), UNDERLINES("underlines");

        companion object {
            fun of(key: String) = entries.firstOrNull { it.key == key }
        }
    }

    class Note(val library: String, val libraryName: String, val kind: Kind, val json: JsonElement) {
        val id: String get() = "$library/${kind.key}/${json.at("id").text}"
        val paper: String get() = json.at("paperId").text
        val title: String get() = json.at("title").text
        val file: String get() = json.at("file").text
        val page: Int get() = json.at("page").int ?: 0
        val quote: String get() = json.at("quote").text
        val note: String get() = json.at("note").text
        val color: String get() = json.at("color").text
        val at: String get() = json.at("at").text

        /** A mark opens its page with what it marked found; a paper's own notes open the paper. */
        val opensPaper: Boolean get() = kind == Kind.NOTES || file.isEmpty()

        /** What copying it gives: what was marked, and the words written. */
        val copied: String get() = listOf(quote, note).filter { it.isNotEmpty() }.joinToString("\n")
    }

    class Listed(val notes: List<Note>, val total: Int, val counts: Map<Kind, Int>, val marksOnly: Boolean = false)

    /** How many each library is asked for. */
    const val LIMIT = 200

    /** The notes of `libraries` (id to name), of one paper when `paper` is given, saying every word of `query`. */
    suspend fun load(peer: Peer, libraries: List<Pair<String, String>>, paper: String?, query: String): Listed {
        val notes = mutableListOf<Note>()
        var total = 0
        val counts = mutableMapOf<Kind, Int>()
        var marksOnly = false
        for ((library, name) in libraries) {
            val one = listed(peer, library, name, paper, query)
            notes += one.notes
            total += one.total
            one.counts.forEach { (kind, n) -> counts[kind] = (counts[kind] ?: 0) + n }
            marksOnly = marksOnly || one.marksOnly
        }
        // The latest written first, whichever library it is in.
        return Listed(notes.sortedByDescending { it.at }, total, counts, marksOnly)
    }

    private suspend fun listed(peer: Peer, library: String, name: String, paper: String?, query: String): Listed {
        val args = buildList {
            add("library" to library)
            add("limit" to LIMIT)
            if (paper != null) add("paperId" to paper)
            if (query.isNotBlank()) add("query" to query.trim())
        }
        return try {
            val answer = peer.call("list_notes", jsonOf(*args.toTypedArray())).json
            val counts = Kind.entries.associateWith { answer.at("counts").at(it.key).int ?: 0 }
            Listed(notes(answer.at("notes").list, library, name), answer.at("total").int ?: 0, counts)
        } catch (e: PeerError) {
            if (e.code != PeerError.Code.REFUSED) throw e
            // A computer of an earlier build has no `list_notes`: its marks are read as they always were.
            val marks = args.filter { it.first != "limit" } + ("limit" to 500)
            val answer = peer.call("list_pdf_annotations", jsonOf(*marks.toTypedArray())).json
            val found = notes(fromMarks(answer.at("annotations").list), library, name)
            Listed(found.take(LIMIT), found.size, found.groupingBy { it.kind }.eachCount(), marksOnly = true)
        }
    }

    private fun notes(listed: List<JsonElement>, library: String, name: String) =
        listed.mapNotNull { json -> Kind.of(json.at("kind").text)?.let { Note(library, name, it, json) } }

    /**
     * Marks as `list_notes` lists them, as the desktop's `notebook::Entry::of_mark` reads them: a highlight and an
     * underline always, a sticky note, a text box or a box only when something is written on it. `titles` names the
     * papers when they are known (`list_pdf_annotations` does not).
     */
    fun fromMarks(marks: List<JsonElement>, titles: Map<String, String> = emptyMap()): List<JsonElement> = marks.mapNotNull { mark ->
        val written = mark.at("note").text.isNotBlank()
        val kind = when (mark.at("kind").text) {
            "highlight" -> Kind.HIGHLIGHTS
            "underline" -> Kind.UNDERLINES
            "note", "text", "box" -> if (written) Kind.COMMENTS else return@mapNotNull null
            else -> return@mapNotNull null
        }
        val paper = mark.at("paperId").text
        jsonOf(
            "kind" to kind.key, "mark" to mark.at("kind"), "id" to mark.at("id"), "paperId" to paper, "title" to (titles[paper] ?: ""),
            "file" to mark.at("resourceId"), "page" to mark.at("page"), "quote" to mark.at("quote"), "note" to mark.at("note"),
            "color" to mark.at("color"), "at" to (mark.at("updatedAt").takeUnless { it.isNull } ?: mark.at("createdAt")),
        )
    }

    /** `list_notes` made from what a paper's record and marks say, as the demo answers it: `papers` are a library's rows
     * of `list_papers`, `record` and `marks` what `get_paper` and `list_pdf_annotations` gave for each. */
    fun answer(papers: List<JsonElement>, record: (String) -> JsonElement?, marks: (String) -> List<JsonElement>, args: Map<String, JsonElement>): JsonObject {
        val all = mutableListOf<Pair<JsonElement, JsonElement>>()
        for (paper in papers) {
            val id = paper.at("id").text
            val notes = record(id).at("notes").text
            if (notes.isNotBlank()) all += jsonOf(
                "kind" to Kind.NOTES.key, "mark" to JsonNull, "id" to id, "paperId" to id, "title" to paper.at("title"), "file" to "", "attachment" to 0,
                "page" to 0, "quote" to "", "note" to notes, "color" to "", "at" to record(id).at("updatedAt"),
            ) to paper
            all += fromMarks(marks(id), mapOf(id to paper.at("title").text)).map { it to paper }
        }
        val only = args["paperId"].str ?: ""
        val words = (args["query"].str ?: "").lowercase().split(Regex("\\s+")).filter { it.isNotEmpty() }
        val found = all.filter { (note, paper) ->
            if (only.isNotEmpty() && note.at("paperId").text != only) return@filter false
            val text = (listOf(note.at("quote").text, note.at("note").text, paper.at("title").text, paper.at("authors").text, paper.at("journal").text, paper.at("year").int?.toString() ?: "") +
                paper.at("tags").list.map { it.text }).joinToString("\n").lowercase()
            words.all { it in text }
        }.map { it.first }.sortedByDescending { it.at("at").text }
        val kind = args["kind"].str ?: ""
        val shown = found.filter { kind.isEmpty() || it.at("kind").text == kind }
        val counts = Kind.entries.associate { k -> k.key to found.count { it.at("kind").text == k.key } }
        return jsonOf("total" to shown.size, "offset" to 0, "counts" to counts, "notes" to shown.take(args["limit"].int ?: 100))
    }
}
