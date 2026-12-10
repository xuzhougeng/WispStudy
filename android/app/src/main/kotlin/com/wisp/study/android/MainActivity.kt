package com.wisp.study.android

import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.wisp.study.android.ui.Root
import com.wisp.study.android.ui.WispTheme

class MainActivity : ComponentActivity() {
    private val state get() = (application as WispApp).state

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // `-e demo fast` (adb) opens the demo at once with shorter pauses, as the iPhone app's launch arguments do.
        if (savedInstanceState == null) {
            intent?.getStringExtra("demo")?.let { if (state.mode == AppState.Mode.WELCOME) state.startDemo(if (it == "fast") 0.15 else 1.0) }
            take(intent)
        }
        // A debug build tries the update against a stand-in of GitHub's API: `-e updates http://10.0.2.2:8766` (empty: GitHub).
        if (BuildConfig.DEBUG) intent?.getStringExtra("updates")?.let { state.updates.tryAgainst(it) }
        state.updates.checkIfDue()
        setContent { WispTheme { Root(state) } }
    }

    /** The app came to the front: the computer's own relay may be in reach now, or no longer (step 5). */
    override fun onStart() {
        super.onStart()
        state.cameToFront()
    }

    override fun onResume() {
        super.onResume()
        state.active = true
        // Back from the system's setting that lets the app install apps: the update goes on.
        state.updates.cameBack(this)
    }

    override fun onPause() {
        super.onPause()
        state.active = false
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        take(intent)
    }

    /**
     * The app has the focus: the clipboard may be read now (Android lets only the app in front read it). It is read
     * only when it holds text that came since the last look, by the clip's time.
     */
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus || state.mode != AppState.Mode.PAIRED) return
        val clipboard = getSystemService(ClipboardManager::class.java) ?: return
        val description = clipboard.primaryClipDescription ?: return
        if (!description.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) && !description.hasMimeType(ClipDescription.MIMETYPE_TEXT_URILIST) && !description.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML)) return
        val seen = description.timestamp.toString()
        if (getSharedPreferences("ui", MODE_PRIVATE).getString("clipOffered", null) == seen) return
        val text = try { clipboard.primaryClip?.getItemAt(0)?.coerceToText(this)?.toString() } catch (_: Exception) { null }
        state.clipboard(text, seen)
    }

    private fun take(intent: Intent?) {
        intent ?: return
        val text = Sharing.text(intent.getStringExtra(Intent.EXTRA_SUBJECT), intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString())
        when (Sharing.what(intent.action, intent.type, intent.data?.scheme, Incoming.count(intent), text)) {
            Sharing.What.LINK -> intent.dataString?.let(state::open)
            // Text shared from another app (a browser shares a page's title and address): 添加文献.
            Sharing.What.TEXT -> state.receive(text, emptyList())
            // PDFs and files of references, sent (微信's 发送给朋友 → this app) or opened (「用其他应用打开」).
            Sharing.What.FILES -> state.receive(if (intent.action == Intent.ACTION_VIEW) "" else text, Incoming.uris(intent))
            Sharing.What.NONE -> {}
        }
        // The 待发箱's notification tapped.
        if (intent.action == OutboxNotes.OPEN) state.toOutbox = true
        // A notification of the computer's tapped: 接力, where it leads.
        Notices.of(intent)?.let { if (state.mode == AppState.Mode.PAIRED) state.notices.open(it) }
        // The podcast's notification tapped: its player.
        if (intent?.action == PodcastService.OPEN) state.listening.toOpen = true
    }
}
