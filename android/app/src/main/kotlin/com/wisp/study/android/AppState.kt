package com.wisp.study.android

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.provider.Settings
import androidx.compose.runtime.getValue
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
    private var presenceJob: Job? = null

    /** The demo's fixtures, taken from `ios/Demo/fixtures` at build time into the app's assets. */
    val demoFixtures by lazy { DemoFixtures { path -> try { context.assets.open("demo/$path").use { it.readBytes() } } catch (_: Exception) { null } } }

    init {
        store.pairing?.let { saved -> relayPeer(saved)?.let { pairing = saved; start(it, Mode.PAIRED) } }
        // A network that comes back ends the wait between tries at once.
        context.getSystemService(ConnectivityManager::class.java)?.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) { peer?.networkChanged() }
        })
    }

    private fun relayPeer(pairing: Pairing): RelayPeer? = try {
        RelayPeer(pairing, http, store.deviceId, deviceName(), BuildConfig.VERSION_NAME)
    } catch (_: IllegalArgumentException) { null }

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
        store.pairing = null
        pairing = null
        stop()
        mode = Mode.WELCOME
        notice = context.getString(R.string.notice_unpaired_by_computer)
    }

    private fun stop(close: Boolean = true) {
        presenceJob?.cancel()
        presenceJob = null
        if (close) peer?.close()
        peer = null
        hello = null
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
