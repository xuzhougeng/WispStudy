package com.wisp.study.android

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

    private fun take(intent: Intent?) {
        if (intent?.action == Intent.ACTION_VIEW) intent.dataString?.let(state::open)
        // Text shared from another app (a browser shares a page's title and address): 添加文献.
        if (intent?.action == Intent.ACTION_SEND && intent.type?.startsWith("text/") == true) {
            val text = listOfNotNull(intent.getStringExtra(Intent.EXTRA_SUBJECT), intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString())
                .map { it.trim() }.filter { it.isNotEmpty() }.distinct()
            // A subject the text already holds is not said twice.
            val whole = if (text.size == 2 && text[1].contains(text[0])) text[1] else text.joinToString("\n")
            if (whole.isNotEmpty()) state.shared = whole
        }
        // A notification of the computer's tapped: 接力, where it leads.
        Notices.of(intent)?.let { if (state.mode == AppState.Mode.PAIRED) state.notices.open(it) }
        // The podcast's notification tapped: its player.
        if (intent?.action == PodcastService.OPEN) state.listening.toOpen = true
    }
}
