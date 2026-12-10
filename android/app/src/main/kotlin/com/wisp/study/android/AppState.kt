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
    /** Text shared to the app from another (a page's title and address), for 添加文献. */
    var shared by mutableStateOf<String?>(null)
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
    }

    private fun isLocal(capabilities: NetworkCapabilities) =
        capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) || capabilities.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)

    private fun relayPeer(pairing: Pairing): RelayPeer? = try {
        RelayPeer(pairing, http, store.deviceId, deviceName(), BuildConfig.VERSION_NAME, localNetwork = { localNetwork }, nearLearnt = { near -> scope.launch { learntNear(pairing.secret, near) } }, offline = offline)
    } catch (_: IllegalArgumentException) { null }

    /** The computer's own relay as its `hello` said it now, kept with the pairing for the next start. */
    private fun learntNear(secret: String, near: String?) {
        val pairing = pairing?.takeIf { it.secret == secret && it.near != near } ?: return
        this.pairing = pairing.copy(near = near).also { store.pairing = it }
    }

    /** The app came to the front: the relay is chosen again. */
    fun cameToFront() = peer?.cameToFront()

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
        presenceJob = scope.launch {
            peer.presence().collect { state ->
                if (this@AppState.peer !== peer) return@collect
                presence = state
                if (state == Presence.UNPAIRED) ended()
            }
        }
        // `hello` is said by the shelf, the first screen of every peer.
    }

    /** Asks the computer for its name and libraries; called again when the shelf is pulled. Gives the error, if any. */
    suspend fun sayHello(): PeerError? {
        val peer = peer ?: return null
        return try {
            val hello = peer.hello()
            if (this.peer !== peer) return null
            this.hello = hello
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
        presenceJob?.cancel()
        presenceJob = null
        routeJob?.cancel()
        routeJob = null
        noticesJob?.cancel()
        noticesJob = null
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
