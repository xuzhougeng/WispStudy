package com.wisp.study.android.ui

import android.annotation.SuppressLint
import android.graphics.Bitmap
import android.view.ViewGroup
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import com.wisp.study.android.R
import com.wisp.study.remote.ShownPage
import com.wisp.study.remote.parseJson
import com.wisp.study.remote.str
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlin.coroutines.resume

/** How often the page's script may ask to be run again (it gives up waiting by itself long before). */
private const val RUNS_MOST = 20

/** The page's address is followed only on the web; a link into another app is not. */
private val WEB = setOf("http", "https")

/** What the page says of itself while it is on show. */
private class Shown(url: String) {
    var host by mutableStateOf(hostOf(url))
    var progress by mutableStateOf(0)
    /** Why the page could not be opened: what stands in its place is the browser's own words, not to be kept. */
    var failure by mutableStateOf<String?>(null)
    var canGoBack by mutableStateOf(false)
    var gone by mutableStateOf(false)
}

private fun hostOf(url: String?): String = url?.substringAfter("://", "")?.substringBefore('/')?.substringBefore('?')?.substringBefore(':') ?: ""

/**
 * 收这一页: a web page opened in the app, where its scripts run and its dialogs open under the person's finger, and kept
 * as it stands on the screen: the page, or the dialog open over it, alone. The computer cannot do this: it has a page's
 * source and no browser. What was kept goes to [keep], which gives the sentence to show when it could not take it; the
 * page stays open for the next dialog. docs/dev/mobile.md, "A page kept as it is shown".
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun PageKeeper(url: String, keep: suspend (ShownPage) -> String?, close: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val shown = remember(url) { Shown(url) }
    var reading by remember { mutableStateOf(false) }
    var kept by remember { mutableStateOf<String?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    val view = remember(url) {
        WebView(context).apply {
            // Said, not left out: a view that may wrap its content takes `vh` as 0, and a dialog so many `vh` high is then
            // not there at all, only the shade behind it.
            layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            settings.allowFileAccess = false
            settings.allowContentAccess = false
            settings.builtInZoomControls = true
            settings.displayZoomControls = false
            settings.useWideViewPort = true
            settings.loadWithOverviewMode = true
            webViewClient = object : WebViewClient() {
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean = request.url.scheme?.lowercase() !in WEB

                override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) { shown.failure = null; shown.host = hostOf(url) }

                override fun doUpdateVisitedHistory(view: WebView, url: String?, isReload: Boolean) { shown.canGoBack = view.canGoBack() }

                override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                    if (request.isForMainFrame) shown.failure = error.description?.toString() ?: ""
                }

                // The page's own process ended (out of memory): this page is given up, not the app.
                override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean { shown.gone = true; return true }
            }
            webChromeClient = object : WebChromeClient() {
                override fun onProgressChanged(view: WebView, progress: Int) { shown.progress = progress }
            }
            loadUrl(url)
        }
    }
    DisposableEffect(view) { onDispose { view.stopLoading(); view.destroy() } }
    if (shown.gone) { androidx.compose.runtime.LaunchedEffect(Unit) { close() }; return }

    fun take() {
        reading = true
        problem = null
        scope.launch {
            try {
                val page = view.shownPage()
                if (page == null) problem = context.getString(R.string.page_no_words)
                else {
                    problem = keep(page)
                    if (problem == null) kept = page.article.title.ifEmpty { shown.host }
                }
            } finally {
                reading = false
            }
        }
    }

    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false, dismissOnClickOutside = false)) {
        // A window of its own, which does not take the bars' colours from the app's.
        val dark = wisp.dark
        val window = (LocalView.current.parent as? DialogWindowProvider)?.window
        SideEffect { window?.let { WindowCompat.getInsetsController(it, it.decorView).apply { isAppearanceLightStatusBars = !dark; isAppearanceLightNavigationBars = !dark } } }
        // Back goes back in the page first, then leaves it.
        BackHandler(enabled = shown.canGoBack) { view.goBack() }
        Column(Modifier.fillMaxSize().background(wisp.ground).windowInsetsPadding(WindowInsets.safeDrawing).testTag("page-keeper")) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = close, modifier = Modifier.testTag("page-close")) { Text(stringResource(if (kept == null) R.string.close else R.string.done)) }
                Text(shown.host, style = MaterialTheme.typography.titleSmall, color = wisp.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f).padding(horizontal = 8.dp))
            }
            Box(Modifier.fillMaxWidth()) {
                HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
                if (shown.progress < 100) LinearProgressIndicator(progress = { shown.progress / 100f }, modifier = Modifier.fillMaxWidth())
            }
            AndroidView({ view }, Modifier.fillMaxWidth().weight(1f).testTag("page-view"))
            HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                val trouble = problem ?: shown.failure?.let { stringResource(R.string.page_failed, it) }
                val said = trouble ?: kept?.let { stringResource(R.string.page_kept, it) }
                if (said != null) Text(
                    said, style = MaterialTheme.typography.bodyMedium, color = if (trouble != null) wisp.warn else wisp.accent, maxLines = 2, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.testTag("page-said").semantics { liveRegion = LiveRegionMode.Polite },
                )
                Button(onClick = ::take, enabled = !reading && shown.failure == null, shape = RoundedCornerShape(14.dp), modifier = Modifier.fillMaxWidth().testTag("page-keep")) {
                    if (reading) { CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp); Spacer(Modifier.size(8.dp)) }
                    Text(stringResource(if (reading) R.string.page_reading else R.string.page_keep))
                }
            }
        }
    }
}

/**
 * The page as it stands, read by the script both apps run (`ios/WispStudy/Web/page.js`), or null when it has no words to
 * keep or is a check to pass. The script asks to be run again while pictures further down are on their way.
 */
private suspend fun WebView.shownPage(): ShownPage? {
    val script = withContext(Dispatchers.IO) { context.assets.open("web/page.js").use { it.readBytes().toString(Charsets.UTF_8) } }
    repeat(RUNS_MOST) {
        val result = suspendCancellableCoroutine<String?> { going -> evaluateJavascript(script) { if (going.isActive) going.resume(it) } }
        // The script gives a JSON text, which comes as a JSON string; with the page's pictures in it, some megabytes.
        val json = withContext(Dispatchers.Default) { parseJson(parseJson(result ?: "").str ?: "") }
        if (!ShownPage.waits(json)) return withContext(Dispatchers.Default) { ShownPage.of(json) }
        delay(500)
    }
    return null
}
