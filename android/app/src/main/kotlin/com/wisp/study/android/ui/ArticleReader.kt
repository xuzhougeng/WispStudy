package com.wisp.study.android.ui

import android.annotation.SuppressLint
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import com.wisp.study.android.R
import com.wisp.study.remote.ArticleRead
import com.wisp.study.remote.WeChat
import com.wisp.study.remote.parseJson
import com.wisp.study.remote.str
import kotlinx.coroutines.delay

/**
 * A 公众号 article read where a browser is: the app's own web view, with the system's own user agent, on show while it
 * loads (docs/dev/mobile.md, "Reading an article on the phone"). Once the page has its article, a script run in it
 * reads the title, the 公众号, the date, the text and the links, and [read] is given them. A check (「环境异常」,
 * 「完成验证」) or a page with no article stays on show for the person to pass; nothing is filled in for them. [failed]
 * is told when the page could not be loaded at all (no network).
 */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun ArticleReader(url: String, height: Dp = 360.dp, read: (ArticleRead) -> Unit, failed: (String) -> Unit) {
    val context = LocalContext.current
    val onRead by rememberUpdatedState(read)
    val onFailed by rememberUpdatedState(failed)
    var check by remember { mutableStateOf(false) }
    var done by remember { mutableStateOf(false) }
    val view = remember(url) {
        WebView(context).apply {
            settings.javaScriptEnabled = true
            settings.domStorageEnabled = true
            webViewClient = object : WebViewClient() {
                // The page and the checks it leads to stay here; a link to another app (weixin://) is not followed.
                override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean = request.url.scheme !in setOf("http", "https")

                override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                    if (request.isForMainFrame && !done) { done = true; onFailed(error.description?.toString() ?: "") }
                }
            }
            loadUrl(url)
        }
    }
    DisposableEffect(view) { onDispose { view.stopLoading(); view.destroy() } }
    // Read again and again while it is on show: the article's text is put in by the page's own scripts after it
    // loaded, and a check passed by the person loads the article in its place.
    LaunchedEffect(view) {
        while (!done) {
            delay(1_200)
            if (view.progress < 100) continue
            view.evaluateJavascript(WeChat.SCRIPT) { result ->
                if (done) return@evaluateJavascript
                // The script gives a JSON text, which comes as a JSON string.
                val page = parseJson(parseJson(result ?: "").str ?: "")
                if (WeChat.isCheck(page)) { check = true; return@evaluateJavascript }
                ArticleRead.of(page)?.let { done = true; onRead(it) }
            }
        }
    }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (!check) { CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp); Spacer(Modifier.size(10.dp)) }
            Text(stringResource(if (check) R.string.article_check else R.string.article_opening), style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
        }
        AndroidView({ view }, Modifier.fillMaxWidth().height(height).clip(RoundedCornerShape(12.dp)).border(0.5.dp, wisp.line, RoundedCornerShape(12.dp)).testTag("article-reader"))
    }
}
