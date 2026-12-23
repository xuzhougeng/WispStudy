package com.wisp.study.remote

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import java.io.File
import java.io.RandomAccessFile
import java.security.MessageDigest

/**
 * One thing added from the phone for the computer's library: a text (`add`) or a file copied into the app's storage
 * (`put`), its library, when, and how far it came. docs/dev/mobile.md, "待发箱 and what is shared in".
 */
data class OutboxItem(
    /** 32 hex digits: the `add`'s request id, or the `put`'s `upload`, the same on every attempt. */
    val id: String,
    val library: String,
    /** The library's name as the shelf knew it when the item was made. */
    val libraryName: String,
    /** What to add (`add`); empty for a file. */
    val text: String = "",
    /** The file's name as it came (`put`); empty for a text. */
    val name: String = "",
    val size: Long = 0,
    val sha256: String = "",
    val atMs: Long,
    val state: State = State.WAITING,
    /** The bytes of a file the computer said it holds, as it last answered. */
    val sent: Long = 0,
    /** Attempts since it was made or last tried again by hand. */
    val tries: Int = 0,
    /** The computer's answer (`add`'s row), once it came. */
    val answerJson: JsonElement? = null,
    /** Why it did not go, when no row says it. */
    val error: PeerError? = null,
    /** When it ended (done, or not taken), for keeping it 7 days. */
    val endedAtMs: Long = 0,
    /** A 公众号 article as the phone's web view read it, sent with the address. */
    val article: ArticleRead? = null,
    /** 整篇收进来 and the tag chosen with the text, sent with its `add`; null for neither. */
    val keeping: Keeping? = null,
    /** The address of a web page kept as it was shown (收这一页): the file is the page, [article] its words. */
    val page: String = "",
) {
    enum class State(val wire: String) {
        /** 等电脑: not sent yet, or sent and the computer was away. */
        WAITING("waiting"),
        /** 正在发送. */
        SENDING("sending"),
        /** 已加入 / 已在库里 / 存了这篇文章 / 认出 N 篇. */
        DONE("done"),
        /** 没认出 (or in the computer's trash): the computer's answer, not tried again by itself. */
        UNREAD("unread"),
        /** 没发成: may pass, tried again by itself a few times and by 再试一次. */
        FAILED("failed");

        companion object {
            fun of(wire: String) = entries.firstOrNull { it.wire == wire } ?: WAITING
        }
    }

    val isFile: Boolean get() = name.isNotEmpty()
    /** A 公众号 article not read yet: the app reads it in its web view before it can go (WorkManager reads no page). */
    val needsReading: Boolean get() = !isFile && article == null && WeChat.address(text) != null
    /** Due and ready to go: what a delivery sends. */
    val ready: Boolean get() = due && !needsReading
    val answer: Added? get() = answerJson?.let { Added.of(it) }
    /** Sent at the next delivery: waiting, or failed and not yet tried [Outbox.AUTO_TRIES] times. */
    val due: Boolean get() = state == State.WAITING || (state == State.FAILED && tries < Outbox.AUTO_TRIES)
    /** Done or not taken: nothing more happens to it by itself. */
    val ended: Boolean get() = state == State.DONE || state == State.UNREAD
    /** Not done: the shelf's row counts it. */
    val open: Boolean get() = state != State.DONE
    /** Whether a swipe may take it off: anything not on its way now and not already in the library. */
    val deletable: Boolean get() = state != State.SENDING && state != State.DONE
    /** What it is called: the title once known, else the text or the file's name. */
    val shown: String get() = answer?.let { a -> a.title.ifEmpty { a.article?.title ?: "" } }?.takeIf { it.isNotEmpty() } ?: article?.title?.takeIf { it.isNotEmpty() } ?: name.ifEmpty { text.trim().lines().firstOrNull { it.isNotBlank() }?.trim() ?: "" }

    fun json(): JsonElement = jsonOf(
        "id" to id, "library" to library, "libraryName" to libraryName, "text" to text, "name" to name, "size" to size, "sha256" to sha256,
        "at" to atMs, "state" to state.wire, "sent" to sent, "tries" to tries, "answer" to answerJson,
        "error" to error?.let { mapOf("code" to it.code.name, "said" to it.said) }, "endedAt" to endedAtMs, "article" to article?.json(),
        "keeping" to keeping?.json(), "page" to page,
    )

    companion object {
        fun of(json: JsonElement): OutboxItem? {
            val id = json.at("id").str?.takeIf { it.isNotEmpty() } ?: return null
            val library = json.at("library").str?.takeIf { it.isNotEmpty() } ?: return null
            val error = json.at("error").takeIf { !it.isNull }?.let { e ->
                PeerError(PeerError.Code.entries.firstOrNull { it.name == e.at("code").text } ?: PeerError.Code.FAILED, e.at("said").str)
            }
            return OutboxItem(
                id, library, json.at("libraryName").text, json.at("text").text, json.at("name").text, json.at("size").long ?: 0, json.at("sha256").text,
                json.at("at").long ?: 0, State.of(json.at("state").text), json.at("sent").long ?: 0, json.at("tries").int ?: 0,
                json.at("answer").takeIf { !it.isNull }, error, json.at("endedAt").long ?: 0, ArticleRead.of(json.at("article")),
                Keeping.of(json.at("keeping")), json.at("page").text,
            )
        }
    }
}

/**
 * The 待发箱 of one paired computer: what was added on the phone, kept in the app's own files (`outbox/<room>/`, beside
 * the offline shelf) until the computer took it, and sent in order, one at a time, whenever it is there. A text goes as
 * `add` with the item's id as the request's; a file as `put` parts with the item's id as `upload`, after a part of
 * size 0 that asks how far it came, each part sent once the one before was answered. The same item sent again keeps
 * its id, so the computer never takes it in twice. Done items stay listed for 7 days.
 *
 * [folder] null keeps nothing on disk (the demo's, with [sends] false: nothing is ever sent).
 */
class Outbox(val folder: File?, private val sends: Boolean = true, initial: List<OutboxItem>? = null, private val clock: () -> Long = System::currentTimeMillis) {
    companion object {
        /** How long a done item (or one the computer did not take) stays listed. */
        const val KEEP_ENDED_MS = 7L * 24 * 60 * 60 * 1000
        /** How many attempts an item that may pass gets by itself before it waits for 再试一次. */
        const val AUTO_TRIES = 5
        /** The largest file the computer takes (`UPLOAD_MOST`). */
        const val UPLOAD_MOST = 200L * 1024 * 1024
        /** How many answers in a row that a part moved nothing make an upload fail. */
        const val STALLS_MOST = 3
        private const val ITEMS = "items.json"

        /** The outbox of the pairing of [room] under [root] (the app's `files/outbox`). */
        fun of(root: File, room: String) = Outbox(File(root, room))

        /** What an answer makes of an item: done when the library has it, failed when asking again may help, else not taken. */
        fun stateOf(added: Added): OutboxItem.State = when (added.outcome) {
            Added.Outcome.ADDED, Added.Outcome.HELD -> OutboxItem.State.DONE
            Added.Outcome.FAILED -> OutboxItem.State.FAILED
            else -> OutboxItem.State.UNREAD
        }

        /** A failure that means the computer is not there now: the item waits for it, and the run stops. */
        fun away(error: PeerError) = error.code == PeerError.Code.AWAY || error.code == PeerError.Code.OFFLINE || error.code == PeerError.Code.UNPAIRED

        /** A failure that may pass when sent again. */
        fun mayPass(error: PeerError) = when (error.code) {
            PeerError.Code.BUSY, PeerError.Code.FAILED, PeerError.Code.NOT_TAKEN, PeerError.Code.BROKEN, PeerError.Code.APP_TOO_OLD -> true
            else -> false
        }
    }

    /** A file the outbox does not take: larger than the computer takes, or empty. */
    class FileRefused(val tooLarge: Boolean) : Exception()

    private val lock = Any()
    private val delivering = Mutex()
    private val list = MutableStateFlow(initial ?: load())

    /** Every item, the oldest first. */
    val items: StateFlow<List<OutboxItem>> get() = list

    /** How many are not done: the shelf's 「待发 N 项」. */
    val openCount: Int get() = list.value.count { it.open }

    /** How many will go at the next delivery. */
    val dueCount: Int get() = list.value.count { it.ready }

    /** The 公众号 articles waiting to be read on the phone before they can go. */
    val toRead: List<OutboxItem> get() = list.value.filter { it.due && it.needsReading }

    operator fun get(id: String): OutboxItem? = list.value.firstOrNull { it.id == id }

    private val files: File? get() = folder?.let { File(it, "files") }

    /** Where the bytes of a file item are kept until the computer took them. */
    fun fileOf(id: String): File? = files?.let { File(it, id) }

    /**
     * A text to add to [library], with the 公众号 article it names as the phone read it, if it was, and what is asked
     * besides the paper ([Keeping]: the article kept whole, a tag).
     */
    fun addText(library: String, libraryName: String, text: String, article: ArticleRead? = null, keeping: Keeping? = null): OutboxItem =
        add(OutboxItem(randomHex(), library, libraryName, text = text.trim(), atMs = clock(), article = article, keeping = keeping?.asked))

    /** The 公众号 article of an item, read now: it can go. */
    fun read(id: String, article: ArticleRead) = update(id) { it.copy(article = article) }

    /**
     * A file to send to [library], moved from [source] (a copy the app made when it was shared) into the outbox's own
     * storage. Throws [FileRefused] for one the computer would not take for its size.
     */
    fun addFile(library: String, libraryName: String, name: String, source: File): OutboxItem = keep(source) { id, size, sha256 ->
        OutboxItem(id, library, libraryName, name = name, size = size, sha256 = sha256, atMs = clock())
    }

    /** A web page as the phone showed it (收这一页), to be a record of [library] with [tag] put on it. Throws as [addFile] does. */
    fun addPage(library: String, libraryName: String, page: ShownPage, tag: String = ""): OutboxItem {
        files?.mkdirs()
        val source = File.createTempFile("page", null, files)
        try {
            source.writeText(page.html)
            return keep(source) { id, size, sha256 ->
                OutboxItem(id, library, libraryName, text = page.url, name = page.name, size = size, sha256 = sha256, atMs = clock(), article = page.article, keeping = Keeping(tag = tag).asked, page = page.url)
            }
        } finally {
            source.delete()
        }
    }

    /** [source] moved into the outbox's own storage, and the item [make] makes of its id, size and hash. */
    private fun keep(source: File, make: (id: String, size: Long, sha256: String) -> OutboxItem): OutboxItem {
        val size = source.length()
        if (size == 0L || size > UPLOAD_MOST) {
            source.delete()
            throw FileRefused(tooLarge = size > 0)
        }
        val id = randomHex()
        val digest = MessageDigest.getInstance("SHA-256")
        source.inputStream().use { input ->
            val buffer = ByteArray(64 * 1024)
            while (true) {
                val n = input.read(buffer)
                if (n < 0) break
                digest.update(buffer, 0, n)
            }
        }
        fileOf(id)?.let { target ->
            target.parentFile.mkdirs()
            if (!source.renameTo(target)) { source.copyTo(target, overwrite = true); source.delete() }
        }
        return add(make(id, size, hex(digest.digest())))
    }

    private fun add(item: OutboxItem): OutboxItem {
        change { it + item }
        return item
    }

    /** Takes an item off (one not on its way now and not done), with its file. Whether it was there to take. */
    fun remove(id: String): Boolean {
        var gone = false
        change { items -> items.filterNot { it.id == id && it.deletable.also { d -> gone = d } } }
        if (gone) fileOf(id)?.delete()
        return gone
    }

    /** 再试一次: an item that did not go waits again, with its attempts counted anew. */
    fun retry(id: String) = update(id) { if (it.state == OutboxItem.State.FAILED || it.state == OutboxItem.State.UNREAD) it.copy(state = OutboxItem.State.WAITING, tries = 0, error = null, answerJson = null, endedAtMs = 0) else it }

    /** Takes off what ended more than 7 days ago. */
    fun prune() {
        val now = clock()
        val old = list.value.filter { it.ended && now - it.endedAtMs > KEEP_ENDED_MS }.map { it.id }.toSet()
        if (old.isEmpty()) return
        change { items -> items.filterNot { it.id in old } }
        old.forEach { fileOf(it)?.delete() }
    }

    /** Everything of this pairing's outbox, gone (the pairing ended). */
    fun forget() {
        synchronized(lock) { list.value = emptyList() }
        folder?.deleteRecursively()
    }

    /**
     * Sends what is due, in order, one at a time, to [peer]. An item the computer answered is done (or not taken, or
     * failed when sending it again may help); a failure that says the computer is not there puts the item back to wait
     * and ends the run. Gives the items done in this run.
     */
    suspend fun deliver(peer: Peer): List<OutboxItem> {
        if (!sends) return emptyList()
        return delivering.withLock {
            prune()
            val done = mutableListOf<OutboxItem>()
            val tried = HashSet<String>()
            while (true) {
                val next = list.value.firstOrNull { it.ready && it.id !in tried } ?: break
                tried += next.id
                update(next.id) { it.copy(state = OutboxItem.State.SENDING, tries = it.tries + 1, error = null) }
                try {
                    val added = if (next.page.isNotEmpty()) sendPage(peer, next) else if (next.isFile) sendFile(peer, next) else peer.add(next.library, next.text, next.id, next.article, next.keeping)
                    val state = stateOf(added)
                    update(next.id) { it.copy(state = state, answerJson = added.json, endedAtMs = if (state == OutboxItem.State.FAILED) 0 else clock(), sent = if (state == OutboxItem.State.DONE) it.size else it.sent,
                        // A page's words are long and wanted no more: the answer has its title.
                        article = it.article.takeUnless { _ -> it.page.isNotEmpty() && state == OutboxItem.State.DONE && added.title.isNotEmpty() }) }
                    if (state != OutboxItem.State.FAILED) fileOf(next.id)?.delete()
                    if (state == OutboxItem.State.DONE) this[next.id]?.let(done::add)
                } catch (e: CancellationException) {
                    update(next.id) { it.copy(state = OutboxItem.State.WAITING, tries = maxOf(0, it.tries - 1)) }
                    throw e
                } catch (e: PeerError) {
                    if (away(e)) {
                        // Not the item's fault: it waits, its attempts not counted.
                        update(next.id) { it.copy(state = OutboxItem.State.WAITING, tries = maxOf(0, it.tries - 1)) }
                        break
                    }
                    val state = if (mayPass(e)) OutboxItem.State.FAILED else OutboxItem.State.UNREAD
                    update(next.id) { it.copy(state = state, error = e, endedAtMs = if (state == OutboxItem.State.UNREAD) clock() else 0) }
                    if (state == OutboxItem.State.UNREAD) fileOf(next.id)?.delete()
                } catch (e: Exception) {
                    update(next.id) { it.copy(state = OutboxItem.State.FAILED, error = PeerError(PeerError.Code.FAILED, e.message)) }
                }
            }
            done
        }
    }

    /**
     * A page kept as it was shown. A computer that takes no page yet refuses the file and is sent its words instead, as
     * an article to keep whole: by an id of their own, the same on every attempt, since it keeps its refusal by the
     * upload's.
     */
    private suspend fun sendPage(peer: Peer, item: OutboxItem): Added =
        try {
            sendFile(peer, item)
        } catch (e: PeerError) {
            if (e.code != PeerError.Code.REFUSED || item.article == null) throw e
            peer.add(item.library, item.page, item.id.reversed(), item.article, Keeping(whole = true, tag = item.keeping?.tag ?: ""))
        }

    /**
     * A file in `put` parts: first a part of size 0 at 0, which the computer answers with how much it holds; then one
     * part at a time from there, each sent once the one before was answered, until the last is answered with the row.
     */
    private suspend fun sendFile(peer: Peer, item: OutboxItem): Added {
        val file = fileOf(item.id)?.takeIf { it.isFile } ?: throw PeerError(PeerError.Code.NOT_FOUND)
        val total = item.size
        var answer = peer.put(item.id, item.library, item.name, PutPart(0, 0, total, item.sha256, false), ByteArray(0), item.page, item.keeping?.tag ?: "")
        var stalls = 0
        RandomAccessFile(file, "r").use { bytes ->
            while (true) {
                val have = when (val said = answer) {
                    is Put.Taken -> return said.added
                    is Put.Have -> said.have.coerceIn(0, total)
                }
                update(item.id) { it.copy(sent = have) }
                // Holding all of it and no row yet: the last part again, of nothing, has the computer take it in.
                val size = minOf(RelayPeer.PART_MOST.toLong(), total - have).toInt()
                val part = ByteArray(size)
                bytes.seek(have)
                bytes.readFully(part)
                answer = peer.put(item.id, item.library, item.name, PutPart(have, size.toLong(), total, item.sha256, have + size == total), part, item.page, item.keeping?.tag ?: "")
                // A part that moved nothing on (written nowhere): once is a part lost on the way; again and again, something wrong.
                val moved = (answer as? Put.Have)?.let { it.have > have } ?: true
                if (moved) stalls = 0 else if (++stalls >= STALLS_MOST) throw PeerError(PeerError.Code.BROKEN)
            }
        }
    }

    private fun update(id: String, change: (OutboxItem) -> OutboxItem) = change { items -> items.map { if (it.id == id) change(it) else it } }

    private fun change(how: (List<OutboxItem>) -> List<OutboxItem>) {
        synchronized(lock) {
            list.value = how(list.value)
            save(list.value)
        }
    }

    private fun load(): List<OutboxItem> {
        val folder = folder ?: return emptyList()
        val json = try { File(folder, ITEMS).takeIf { it.isFile }?.let { parseJson(it.readBytes()) } } catch (_: Exception) { null } ?: return emptyList()
        // One on its way when the app was stopped waits again; the computer knows it by its id.
        return json.list.mapNotNull { OutboxItem.of(it) }.map { if (it.state == OutboxItem.State.SENDING) it.copy(state = OutboxItem.State.WAITING) else it }
    }

    private fun save(items: List<OutboxItem>) {
        val folder = folder ?: return
        folder.mkdirs()
        val target = File(folder, ITEMS)
        val temporary = File(folder, "$ITEMS.tmp")
        try {
            temporary.writeText(JsonArray(items.map { it.json() }).encoded())
            if (!temporary.renameTo(target)) { target.delete(); temporary.renameTo(target) }
        } catch (_: Exception) {
            temporary.delete()
        }
    }
}

/** What kind of file the computer takes: a PDF (by its bytes), or a file of references (by its name, then its first bytes). */
object FileKinds {
    enum class Kind { PDF, REFERENCES }

    /** The endings of the files of references the computer reads (`import_references`). */
    val REFERENCE_ENDINGS = setOf("ris", "enw", "nbib", "bib", "ciw", "xml", "txt")

    /** The kind of a file of this name beginning with [head] (its first kilobyte or so); null for one the computer would not take. */
    fun of(name: String, head: ByteArray): Kind? {
        // A PDF may have a few bytes before its header; readers look in the first kilobyte.
        if (head.copyOf(minOf(head.size, 1024)).toString(Charsets.ISO_8859_1).contains("%PDF-")) return Kind.PDF
        val ending = name.substringAfterLast('.', "").lowercase()
        val start = head.toString(Charsets.UTF_8).trimStart('\uFEFF', ' ', '\n', '\r', '\t')
        val looks = start.startsWith("TY  -") || start.startsWith("%0 ") || start.startsWith("PMID-") || start.startsWith("FN ") || start.startsWith("PT ") ||
            Regex("^@[A-Za-z]+\\s*[{(]").containsMatchIn(start) || start.startsWith("<xml>") || (start.startsWith("<?xml") && start.contains("<xml>"))
        return when {
            // Named a PDF and not one.
            ending == "pdf" -> null
            ending == "txt" || ending == "xml" -> if (looks) Kind.REFERENCES else null
            ending in REFERENCE_ENDINGS -> Kind.REFERENCES
            looks -> Kind.REFERENCES
            else -> null
        }
    }
}
