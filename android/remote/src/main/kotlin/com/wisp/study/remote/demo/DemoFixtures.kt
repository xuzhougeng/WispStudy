package com.wisp.study.remote.demo

import com.wisp.study.remote.Notebook
import com.wisp.study.remote.at
import com.wisp.study.remote.fields
import com.wisp.study.remote.int
import com.wisp.study.remote.jsonOf
import com.wisp.study.remote.list
import com.wisp.study.remote.parseJson
import com.wisp.study.remote.str
import com.wisp.study.remote.text
import com.wisp.study.remote.with
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/**
 * The answers `ios/Demo/make.sh` kept from the real tools for the `seed` example, with the arguments each was given,
 * and the demo's PDF. The Android app takes them from `ios/Demo/fixtures` at build time; [read] gives a file of that
 * folder by its path in it.
 */
class DemoFixtures(private val read: (String) -> ByteArray?) {
    class Call(val tool: String, val args: Map<String, JsonElement>, val answer: JsonElement)

    val calls: List<Call> = parseJson(read("calls.json") ?: ByteArray(0)).at("calls").list.mapNotNull { entry ->
        val file = entry.at("file").str ?: return@mapNotNull null
        val answer = read(file)?.let(::parseJson) ?: return@mapNotNull null
        Call(entry.at("tool").text, entry.at("args").fields, answer)
    }

    companion object {
        /** Arguments that only say how much to give, not what: a fixture answers whatever they are. */
        private val MEASURES = setOf("limit", "offset", "maxChars", "pages", "page", "questions", "from")
        const val PDF_TITLE = "demo-article.pdf"
    }

    /** The kept answer whose arguments are those of the request (measures aside). */
    fun answer(tool: String, args: Map<String, JsonElement>): JsonElement? = calls.firstOrNull { call ->
        call.tool == tool &&
            call.args.all { (key, value) -> key in MEASURES || args[key] == value } &&
            args.keys.all { key -> key in MEASURES || call.args.containsKey(key) || key == "query" }
    }?.answer

    val libraries: List<JsonElement> get() = answer("list_libraries", emptyMap()).at("libraries").list

    fun libraryId(idOrName: String): String? = libraries.firstOrNull { it.at("id").text == idOrName || it.at("name").text == idOrName }.at("id").str

    fun libraryName(id: String): String = libraries.firstOrNull { it.at("id").text == id }?.at("name")?.str ?: id

    /** `list_papers`, its search done here over the kept list: every word in the title, the authors, the journal, the tags or the DOI. */
    fun papers(args: Map<String, JsonElement>): JsonElement {
        val plain = args - "query"
        val answer = answer("list_papers", plain) as? JsonObject ?: return jsonOf("papers" to emptyList<Any>(), "total" to 0, "offset" to 0)
        val words = (args["query"].str ?: "").lowercase().split(Regex("\\s+")).filter { it.isNotEmpty() }
        if (words.isEmpty()) return answer
        val papers = answer.at("papers").list.filter { paper ->
            val text = listOf(paper.at("title").text, paper.at("authors").text, paper.at("journal").text, paper.at("doi").text, paper.at("year").int?.toString() ?: "").joinToString(" ").lowercase() +
                " " + paper.at("tags").list.joinToString(" ") { it.text }.lowercase()
            words.all { it in text }
        }
        return answer.with("papers", papers).with("total", papers.size)
    }

    /** `list_notes`, made here from what was kept of each paper (`get_paper`'s notes, `list_pdf_annotations`). */
    fun notes(args: Map<String, JsonElement>): JsonElement {
        val library = args["library"] ?: JsonNull
        val papers = answer("list_papers", mapOf("library" to library)).at("papers").list
        return Notebook.answer(
            papers,
            record = { id -> answer("get_paper", mapOf("library" to library, "paperId" to JsonPrimitive(id))) },
            marks = { id -> answer("list_pdf_annotations", mapOf("library" to library, "paperId" to JsonPrimitive(id))).at("annotations").list },
            args = args,
        )
    }

    /** The conversations kept for a library, as `read_conversation` answered them. */
    fun conversations(library: String): List<JsonElement> = calls.filter { it.tool == "read_conversation" && it.args["library"].str == library }.map { it.answer }

    /** `search_fulltext` over the pages `read_fulltext` gave: each page where the phrase is, with a piece around it. */
    fun searchFulltext(args: Map<String, JsonElement>): JsonElement {
        val query = (args["query"].str ?: "").lowercase()
        val hits = mutableListOf<JsonElement>()
        for (call in calls) {
            if (call.tool != "read_fulltext" || (args["paperId"] != null && call.args["paperId"] != args["paperId"])) continue
            for (page in call.answer.at("pages").list) {
                val text = page.at("text").text.replace('\n', ' ')
                if (query.isEmpty()) continue
                val at = text.lowercase().indexOf(query)
                if (at < 0) continue
                hits += jsonOf("paperId" to call.answer.at("paperId"), "title" to call.answer.at("title"), "page" to page.at("page"),
                    "snippet" to text.substring(maxOf(0, at - 60), minOf(text.length, at + query.length + 60)))
            }
        }
        return jsonOf("query" to query, "total" to hits.size, "hits" to hits)
    }

    /**
     * `list_podcasts`, from the library's kept answer when the fixtures have one, with a paper, a limit and an offset
     * applied here; none otherwise.
     */
    fun podcasts(args: Map<String, JsonElement>): JsonElement {
        val kept = answer("list_podcasts", args.filterKeys { it == "library" }).at("podcasts").list
        val paper = args["paperId"].str
        val rows = kept.filter { paper == null || it.at("paperId").text == paper }
        val offset = args["offset"].int ?: 0
        val limit = (args["limit"].int ?: 100).coerceIn(0, 500)
        return jsonOf("total" to rows.size, "offset" to offset, "podcasts" to rows.drop(offset).take(limit))
    }

    /**
     * `screening_queue` over the kept queue of a library (`make.sh` keeps all of it): the papers [decided] in this demo
     * leave it, and its part (`group`), counts and page are worked out here as the computer works them out.
     */
    fun screeningQueue(args: Map<String, JsonElement>, decided: Map<String, String>): JsonElement {
        val kept = answer("screening_queue", mapOf("library" to (args["library"] ?: JsonNull))) as? JsonObject
            ?: return jsonOf("goal" to "", "total" to 0, "matching" to 0, "offset" to 0, "counts" to emptyMap<String, Int>(), "papers" to emptyList<Any>())
        val queue = kept.at("papers").list.filter { it.at("id").text !in decided }
        val group = args["group"].str ?: ""
        val matching = if (group.isEmpty()) queue else queue.filter { it.at("group").text == group }
        val counts = queue.groupingBy { it.at("group").text }.eachCount()
        val offset = (args["offset"].int ?: 0).coerceAtLeast(0)
        val limit = (args["limit"].int ?: 20).coerceAtLeast(0)
        // `skip`: what the phone holds is left out before the page, as the computer does.
        val skip = args["skip"].list.mapNotNull { it.str }.toSet()
        val rest = matching.filter { it.at("id").text !in skip }
        return kept.with("total", queue.size).with("matching", matching.size).with("skipped", matching.size - rest.size).with("offset", offset).with("counts", counts).with("papers", rest.drop(offset).take(limit))
    }

    class DemoPaper(val library: String, val paper: String, val file: String, val title: String)

    /** The demo's own paper: the one whose PDF is in the app. */
    val demoPaper: DemoPaper? by lazy {
        for (call in calls.filter { it.tool == "get_paper" }) {
            val file = call.answer.at("files").list.firstOrNull { holds(it.at("id").text) } ?: continue
            return@lazy DemoPaper(call.args["library"].text, call.answer.at("id").text, file.at("id").text, call.answer.at("title").text)
        }
        null
    }

    /**
     * A file of the demo, under the id `get_paper` gave it: the sample article, or another file the fixtures keep
     * under the title `get_paper` gave it (a podcast's sound).
     */
    fun file(id: String): ByteArray? {
        if (holds(id)) return read(PDF_TITLE)
        val title = calls.asSequence().filter { it.tool == "get_paper" }.flatMap { it.answer.at("files").list }.firstOrNull { it.at("id").text == id }?.at("title")?.str
        return title?.takeIf { it.isNotEmpty() && '/' !in it && it != "calls.json" }?.let(read)
    }

    fun holds(id: String): Boolean = calls.any { it.tool == "get_paper" && it.answer.at("files").list.any { f -> f.at("id").text == id && f.at("title").text == PDF_TITLE } }
}

internal fun JsonElement?.orNull(): JsonElement = this ?: JsonNull

internal fun number(n: Number) = JsonPrimitive(n)
