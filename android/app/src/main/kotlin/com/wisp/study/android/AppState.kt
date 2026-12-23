package com.wisp.study.android

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Build
import android.provider.Settings
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.wisp.study.remote.Hello
import com.wisp.study.remote.Outbox
import com.wisp.study.remote.OutboxItem
import com.wisp.study.remote.demo.DemoOutbox
import com.wisp.study.remote.Pairing
import com.wisp.study.remote.PairingLink
import com.wisp.study.remote.PdfCache
import com.wisp.study.remote.Peer
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.Presence
import com.wisp.study.remote.RelayPeer
import com.wisp.study.remote.Route
import com.wisp.study.remote.UrlHttp
import com.wisp.study.remote.demo.DemoFixtures
import com.wisp.study.remote.demo.DemoPeer
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import java.io.File

/** What the app is showing: the welcome screen, the demo, or a paired computer. Lives as long as the process. */
class AppState(private val context: Context) {
    enum class Mode { WELCOME, DEMO, PAIRED }

    val scope: CoroutineScope = MainScope()
    private val store = PairingStore(context)
    val reading = ReadingList(context)
    val cache = PdfCache(File(context.cacheDir, "pdf"))
    val updates = Updates(context, scope)
    /** 播客: the player, which plays on while the screens come and go. */
    val listening = Listening(context, scope)
    /** 留着离线看: papers and libraries fetched ahead of time on Wi‑Fi. */
    val keeping = Keeping(context, scope, cache, listening.cache)
    /** Where the pairings' shelves of what the computer answered are kept (`OfflineShelf`), in the app's own files. */
    val offline = File(context.filesDir, "offline")
    val http = UrlHttp("WispStudy-Android/${BuildConfig.VERSION_NAME}")

    var mode by mutableStateOf(Mode.WELCOME); private set
    var peer by mutableStateOf<Peer?>(null); private set
    var pairing by mutableStateOf<Pairing?>(null); private set
    /** The computer's name and libraries, from its `hello`. */
    var hello by mutableStateOf<Hello?>(null)
    var presence by mutableStateOf(Presence.CONNECTING); private set
    /** A pairing link opened from outside (a code read by another app, a tapped link) waiting for a yes. */
    var offeredLink by mutableStateOf<PairingLink?>(null)
    /** A sentence the welcome screen shows once: why a link was not taken, or that the pairing ended. */
    var notice by mutableStateOf<String?>(null)
    /** A citation link opened from outside while paired, for the shell to follow. */
    var openedLink by mutableStateOf<com.wisp.study.remote.OpenLink?>(null)
    /** The relay the computer is reached by now (`null` before one is chosen, and in the demo). */
    var route by mutableStateOf<Route?>(null); private set
    /** Whether the phone is on Wi-Fi or Ethernet, where the computer's own relay may be. */
    @Volatile private var localNetwork = false
    private var readingJob: Job? = null
    private var presenceJob: Job? = null
    private var routeJob: Job? = null
    private var noticesJob: Job? = null
    /** What the computer told of by itself, and what of it to open. */
    val notices = Notices(context)
    /** The papers opened lately, as the launcher's shortcuts. */
    val shortcuts = PaperShortcuts(context)
    /** The app is in front (its activity resumed). */
    @Volatile var active = false
    /** 生成播客 asked from the phone, followed while the screens come and go. */
    val makings = Makings(scope)
    /** What was shared to the app from another (a page's title and address, PDFs, a file of references), for 添加文献. */
    var shared by mutableStateOf<Shared?>(null)
    /** The 待发箱 of the computer paired (or the demo's): what was added on the phone, on its way to the computer. */
    var outbox by mutableStateOf<Outbox?>(null); private set
    /** Its items as the screens draw them. */
    var outboxItems by mutableStateOf<List<OutboxItem>>(emptyList()); private set
    private var outboxJob: Job? = null
    /** Where the pairings' outboxes are kept, beside the offline shelf. */
    val outboxRoot = File(context.filesDir, "outbox")
    /** Items the computer took while the app was not in front, told by one notification until the app is opened. */
    private val doneAway = mutableListOf<OutboxItem>()
    /** The notification of the 待发箱 tapped: the shell opens it. */
    var toOutbox by mutableStateOf(false)
    /** The 待发箱 item whose 公众号 article the add sheet is reading now: the 待发箱 does not read it too. */
    var readingArticle by mutableStateOf<String?>(null)
    /** An address or DOI found on the clipboard when the app came to the front, offered on the shelf once. */
    var clipOffer by mutableStateOf<String?>(null)
    /** How many papers were added to each library from the phone: a library on the stack reads its list again. */
    val added = mutableStateMapOf<String, Int>()
    /** Passages quoted and pieces of pages cut out in a PDF, waiting at its paper's question box. */
    val quoting = Quoting()
    /** What the computer takes with a question besides its words; null before its `hello`, and from an earlier build. */
    val takes: com.wisp.study.remote.Takes? get() = hello?.takes

    /** The demo's fixtures, taken from `ios/Demo/fixtures` at build time into the app's assets. */
    val demoFixtures by lazy { DemoFixtures { path -> try { context.assets.open("demo/$path").use { it.readBytes() } } catch (_: Exception) { null } } }

    init {
        // A network that comes back ends the wait between tries at once; one that changes, or changes kind (Wi-Fi to
        // mobile data), has the relay chosen again (step 5: the computer's own is tried only on Wi-Fi or Ethernet).
        context.getSystemService(ConnectivityManager::class.java)?.let { connectivity ->
            localNetwork = connectivity.getNetworkCapabilities(connectivity.activeNetwork)?.let(::isLocal) ?: false
            connectivity.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
                private var network: Network? = null

                override fun onAvailable(network: Network) {
                    this.network = network
                    peer?.networkChanged()
                }

                override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                    val local = isLocal(capabilities)
                    if (network == this.network && local == localNetwork) return
                    this.network = network
                    localNetwork = local
                    peer?.networkChanged()
                }

                override fun onLost(network: Network) {
                    this.network = null
                    localNetwork = false
                    peer?.networkChanged()
                }
            })
        }
        store.pairing?.let { saved -> relayPeer(saved)?.let { pairing = saved; start(it, Mode.PAIRED) } }
        // Copies of shared files a sheet left behind when the app was stopped under it.
        scope.launch(kotlinx.coroutines.Dispatchers.IO) { Incoming.sweep(context) }
    }

    private fun isLocal(capabilities: NetworkCapabilities) =
        capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)

    private fun relayPeer(pairing: Pairing): RelayPeer? = try {
        RelayPeer(pairing, http, store.deviceId, deviceName(), BuildConfig.VERSION_NAME, localNetwork = { localNetwork }, nearLearnt = { near -> scope.launch { learntNear(pairing.secret, near) } }, relayLearnt = { relay -> scope.launch { learntRelay(pairing.secret, relay) } }, offline = offline)
    } catch (_: IllegalArgumentException) { null }

    /** The computer's own relay as its `hello` said it now, kept with the pairing for the next start. */
    /** A `hello` moved the pairing to the far relay the computer goes through now: kept as the pairing's relay. */
    private fun learntRelay(secret: String, relay: String) {
        val pairing = pairing?.takeIf { it.secret == secret && it.relay != relay } ?: return
        this.pairing = pairing.copy(relay = relay).also { store.pairing = it }
    }

    private fun learntNear(secret: String, near: String?) {
        val pairing = pairing?.takeIf { it.secret == secret && it.near != near } ?: return
        this.pairing = pairing.copy(near = near).also { store.pairing = it }
    }

    /** The app came to the front: the relay is chosen again, and what waits in the 待发箱 goes if the computer is there. */
    fun cameToFront() {
        peer?.cameToFront()
        synchronized(doneAway) { doneAway.clear() }
        outbox?.prune()
        if (presence == Presence.HERE) { sendOutbox(); checkReading() }
    }

    /** The name the person gave the phone in its settings, or its model. */
    private fun deviceName(): String =
        Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)?.takeIf { it.isNotBlank() } ?: Build.MODEL ?: "Android"

    fun startDemo(pace: Double = 1.0) {
        notice = null
        start(DemoPeer(demoFixtures, context.getString(R.string.demo_computer), pace), Mode.DEMO)
    }

    fun leaveDemo() {
        stop()
        mode = Mode.WELCOME
    }

    /** Pairs with the computer of a link: keeps the secret under the Keystore and says `hello`. */
    fun pair(link: PairingLink) {
        val pairing = Pairing.of(link, System.currentTimeMillis())
        val peer = relayPeer(pairing) ?: return
        stop()
        notice = null
        store.pairing = pairing
        this.pairing = pairing
        start(peer, Mode.PAIRED)
    }

    fun unpair() {
        val peer = peer
        forgetOutbox(peer)
        forgetKept(peer)
        notices.forget()
        shortcuts.forget()
        NoticeJob.cancel(context)
        store.pairing = null
        pairing = null
        stop(close = false)
        mode = Mode.WELCOME
        scope.launch { peer?.unpair() }
    }

    private fun start(peer: Peer, mode: Mode) {
        this.peer = peer
        this.mode = mode
        hello = null
        presence = Presence.CONNECTING
        route = null
        routeJob = scope.launch { peer.route().collect { if (this@AppState.peer === peer) route = it } }
        noticesJob = scope.launch { peer.notices().collect { if (this@AppState.peer === peer) notices.take(it, active) } }
        if (mode == Mode.PAIRED) NoticeJob.schedule(context)
        val box = when {
            peer is RelayPeer -> Outbox.of(outboxRoot, peer.keys.room)
            peer.isDemo -> DemoOutbox.of(demoFixtures, context.getString(R.string.demo_outbox_article), context.getString(R.string.demo_outbox_site))
            else -> null
        }
        outbox = box
        outboxJob = box?.let { scope.launch { it.items.collect { items -> if (this@AppState.peer === peer) outboxItems = items } } }
        if (box != null && peer is RelayPeer && box.dueCount > 0) OutboxWorker.schedule(context, peer.keys.room)
        if (peer is RelayPeer) readingJob = scope.launch {
            peer.readingHints.collect { if (this@AppState.peer === peer) reading.receive(peer) }
        }
        presenceJob = scope.launch {
            peer.presence().collect { state ->
                if (this@AppState.peer !== peer) return@collect
                val was = presence
                presence = state
                if (state == Presence.UNPAIRED) ended()
                // The computer is back: what waits goes.
                if (state == Presence.HERE && was != Presence.HERE) { sendOutbox(); checkReading() }
            }
        }
        // `hello` is said by the shelf, the first screen of every peer.
    }

    private fun checkReading() {
        if (hello?.reading == true && presence == Presence.HERE) (peer as? RelayPeer)?.checkReading()
    }

    /** Asks the computer for its name and libraries; called again when the shelf is pulled. Gives the error, if any. */
    suspend fun sayHello(): PeerError? {
        val peer = peer ?: return null
        return try {
            val hello = peer.hello()
            if (this.peer !== peer) return null
            this.hello = hello
            checkReading()
            val pairing = pairing
            if (mode == Mode.PAIRED && pairing != null && hello.name.isNotEmpty() && pairing.name != hello.name) {
                this.pairing = pairing.copy(name = hello.name).also { store.pairing = it }
            }
            null
        } catch (e: PeerError) {
            if (e.code == PeerError.Code.UNPAIRED) ended()
            e
        } catch (e: CancellationException) {
            null
        }
    }

    /** The computer ended the pairing: the secret is forgotten and the welcome screen says so. */
    private fun ended() {
        forgetOutbox(peer)
        forgetKept(peer)
        notices.forget()
        shortcuts.forget()
        NoticeJob.cancel(context)
        store.pairing = null
        pairing = null
        stop()
        mode = Mode.WELCOME
        notice = context.getString(R.string.notice_unpaired_by_computer)
    }

    private fun stop(close: Boolean = true) {
        // The sound came from this computer (or the demo): it stops with it, and so does following its podcasts.
        listening.stop()
        makings.stopAll()
        quoting.forget()
        readingJob?.cancel()
        readingJob = null
        presenceJob?.cancel()
        presenceJob = null
        routeJob?.cancel()
        routeJob = null
        noticesJob?.cancel()
        noticesJob = null
        outboxJob?.cancel()
        outboxJob = null
        outbox = null
        outboxItems = emptyList()
        clipOffer = null
        route = null
        if (close) peer?.close()
        peer = null
        hello = null
    }

    /** Everything kept of a computer this phone is no longer paired with: its answers, PDFs and podcasts. */
    private fun forgetKept(peer: Peer?) {
        val shelf = (peer as? RelayPeer)?.shelf ?: return
        keeping.stop()
        scope.launch(kotlinx.coroutines.Dispatchers.IO) {
            shelf.forget()
            cache.clear(shelf.scope)
            listening.cache.clear(scope = shelf.scope)
        }
    }

    /** The 待发箱 of a computer this phone is no longer paired with: nothing of it can go now. */
    private fun forgetOutbox(peer: Peer?) {
        val room = (peer as? RelayPeer)?.keys?.room ?: return
        OutboxWorker.cancel(context, room)
        outbox?.forget()
    }

    /**
     * Adds to the 待发箱 what the add sheet was given for [library]: the text, if any, and each file. The items made,
     * and the sentences of files it could not take.
     */
    fun addToOutbox(library: String, libraryName: String, text: String, files: List<SharedFile>, keeping: com.wisp.study.remote.Keeping? = null): Pair<List<OutboxItem>, List<String>> {
        val box = outbox ?: return emptyList<OutboxItem>() to emptyList()
        val made = mutableListOf<OutboxItem>()
        val notes = mutableListOf<String>()
        if (text.isNotBlank()) made += box.addText(library, libraryName, text, keeping = keeping)
        for (file in files) {
            try {
                made += box.addFile(library, libraryName, file.name, file.file)
            } catch (e: Outbox.FileRefused) {
                notes += context.getString(if (e.tooLarge) R.string.add_file_too_large else R.string.add_file_refused, file.name)
            }
        }
        return made to notes
    }

    /** A page kept as it was shown (收这一页), into the 待发箱: its item, or why not. Off the main thread: it is written and hashed. */
    suspend fun keepPage(library: String, libraryName: String, page: com.wisp.study.remote.ShownPage, tag: String): Pair<OutboxItem?, String?> = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) {
        val box = outbox ?: return@withContext null to context.getString(R.string.add_file_unreadable, page.name)
        try {
            box.addPage(library, libraryName, page, tag) to null
        } catch (e: Outbox.FileRefused) {
            null to context.getString(if (e.tooLarge) R.string.add_file_too_large else R.string.add_file_unreadable, page.name)
        } catch (e: java.io.IOException) {
            null to context.getString(R.string.add_file_unreadable, page.name)
        }
    }

    /**
     * Sends what waits in the 待发箱, in order, one at a time. The run ends by itself when the computer turns out to be
     * away; what is left waits for the presence to come back, or for the job that sends while the app is closed.
     */
    fun sendOutbox() {
        val peer = peer ?: return
        val box = outbox ?: return
        if (mode != Mode.PAIRED || box.dueCount == 0) return
        scope.launch {
            val done = box.deliver(peer)
            if (this@AppState.peer !== peer) return@launch
            told(done)
            if (box.dueCount > 0) (peer as? RelayPeer)?.let { OutboxWorker.schedule(context, it.keys.room) }
        }
    }

    /** The job that sends while the app is closed: whether nothing is left to send (else it is tried again later). */
    suspend fun sendOutboxInBackground(room: String): Boolean {
        val peer = peer as? RelayPeer ?: return true
        val box = outbox ?: return true
        if (mode != Mode.PAIRED || peer.keys.room != room) return true
        if (box.dueCount == 0) return true
        if (peer.seenNow() != Presence.HERE) return false
        val done = box.deliver(peer)
        kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.Main) { told(done) }
        return box.dueCount == 0
    }

    /** Items the computer took: their libraries read again; told by a notification when the app is not in front. */
    private fun told(done: List<OutboxItem>) {
        if (done.isEmpty()) return
        done.filter { it.answer?.reachedLibrary == true }.map { it.library }.distinct().forEach(::addedTo)
        if (!active) {
            val all = synchronized(doneAway) { doneAway += done; doneAway.toList() }
            OutboxNotes.post(context, notices, all)
        }
    }

    /** A paper was added to [library] from the phone: its list is read again, and the shelf's counts. */
    fun addedTo(library: String) {
        added[library] = (added[library] ?: 0) + 1
        scope.launch { sayHello() }
    }

    /** A paper `get_paper` answered and the paper's screen shows: the newest of the launcher's shortcuts, while paired. */
    fun opened(record: kotlinx.serialization.json.JsonElement, library: String, from: Peer) {
        if (mode == Mode.PAIRED && peer === from) shortcuts.opened(record, library)
    }

    /** The job that looks while the app is closed: one look at the relay, and a moment for what it found to be taken. */
    suspend fun lookForNotices() {
        val peer = peer?.takeIf { mode == Mode.PAIRED } ?: return
        peer.lookOnce()
        kotlinx.coroutines.delay(500)
    }

    /**
     * What another app shared or opened with this one: a text goes to the add sheet as it is; files are copied into the
     * app's storage at once, then the sheet opens with them. Unpaired, nothing is copied: the sheet says to pair first.
     */
    fun receive(text: String, uris: List<android.net.Uri>) {
        if (mode != Mode.PAIRED || uris.isEmpty()) {
            if (text.isNotBlank() || uris.isNotEmpty()) shared = Shared(text)
            return
        }
        scope.launch {
            val copied = kotlinx.coroutines.withContext(kotlinx.coroutines.Dispatchers.IO) { uris.map { Incoming.copy(context, it) } }
            val files = copied.mapNotNull { it.first }
            val notes = copied.mapNotNull { it.second }
            // Shared again while the sheet is open: what came is added to what it has.
            val before = shared
            shared = Shared(listOfNotNull(before?.text?.takeIf { it.isNotBlank() }, text.takeIf { it.isNotBlank() }).joinToString("\n"), before?.files.orEmpty() + files, before?.notes.orEmpty() + notes)
        }
    }

    /**
     * The clipboard's text as the app came to the front, while paired: an address or a DOI in it is offered on the
     * shelf, once ([seen] is the clip's own mark, so the same clip is not offered again).
     */
    fun clipboard(text: String?, seen: String) {
        if (mode != Mode.PAIRED) return
        val prefs = context.getSharedPreferences("ui", Context.MODE_PRIVATE)
        if (prefs.getString("clipOffered", null) == seen) return
        prefs.edit().putString("clipOffered", seen).apply()
        Sharing.link(text)?.let { clipOffer = it }
    }

    /** A `wisp-study://` address opened from outside: a pairing link is offered; a citation opens the paper when paired. */
    fun open(address: String) {
        when (val read = PairingLink.parse(address)) {
            is PairingLink.Read.Ok -> offeredLink = read.link
            is PairingLink.Read.Bad -> when (read.problem) {
                PairingLink.Problem.NOT_A_LINK -> com.wisp.study.remote.OpenLink.parse(address)?.let { if (peer != null) openedLink = it }
                else -> notice = context.getString(R.string.notice_link_incomplete)
            }
        }
    }
}
