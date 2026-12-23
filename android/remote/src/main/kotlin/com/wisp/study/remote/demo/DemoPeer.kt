package com.wisp.study.remote.demo

import com.wisp.study.remote.Added
import com.wisp.study.remote.AskEvent
import com.wisp.study.remote.Asking
import com.wisp.study.remote.CallAnswer
import com.wisp.study.remote.Choice
import com.wisp.study.remote.FilePart
import com.wisp.study.remote.Hello
import com.wisp.study.remote.Peer
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.PodcastEvent
import com.wisp.study.remote.Presence
import com.wisp.study.remote.Question
import com.wisp.study.remote.Screened
import com.wisp.study.remote.Takes
import com.wisp.study.remote.at
import com.wisp.study.remote.int
import com.wisp.study.remote.jsonOf
import com.wisp.study.remote.list
import com.wisp.study.remote.randomHex
import com.wisp.study.remote.sha256Hex
import com.wisp.study.remote.str
import com.wisp.study.remote.text
import com.wisp.study.remote.with
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.isActive
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.time.Instant
import java.util.Collections

/**
 * The demo (演示): the same screens over the libraries of the `seed` example, as the real tools answered for them,
 * and a scripted assistant. Nothing goes over the network.
 *
 * [computerName] is what `hello` calls the computer, in the app's language; [pace] scales the pauses between the
 * steps of an answer (0 in tests).
 */
class DemoPeer(val fixtures: DemoFixtures, private val computerName: String, private val pace: Double = 1.0) : Peer {
    override val isDemo = true

    /** Conversations asked in this demo, so that 历史 shows them. */
    private val asked = Collections.synchronizedList(mutableListOf<DemoConversation>())
    private val stopped = Collections.synchronizedSet(mutableSetOf<String>())

    /**
     * 筛选 in the demo: the decisions made here, by paper, and each write's papers in the order decided. Kept while the
     * app runs, never written: the demo's queue comes back with the app. Guarded by [screenLock].
     */
    private val decided = mutableMapOf<String, String>()
    private val writes = mutableListOf<MutableList<String>>()
    private val screenLock = Any()

    private suspend fun pause(seconds: Double) { if (pace > 0) delay((seconds * 1000 * pace).toLong()) }

    override suspend fun hello(): Hello {
        pause(0.25)
        return Hello(computerName, "demo", 1, fixtures.answer("list_libraries", emptyMap()).at("libraries"), Takes.DEMO)
    }

    override suspend fun call(tool: String, args: JsonObject): CallAnswer {
        pause(0.2)
        var given: Map<String, JsonElement> = args
        args["library"].str?.let { library -> given = given + ("library" to JsonPrimitive(fixtures.libraryId(library) ?: library)) }
        when (tool) {
            "list_papers" -> return CallAnswer(fixtures.papers(given))
            "list_notes" -> return CallAnswer(fixtures.notes(given))
            "list_note_sources" -> return CallAnswer(withAsked(fixtures.answer(tool, given) ?: jsonOf("conversations" to emptyList<Any>(), "saved" to emptyList<Any>()), given))
            "read_conversation" -> {
                val id = given["id"].str
                val own = synchronized(asked) { asked.firstOrNull { it.id == id } }
                if (own != null) return CallAnswer(own.json(fixtures.libraryName(own.library)))
            }
            "search_conversations" -> return CallAnswer(searchConversations(given))
            "search_fulltext" -> return CallAnswer(fixtures.searchFulltext(given))
            "list_podcasts" -> return CallAnswer(fixtures.podcasts(given))
            "screening_queue" -> return CallAnswer(fixtures.screeningQueue(given, synchronized(screenLock) { decided.toMap() }))
            // The demo's computer has translated nothing: the reader says so when 对照译文 is tapped.
            "read_pdf_translation" -> return CallAnswer(fixtures.answer(tool, given) ?: jsonOf("paragraphs" to 0, "translated" to 0, "passages" to emptyList<Any>()))
            "read_podcast" -> return CallAnswer(fixtures.answer(tool, given) ?: throw PeerError(PeerError.Code.NOT_FOUND, "这篇文献还没有播客。"))
        }
        val answer = fixtures.answer(tool, given) ?: throw PeerError(PeerError.Code.NOT_IN_DEMO)
        return CallAnswer(answer)
    }

    override fun file(library: String, paper: String, file: String, from: Long): Flow<FilePart> = flow {
        val data = fixtures.file(file) ?: throw PeerError(PeerError.Code.NOT_IN_DEMO)
        val hash = sha256Hex(data)
        // Parts of 32 KB with a pause, so that the progress is seen as it is with a computer.
        var at = from.coerceIn(0, data.size.toLong()).toInt()
        do {
            val size = minOf(32 * 1024, data.size - at)
            val last = at + size >= data.size
            if (pace > 0) delay((90 * pace).toLong())
            emit(FilePart(at.toLong(), size.toLong(), data.size.toLong(), hash, last, data.copyOfRange(at, at + size)))
            at += size
        } while (at < data.size)
    }

    override fun ask(question: Question): Asking {
        val id = randomHex()
        val reply = DemoScript(fixtures).reply(question)
        val events = flow {
            val conversation = question.conversation ?: "C-demo-${randomHex(6)}"
            emit(AskEvent.Started(conversation, "demo"))
            for (tool in reply.tools) {
                pause(0.3)
                emit(AskEvent.Tool(tool.call, tool.name, tool.title, com.wisp.study.remote.ToolState.RUNNING))
                pause(0.7)
                emit(AskEvent.Tool(tool.call, tool.name, tool.title, tool.state))
            }
            // The answer comes in pieces of a few characters, never cut inside a link: what was sent is the
            // beginning of what is sent next, as `remote::shown` promises.
            var shown = ""
            for (piece in DemoScript.pieces(reply.text)) {
                if (id in stopped || !currentCoroutineContext().isActive) {
                    remember(question, conversation, shown, reply.tools)
                    emit(AskEvent.Done(conversation, true, shown))
                    return@flow
                }
                pause(0.035)
                shown += piece
                emit(AskEvent.Text(piece))
            }
            pause(0.1)
            remember(question, conversation, shown, reply.tools)
            emit(AskEvent.Done(conversation, false, shown))
        }
        return Asking(id, events)
    }

    override suspend fun stop(ask: String) { stopped += ask }

    /** The demo's libraries are read only. */
    override suspend fun add(library: String, text: String, id: String, article: com.wisp.study.remote.ArticleRead?, keeping: com.wisp.study.remote.Keeping?): Added {
        pause(0.4)
        throw PeerError(PeerError.Code.NOT_IN_DEMO)
    }

    override suspend fun put(upload: String, library: String, name: String, part: com.wisp.study.remote.PutPart, bytes: ByteArray, page: String, tag: String): com.wisp.study.remote.Put {
        pause(0.4)
        throw PeerError(PeerError.Code.NOT_IN_DEMO)
    }

    /** Decisions of 筛选, kept in memory as the computer would write them. */
    override suspend fun screen(library: String, decisions: List<Choice>, write: Int?, id: String): Screened {
        pause(0.3)
        val libraryId = fixtures.libraryId(library) ?: library
        return synchronized(screenLock) {
            var was = "pending"
            val into = write?.takeIf { it in writes.indices } ?: run { writes += mutableListOf<String>(); writes.size - 1 }
            for (made in decisions) {
                was = decided[made.paper] ?: "pending"
                decided[made.paper] = made.status
                writes[into] += made.paper
            }
            val last = decisions.last()
            Screened(into, last.paper, last.status, was, true, left(libraryId), most = SCREEN_MOST)
        }
    }

    override suspend fun unscreen(library: String, write: Int): Screened {
        pause(0.3)
        val id = fixtures.libraryId(library) ?: library
        return synchronized(screenLock) {
            val paper = writes.getOrNull(write)?.removeLastOrNull() ?: return@synchronized Screened(write, null, "", "", true, left(id))
            val was = decided.remove(paper) ?: "pending"
            Screened(write, paper, "pending", was, true, left(id))
        }
    }

    private companion object {
        /** As `remote::SCREEN_MOST`. */
        const val SCREEN_MOST = 50
    }

    private fun left(library: String): Int = fixtures.screeningQueue(mapOf("library" to JsonPrimitive(library)), decided).at("total").int ?: 0

    override fun podcast(library: String, paper: String): Flow<PodcastEvent> = flow {
        pause(0.4)
        emit(PodcastEvent.Failed(PeerError(PeerError.Code.NOT_IN_DEMO)))
    }

    override fun presence(): Flow<Presence> = flowOf(Presence.HERE)

    override suspend fun unpair() {}

    private fun remember(question: Question, conversation: String, answer: String, tools: List<DemoScript.Tool>) = synchronized(asked) {
        val turn = DemoConversation.Turn(question.text, answer, tools)
        val at = asked.indexOfFirst { it.id == conversation }
        if (at >= 0) asked[at].said += turn
        else asked.add(0, DemoConversation(conversation, question.library, question.paper, mutableListOf(turn)))
    }

    /** The conversations asked in this demo first, as `list_note_sources` lists them. */
    private fun withAsked(answer: JsonElement, args: Map<String, JsonElement>): JsonElement {
        val library = args["library"].str ?: ""
        val paper = args["paperId"].str ?: ""
        val own = synchronized(asked) { asked.filter { it.library == library && (it.paper ?: "") == paper } }
        if (own.isEmpty()) return answer
        return answer.with("conversations", own.map { it.source() } + answer.at("conversations").list)
    }

    private fun searchConversations(args: Map<String, JsonElement>): JsonElement {
        val library = args["library"].str ?: ""
        val query = args["query"].str ?: ""
        val words = query.lowercase().split(Regex("\\s+")).filter { it.isNotEmpty() }
        val own = synchronized(asked) { asked.filter { it.library == library }.map { it.json(fixtures.libraryName(library)) } }
        val found = mutableListOf<JsonElement>()
        for (conversation in own + fixtures.conversations(library)) {
            val messages = conversation.at("messages").list
            val whole = messages.joinToString("\n") { it.at("text").text.lowercase() }
            if (words.isEmpty() || !words.all { it in whole }) continue
            val hit = messages.firstOrNull { m -> words.any { it in m.at("text").text.lowercase() } }
            found += jsonOf(
                "id" to conversation.at("id"), "title" to conversation.at("title"), "updatedAt" to conversation.at("updatedAt"),
                "about" to if (conversation.at("about").at("kind").text == "paper") "文献的对话" else "文献库的对话",
                "questions" to conversation.at("questions"), "question" to (hit?.at("question") ?: JsonPrimitive(1)),
                "said" to if (hit?.at("role")?.text == "user") "问题" else "回答", "excerpt" to (hit?.at("text")?.text ?: "").take(160),
            )
        }
        return jsonOf("query" to query, "total" to found.size, "conversations" to found.take(8))
    }
}

/** A conversation asked in the demo, kept while the app runs. */
class DemoConversation(val id: String, val library: String, val paper: String?, val said: MutableList<Turn>) {
    class Turn(val question: String, val answer: String, val tools: List<DemoScript.Tool>)

    private val createdAt = Instant.now().toString()

    fun source(): JsonElement = jsonOf(
        "id" to id, "title" to (said.firstOrNull()?.question ?: ""),
        "questions" to said.mapIndexed { n, turn -> mapOf("number" to n + 1, "text" to turn.question, "images" to 0) },
    )

    fun json(libraryName: String): JsonElement {
        val messages = mutableListOf<JsonElement>()
        said.forEachIndexed { n, turn ->
            val question = n + 1
            messages += jsonOf("role" to "user", "text" to turn.question, "question" to question)
            for (tool in turn.tools) messages += jsonOf("role" to "tool", "name" to tool.name, "title" to tool.title, "question" to question)
            messages += jsonOf("role" to "assistant", "text" to turn.answer, "shown" to turn.answer, "question" to question)
        }
        return jsonOf(
            "id" to id, "title" to (said.firstOrNull()?.question ?: ""),
            "library" to mapOf("id" to library, "name" to libraryName),
            "about" to (paper?.let { mapOf("kind" to "paper", "paperId" to it) } ?: mapOf("kind" to "library")),
            "createdAt" to createdAt, "updatedAt" to createdAt,
            "questions" to said.size, "messages" to messages, "sources" to emptyList<Any>(), "omitted" to emptyList<Any>(),
        )
    }
}

internal fun JsonElement?.intOr(default: Int) = this.int ?: default
