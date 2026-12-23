package com.wisp.study.remote

import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.flowOf
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject

/**
 * What the app talks to: the computer through the relay ([RelayPeer]), or the demo's library built into the app
 * ([com.wisp.study.remote.demo.DemoPeer]). Every screen takes a `Peer`, so the demo is the app itself with another
 * peer. docs/dev/mobile.md, "The phone" and "The Android app".
 */
interface Peer {
    /** True for the demo: the screens show the 演示 banner. */
    val isDemo: Boolean

    /** `hello`: the computer's name, the app's version, the contract and the libraries. */
    suspend fun hello(): Hello

    /** `call`: one tool of `remote::ALLOWED` with its arguments as the tool's schema names them. */
    suspend fun call(tool: String, args: JsonObject): CallAnswer

    /** `file`: a file of a paper in parts, starting at byte `from` (to go on after a break). */
    fun file(library: String, paper: String, file: String, from: Long): Flow<FilePart>

    /** `ask`: a question to the computer's assistant; the events end with `done` or `failed`. */
    fun ask(question: Question): Asking

    /** `stop`: the `ask` of this id ends with `done` and `stopped: true`. Sent, not waited on. */
    suspend fun stop(ask: String)

    /**
     * `add` (添加文献): the paper [text] names (a DOI, a PMID, an arXiv number, the address of its page or PDF, an
     * article that names papers) added to [library] on the computer, which then looks for an open PDF of it. One
     * answer, which may take two minutes. [id] is the request's id: the 待发箱 sends an item again with its own, so the
     * computer never takes it in twice. [article] is a 公众号 article as the phone read it, sent with its address.
     * [keeping]: the article kept whole beside the papers it names, a tag put on what came in (a computer of an earlier
     * build passes both over).
     */
    suspend fun add(library: String, text: String, id: String = randomHex(), article: ArticleRead? = null, keeping: Keeping? = null): Added = throw PeerError(PeerError.Code.REFUSED)

    /**
     * `put`: one part of a file (a PDF, a file of references) sent to [library] on the computer, as the 待发箱 sends it
     * (docs/dev/mobile.md, "待发箱 and what is shared in"). [upload] is the item's id, the same for every part and every
     * attempt; [name] the file's name as it came. A part of size 0 at 0 asks how far the upload came. Answered
     * [Put.Have] for every part but the last, [Put.Taken] for the last. [page]: the file is a web page as the phone
     * showed it (收这一页), this its address; [tag] is put on what comes in. Both go with every part.
     */
    suspend fun put(upload: String, library: String, name: String, part: PutPart, bytes: ByteArray, page: String = "", tag: String = ""): Put = throw PeerError(PeerError.Code.REFUSED)

    /**
     * `podcast` (生成播客): the podcast of a paper made on the computer and kept as two attachments of the paper. The
     * events, sent when collected, end with `done` or `failed`; leaving them stops nothing on the computer.
     */
    fun podcast(library: String, paper: String): Flow<PodcastEvent> = flowOf(PodcastEvent.Failed(PeerError(PeerError.Code.REFUSED)))

    /**
     * `screen` (筛选): the person's decision on a paper (`included`, `uncertain` or `irrelevant`), written by the
     * computer as one made on its 筛选 page, onto [write] while that stands (docs/dev/mobile.md, "筛选 on the phone").
     * The answer names the write it went into. A computer of an earlier build answers `refused` with its sentence.
     */
    suspend fun screen(library: String, paper: String, status: String, write: Int?): Screened = screen(library, listOf(Choice(paper, status)), write)

    /**
     * `screen` with several decisions in the order made, one request for all: as many as [Screened.most] said a
     * computer takes (one, until a `screen` answered). [id] is the request's id: sent again under the same one, the
     * decisions are not written twice.
     */
    suspend fun screen(library: String, decisions: List<Choice>, write: Int?, id: String = randomHex()): Screened = throw PeerError(PeerError.Code.CANNOT_SCREEN)

    /** `unscreen`: the last decision of [write] taken back; [Screened.paper] is null when the write has nothing left. */
    suspend fun unscreen(library: String, write: Int): Screened = throw PeerError(PeerError.Code.CANNOT_SCREEN)

    /** Whether the computer is there, as it changes; the first value is the present state. Watched while collected. */
    fun presence(): Flow<Presence>

    /** Ends the pairing: tells the computer and forgets the secret's state. Nothing for the demo. */
    suspend fun unpair()

    /** The network came back or changed: a wait between tries ends at once, and the relay is chosen again. */
    fun networkChanged() {}

    /** The app came to the front: the relay is chosen again. */
    fun cameToFront() {}

    /** The relay the computer is reached by now, as it changes; null before one is chosen, and for the demo. */
    fun route(): Flow<Route?> = flowOf(null)

    /**
     * What ended on the computer while it was not in front, as it tells by itself (`notice`), for one collector; those
     * read before it collects wait for it. Nothing for the demo. Read while the peer polls (a screen watches presence).
     */
    fun notices(): Flow<Notice> = emptyFlow()

    /** Looks once for what waits on the relay (the job that looks while the app is closed); notices go to [notices]. */
    suspend fun lookOnce() {}

    /** Stops whatever this peer runs. */
    fun close() {}
}

/**
 * Something that ended on the computer while nobody was at it: an answer, a run through a library, a conversation
 * waiting for a yes (docs/dev/mobile.md, "The computer says by itself"). [said] is the computer's line, shown as it is.
 */
data class Notice(
    val id: String,
    val at: String,
    val library: String,
    val libraryName: String,
    val what: What,
    /** The conversation to open; empty for a run, and for one the phone cannot show (写作's): then the library. */
    val conversation: String,
    val paper: String,
    val said: String,
    val error: Boolean,
) {
    enum class What(val wire: String) { ANSWER("answer"), RUN("run"), WAITS("waits") }

    /** The note as the computer sent it: kept so, and read back by [of]. */
    fun json(): JsonObject = jsonOf("kind" to "notice", "id" to id, "at" to at, "library" to library, "libraryName" to libraryName, "what" to what.wire, "conversation" to conversation, "paper" to paper, "said" to said, "error" to error)

    companion object {
        /** The note's fields; null when it has no id or library, or is of a kind this app does not know. */
        fun of(note: JsonElement): Notice? {
            if (note.at("kind").str != "notice") return null
            val id = note.at("id").str?.takeIf { it.isNotEmpty() } ?: return null
            val library = note.at("library").str?.takeIf { it.isNotEmpty() } ?: return null
            val what = What.entries.firstOrNull { it.wire == note.at("what").text } ?: return null
            return Notice(id, note.at("at").text, library, note.at("libraryName").text, what, note.at("conversation").text, note.at("paper").text, note.at("said").text, note.at("error").bool ?: false)
        }
    }
}

data class Hello(
    val name: String, val app: String, val contract: Int, val libraries: JsonElement,
    /** What the computer takes with a question beside its words; null from a computer of an earlier build. */
    val takes: Takes? = null,
    val reading: Boolean = false,
    /** It gives the signature kept there (`takeSignature`). */
    val signature: Boolean = false,
) {
    companion object {
        fun of(ok: JsonElement) = Hello(ok.at("name").text, ok.at("app").text, ok.at("contract").int ?: 0, ok.at("libraries"), Takes.of(ok.at("takes")), ok.at("reading").bool == true, ok.at("signature").bool == true)
    }
}

/** What a `call` answered: the tool's JSON, and a picture when the tool gave one (`view_page`, `view_figure`), which travels as the frame's body. */
class CallAnswer(val json: JsonElement, val image: ByteArray? = null, val mimeType: String? = null)

/** One part of a file: its place in the whole, the whole's size and hash, and the bytes. */
class FilePart(val from: Long, val size: Long, val total: Long, val sha256: String?, val last: Boolean, val bytes: ByteArray)

data class Question(
    val library: String,
    /** The paper asked about, or null for the library's assistant. */
    val paper: String?,
    /** The conversation gone on with, or null for a new one. */
    val conversation: String?,
    val text: String,
    /** Passages quoted from a PDF for it (引用给助手). */
    val quotes: List<Passage> = emptyList(),
    /** Pieces of pages cut out for it (框一块问). */
    val pictures: List<Cut> = emptyList(),
)

/** An `ask` under way: its id (for `stop`) and its events, sent when collected. */
class Asking(val id: String, val events: Flow<AskEvent>)

enum class ToolState(val wire: String) {
    RUNNING("running"), DONE("done"), FAILED("failed"), REFUSED("refused");

    companion object {
        fun of(wire: String) = entries.firstOrNull { it.wire == wire } ?: RUNNING
    }
}

sealed class AskEvent {
    data class Started(val conversation: String, val model: String) : AskEvent()
    /** More of the answer as `remote::shown` gives it: what was sent is always the beginning of what is sent next. */
    data class Text(val add: String) : AskEvent()
    data class Tool(val call: String, val name: String, val title: String, val state: ToolState) : AskEvent()
    data class Done(val conversation: String, val stopped: Boolean, val shown: String) : AskEvent()
    data class Failed(val error: PeerError) : AskEvent()

    companion object {
        /** An event of an `ask` as the page lists them; null for a kind this app does not know (passed over). */
        fun of(event: JsonElement): AskEvent? = when (event.at("kind").text) {
            "started" -> Started(event.at("conversation").text, event.at("model").text)
            "text" -> Text(event.at("add").text)
            "tool" -> Tool(event.at("call").text, event.at("name").text, event.at("title").text, ToolState.of(event.at("state").text))
            "done" -> Done(event.at("conversation").text, event.at("stopped").bool ?: false, event.at("shown").text)
            "failed" -> Failed(PeerError(PeerError.Code.FAILED, event.at("message").text))
            else -> null
        }
    }
}

/** Where a part of a `put` goes in the whole file. */
data class PutPart(val from: Long, val size: Long, val total: Long, val sha256: String, val last: Boolean)

/** What the computer answered a part of a `put`. */
sealed class Put {
    /** The bytes it holds of this upload: the next part goes from there. */
    data class Have(val have: Long) : Put()
    /** The whole file came, was checked and taken in: what it came to, as an `add`'s row. */
    data class Taken(val added: Added) : Put()

    companion object {
        /** A row (it has an `outcome`) is the end; else `have`. Null for an answer with neither. */
        fun of(ok: JsonElement): Put? = when {
            ok.at("outcome").str != null -> Taken(Added.of(ok))
            ok.at("have").long != null -> Have(ok.at("have").long!!)
            else -> null
        }
    }
}

/** What 添加文献 came to, as the computer answers `add` and the last part of a `put`. */
data class Added(
    val outcome: Outcome,
    /** The paper added, or the one the library already had; empty when none. */
    val paperId: String,
    val title: String,
    /** What became of its PDF: only with [Outcome.ADDED] and [Outcome.HELD]. */
    val pdf: Pdf?,
    /** Why nothing was added, in the computer's words. */
    val reason: String,
    /** Why no PDF came, in the computer's words. */
    val pdfReason: String,
    val library: String,
    /** What was taken in: `pdf` or `references` (a `put`), `article` (an article kept as it is), or empty (a paper). */
    val kind: String = "",
    /** For a file of references: the papers added, and how many of its records the library had already. */
    val count: Int = 0,
    val heldCount: Int = 0,
    /** An article that named papers: every paper's row, this one first. */
    val papers: List<Added> = emptyList(),
    /** The article the papers were read from, or the one kept. */
    val article: Article? = null,
    /** The article was kept as a record of its own beside the papers it names: this row is the article's. */
    val whole: Boolean = false,
    /** The tag put on what came in, as the library spells it; empty when none was. */
    val tag: String = "",
    /** The row as the computer sent it (kept by the 待发箱, read back by [of]). */
    val json: JsonElement = JsonNull,
) {
    /** An article read from an address: its title, the 公众号 or site, and its address. */
    data class Article(val title: String, val site: String, val url: String = "")

    enum class Outcome(val wire: String) {
        ADDED("added"), HELD("held"), IN_TRASH("in_trash"), NOT_FOUND("not_found"), FAILED("failed"), NOT_RECOGNISED("not_recognised");

        companion object {
            /** An outcome this app does not know is taken as a failure, its reason shown. */
            fun of(wire: String) = entries.firstOrNull { it.wire == wire } ?: FAILED
        }
    }

    enum class Pdf(val wire: String) { HAD("had"), SAVED("saved"), NONE("none") }

    /** Whether the library has the paper now: added, or there already. */
    val inLibrary: Boolean get() = (outcome == Outcome.ADDED || outcome == Outcome.HELD) && paperId.isNotEmpty()

    /** Whether the library changed or has what was sent: a paper added or there, or records of a file taken in. */
    val reachedLibrary: Boolean get() = inLibrary || count > 0 || heldCount > 0 || (outcome == Outcome.ADDED && kind == "article")

    /**
     * Whether asking again may come to something else: a failure on the way (the databases could not be reached). A
     * `not_found` is the databases' own answer that they know no paper by the number.
     */
    val mayPass: Boolean get() = outcome == Outcome.FAILED

    companion object {
        fun of(ok: JsonElement): Added {
            val outcome = Outcome.of(ok.at("outcome").text)
            val pdf = if (outcome == Outcome.ADDED || outcome == Outcome.HELD) Pdf.entries.firstOrNull { it.wire == ok.at("pdf").text } else null
            val article = ok.at("article").takeIf { it is JsonObject }?.let { Article(it.at("title").text, it.at("site").text, it.at("url").text) }
            return Added(
                outcome, ok.at("paperId").text, ok.at("title").text, pdf, ok.at("reason").text, ok.at("pdfReason").text, ok.at("library").text,
                kind = ok.at("kind").text, count = ok.at("count").int ?: 0, heldCount = ok.at("held").int ?: 0,
                papers = ok.at("papers").list.filter { it is JsonObject }.map(::of), article = article,
                whole = ok.at("whole").bool ?: false, tag = ok.at("tag").text, json = ok,
            )
        }
    }
}

/** A decision of 筛选 as `screen` sends it: the paper and what it became (`included`, `uncertain`, `irrelevant`). */
data class Choice(val paper: String, val status: String)

/**
 * What a decision of 筛选 or its taking back did: the write of 筛选记录 it went into, the paper and what it is now,
 * what it was, and how many papers wait in the queue after it.
 */
data class Screened(
    val write: Int?,
    /** The paper decided or taken back; null when an `unscreen` found nothing left in the write. */
    val paper: String?,
    val screening: String,
    val was: String,
    /** Taken back: whether the paper went back to what it was (it was not decided otherwise since). */
    val back: Boolean,
    val left: Int?,
    /** Of several decisions, those no longer in the library on the computer, passed over. */
    val missing: List<String> = emptyList(),
    /** How many decisions one `screen` may carry: 1 from a computer of an earlier build, which does not say. */
    val most: Int = 1,
) {
    companion object {
        fun of(ok: JsonElement) = Screened(
            ok.at("write").int, ok.at("paper").str, ok.at("screening").text, ok.at("was").text, ok.at("back").bool ?: true, ok.at("left").int,
            ok.at("missing").list.mapNotNull { it.str }, (ok.at("most").int ?: 1).coerceAtLeast(1),
        )
    }
}

/** An event of a `podcast` being made on the computer. */
sealed class PodcastEvent {
    /** Taken; [again] when this paper's podcast was already being made and the request joined it. */
    data class Started(val again: Boolean) : PodcastEvent()
    /** A turn more written and spoken: [turns] so far, [seconds] of sound so far. */
    data class Progress(val turns: Int, val seconds: Double) : PodcastEvent()
    /** Made and kept as the paper's attachments: the sound's and the script's ids. */
    data class Done(val sound: String, val script: String, val seconds: Double) : PodcastEvent()
    /** It ended without a podcast: the computer's sentence, or the app's words for its code. */
    data class Failed(val error: PeerError) : PodcastEvent()

    companion object {
        /** An event as the computer sends it; null for a kind this app does not know (passed over). */
        fun of(event: JsonElement): PodcastEvent? = when (event.at("kind").text) {
            "started" -> Started(event.at("again").bool ?: false)
            "progress" -> Progress(event.at("turns").int ?: 0, event.at("seconds").double ?: 0.0)
            "done" -> Done(event.at("sound").text, event.at("script").text, event.at("seconds").double ?: 0.0)
            "failed" -> Failed(PeerError(PeerError.Code.FAILED, event.at("message").text.ifEmpty { null }))
            else -> null
        }
    }
}

/** The tools a phone may call, as `remote::ALLOWED` lists them: each reads, none writes (a decision of 筛选 is `screen`). */
val ALLOWED = setOf(
    "list_libraries", "library_status", "list_papers", "screening_queue", "get_paper", "search_fulltext", "read_fulltext", "list_pdf_annotations", "list_notes",
    "list_podcasts", "read_podcast", "list_figures", "view_figure", "view_page", "list_references", "list_note_sources", "read_conversation", "search_conversations", "read_pdf_translation",
    "read_layout", "read_book",
)

/** Whether the computer can answer now. */
enum class Presence {
    /** Not known yet: the first request is on its way. */
    CONNECTING,
    /** The computer answered lately. */
    HERE,
    /** The relay is reachable and the computer has not been seen for a while (asleep, or the app closed). */
    AWAY,
    /** The relay cannot be reached (no network, or the relay is down). */
    OFFLINE,
    /** The pairing was ended. */
    UNPAIRED,
}

/**
 * An error a screen shows: the computer's sentence when it gave one ([said]), or the app's own words for [code],
 * which the app has in its strings (the protocol has no words of its own to show).
 */
/** [localOnly]: an `OFFLINE` of a pairing that knows no relay but the computer's own on the local network. */
class PeerError(val code: Code, val said: String? = null, val localOnly: Boolean = false) : Exception(said ?: code.name) {
    enum class Code(val wire: String?) {
        REFUSED("refused"), NOT_FOUND("not_found"), BUSY("busy"), TOO_NEW("too_new"), FAILED("failed"),
        /** The computer did not answer in time. */
        AWAY(null),
        /** The relay could not be reached. */
        OFFLINE(null),
        /** The pairing is gone. */
        UNPAIRED(null),
        /** The computer speaks a newer protocol than this app. */
        APP_TOO_OLD(null),
        /** The answer could not be read, or a file's hash did not match. */
        BROKEN(null),
        /** The relay did not take the request. */
        NOT_TAKEN(null),
        /** The demo has nothing for this. */
        NOT_IN_DEMO(null),
        /** A peer that has no `screen` (筛选 from the phone). */
        CANNOT_SCREEN(null),
        /** A paper decided on the phone was taken out of the library on the computer since. */
        PAPER_GONE(null);

        companion object {
            fun of(wire: String) = entries.firstOrNull { it.wire == wire } ?: FAILED
        }
    }

    override fun toString() = "PeerError($code${said?.let { ", $it" } ?: ""})"
}

internal val Null: JsonElement = JsonNull
