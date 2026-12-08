package com.wisp.study.android.ui

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Color
import android.os.Handler
import android.os.Looper
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.webkit.WebViewAssetLoader
import com.wisp.study.android.R
import kotlinx.serialization.json.JsonPrimitive
import java.io.ByteArrayInputStream

/**
 * An answer of the assistant, drawn from Markdown with tables and formulas in a web view that loads only the app's
 * own files: the iPhone's page (`ios/WispStudy/Web`, markdown-it and KaTeX), taken into the assets at build time,
 * with a bridge and the Android type and colours added as it is served. Links are handed to the app and opened
 * nowhere else; the view is as tall as the answer.
 */
@Composable
fun AnswerView(markdown: String, coming: Boolean, onLink: (String) -> Unit, modifier: Modifier = Modifier) {
    val context = LocalContext.current
    val dark = wisp.dark
    val scale = LocalDensity.current.fontScale
    val note = stringResource(R.string.mermaid_note)
    var height by remember { mutableFloatStateOf(24f) }
    val link by rememberUpdatedState(onLink)
    val page = remember { AnswerPage(context, { height = it }, { link(it) }) }
    DisposableEffect(page) { onDispose { page.view.destroy() } }
    AndroidView(
        factory = { page.view },
        update = { page.show(markdown, coming, dark, scale, note) },
        modifier = modifier.fillMaxWidth().height(height.dp),
    )
}

/** The JavaScript names the page calls: `WispAndroid.height`, `.link`, `.ready` (kept by proguard-rules.pro). */
class AnswerBridge(private val page: AnswerPage) {
    private val main = Handler(Looper.getMainLooper())

    @JavascriptInterface fun height(value: Double) { main.post { page.heightChanged(value.toFloat()) } }
    @JavascriptInterface fun link(address: String) { main.post { page.linked(address) } }
    @JavascriptInterface fun ready() { main.post { page.loaded() } }
}

class AnswerPage(context: Context, private val onHeight: (Float) -> Unit, private val onLink: (String) -> Unit) {
    private var ready = false
    private var shown: List<Any>? = null
    private var waiting: List<Any>? = null
    private var lastHeight = 0f

    private val loader = WebViewAssetLoader.Builder()
        .addPathHandler("/assets/", Assets(context))
        .build()

    @SuppressLint("SetJavaScriptEnabled")
    val view: WebView = WebView(context).apply {
        setBackgroundColor(Color.TRANSPARENT)
        isVerticalScrollBarEnabled = false
        isHorizontalScrollBarEnabled = false
        overScrollMode = WebView.OVER_SCROLL_NEVER
        settings.javaScriptEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.domStorageEnabled = false
        settings.setGeolocationEnabled(false)
        settings.javaScriptCanOpenWindowsAutomatically = false
        settings.setSupportMultipleWindows(false)
        settings.setSupportZoom(false)
        addJavascriptInterface(AnswerBridge(this@AnswerPage), "WispAndroid")
        webViewClient = object : WebViewClient() {
            // Only the app's own files are loaded: anything else is refused before it goes out.
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse =
                loader.shouldInterceptRequest(request.url) ?: WebResourceResponse("text/plain", "utf-8", 403, "Refused", emptyMap(), ByteArrayInputStream(ByteArray(0)))

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                if (request.url.host != WebViewAssetLoader.DEFAULT_DOMAIN) onLink(request.url.toString())
                return request.url.host != WebViewAssetLoader.DEFAULT_DOMAIN || request.url.path != PAGE_PATH
            }
        }
        loadUrl("https://${WebViewAssetLoader.DEFAULT_DOMAIN}$PAGE_PATH")
    }

    fun show(markdown: String, coming: Boolean, dark: Boolean, scale: Float, note: String) {
        view.settings.textZoom = (scale * 100).toInt()
        val wanted = listOf(markdown, coming, dark, note)
        if (!ready) { waiting = wanted; return }
        if (wanted == shown) return
        shown = wanted
        val script = "document.documentElement.className = '${if (dark) "wisp-dark" else "wisp-light"}';" +
            "wispRender(${JsonPrimitive(markdown)}, ${JsonPrimitive(note)}, $coming)"
        view.evaluateJavascript(script, null)
    }

    internal fun loaded() {
        ready = true
        waiting?.let { w -> waiting = null; show(w[0] as String, w[1] as Boolean, w[2] as Boolean, view.settings.textZoom / 100f, w[3] as String) }
    }

    internal fun heightChanged(value: Float) {
        if (kotlin.math.abs(value - lastHeight) < 0.5f) return
        lastHeight = value
        onHeight(maxOf(value, 1f))
    }

    internal fun linked(address: String) = onLink(address)

    /**
     * The assets, with the shared page given the Android bridge and stylesheet as it is served (so the shared file is
     * not forked): `bridge.js` before `answer.js`, `answer-android.css` after `answer.css`.
     */
    private class Assets(private val context: Context) : WebViewAssetLoader.PathHandler {
        private val plain = WebViewAssetLoader.AssetsPathHandler(context)

        override fun handle(path: String): WebResourceResponse? {
            if (path != "web/answer.html") return plain.handle(path)
            val html = context.assets.open(path).use { it.readBytes().toString(Charsets.UTF_8) }
                .replace("<script src=\"answer.js\"></script>", "<script src=\"../android/bridge.js\"></script>\n<script src=\"answer.js\"></script>")
                .replace("<link rel=\"stylesheet\" href=\"answer.css\">", "<link rel=\"stylesheet\" href=\"answer.css\">\n<link rel=\"stylesheet\" href=\"../android/answer-android.css\">")
            return WebResourceResponse("text/html", "utf-8", ByteArrayInputStream(html.toByteArray()))
        }
    }

    companion object {
        const val PAGE_PATH = "/assets/web/answer.html"
    }
}
