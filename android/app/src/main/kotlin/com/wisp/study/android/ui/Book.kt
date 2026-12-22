package com.wisp.study.android.ui

import android.annotation.SuppressLint
import android.content.Context
import android.content.MutableContextWrapper
import android.graphics.Rect
import android.os.Handler
import android.os.Looper
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.View
import android.view.ViewGroup
import android.webkit.JavascriptInterface
import android.webkit.RenderProcessGoneDetail
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Chat
import androidx.compose.material.icons.automirrored.outlined.FormatListBulleted
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.TextDecrease
import androidx.compose.material.icons.outlined.TextIncrease
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.webkit.WebViewAssetLoader
import com.wisp.study.android.Quoting
import com.wisp.study.android.R
import com.wisp.study.remote.Book
import com.wisp.study.remote.EpubFile
import com.wisp.study.remote.OutlineEntry
import com.wisp.study.remote.PageTint
import com.wisp.study.remote.Passage
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.at
import com.wisp.study.remote.bool
import com.wisp.study.remote.double
import com.wisp.study.remote.encoded
import com.wisp.study.remote.int
import com.wisp.study.remote.jsonOf
import com.wisp.study.remote.parseJson
import com.wisp.study.remote.str
import com.wisp.study.remote.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive
import java.io.ByteArrayInputStream
import java.io.File

// A paper's EPUB (docs/dev/mobile.md, "The EPUB reader"): the computer reads the book into pieces and pages
// (`read_book`), so a citation's page is the same here as at the desk, and the page shared with the iPhone
// (`ios/WispStudy/Web/book.html`) draws them; the pictures are read out of the file, kept on the phone as a PDF is.

/**
 * A book open on the stack: its page and where it is read. The web view is kept here and not by what shows it, so that
 * a phone turned, folded or opened, or a column put away, does not draw the book anew.
 */
class BookReader {
    /** The page the book is drawn in; null before it is first shown and once the system ended its process. */
    var web: BookPage? = null
    /** One more each time the system ended the page's process: it is made anew, at the place read. */
    var made by mutableIntStateOf(0)
    var drawn by mutableStateOf(false)
    var tint by mutableStateOf(PageTint.OFF)
    /** The size of the words, 1 the system's own. */
    var size by mutableFloatStateOf(1f)
    var settingsRead = false
    /** The place read, as the page told it: a piece (from 0) and how far through it the top of the view stands. */
    var piece by mutableIntStateOf(0)
    var through = 0.0
    /** The page (from 1) of [piece]; 0 until the page told it. */
    var page by mutableIntStateOf(0)
    var menuShown by mutableStateOf(false)
    var contentsShown by mutableStateOf(false)
    var searching by mutableStateOf(false)
    var query by mutableStateOf("")
    /** The query [found] is of, and which match of how many is shown. */
    var asked by mutableStateOf("")
    var found by mutableStateOf<Pair<Int, Int>?>(null)

    fun end() {
        searching = false
        query = ""
        asked = ""
        found = null
    }

    companion object {
        val SIZES = listOf(0.8f, 0.9f, 1f, 1.15f, 1.3f, 1.5f, 1.75f, 2f)
    }

    /** The next size up (1) or down (-1); null at the end. */
    fun stepped(by: Int): Float? = SIZES.getOrNull(SIZES.indexOfLast { it <= size + 0.001f }.coerceAtLeast(0) + by)
}

/**
 * An EPUB of a paper, read down its whole length: its contents, a search, the size of its words and the page's colour,
 * and a selection quoted to the assistant. A tap at its foot shows the page's number for a moment, as in a PDF.
 */
@Composable
fun BookScreen(s: Screen, target: PdfTarget, fileId: String) {
    val load = s.keep("load") { Held<Load<Book>>(Load.Loading) }
    val retry = s.keep("retry") { Held(0) }
    val reader = s.keep("book-reader") { BookReader() }
    val asking = s.keep("asking") { PdfAsk() }
    val file = s.keep("book-file") { Held<File?>(null) }
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("reading", Context.MODE_PRIVATE) }
    val tooOld = stringResource(R.string.book_computer_too_old)
    if (!reader.settingsRead) {
        reader.tint = PageTint.of(prefs.getString("tint", null))
        reader.size = prefs.getFloat("bookSize", 1f)
        reader.settingsRead = true
    }
    LaunchedEffect(retry.value) {
        if (load.value is Load.Loaded) return@LaunchedEffect
        load.value = Load.Loading
        load {
            val answer = try {
                s.peer.call("read_book", jsonOf("library" to target.library, "paperId" to target.paper, "resourceId" to fileId)).json
            } catch (e: PeerError) {
                // A computer of a build before the tool refuses it by its name, which says nothing to the reader.
                throw if (e.code == PeerError.Code.REFUSED) PeerError(e.code, tooOld) else e
            }
            withContext(Dispatchers.Default) { Book(answer) }.also { if (it.empty) throw PeerError(PeerError.Code.BROKEN) }
        }?.let { load.value = it }
    }
    BoxWithConstraints(Modifier.fillMaxSize()) { val wide = maxWidth >= 480.dp; Column(Modifier.fillMaxSize()) {
        Bar(if (wide) target.title.ifEmpty { "EPUB" } else "EPUB", onBack = s.back, lines = 1) {
            val book = load.value.loaded ?: return@Bar
            if (book.headings.isNotEmpty()) IconButton(onClick = { reader.contentsShown = true }, modifier = Modifier.testTag("book-contents")) {
                Icon(Icons.AutoMirrored.Outlined.FormatListBulleted, contentDescription = stringResource(R.string.pdf_outline))
            }
            IconButton(onClick = { if (reader.searching) reader.end() else reader.searching = true }, modifier = Modifier.testTag("book-find")) {
                Icon(Icons.Outlined.Search, contentDescription = stringResource(R.string.book_find))
            }
            IconButton(onClick = { s.nav.talkOver(s.entry, Route.Assistant(target.library, target.paper, null, target.title)) }, modifier = Modifier.testTag("book-talk")) {
                Icon(Icons.AutoMirrored.Outlined.Chat, contentDescription = stringResource(R.string.ask_paper))
            }
            Box {
                IconButton(onClick = { reader.menuShown = true }, modifier = Modifier.testTag("book-menu")) {
                    Icon(Icons.Outlined.MoreVert, contentDescription = stringResource(R.string.pdf_menu))
                }
                BookMenu(
                    reader, share = file.value?.let { epub -> { shareEpub(s.state, context, epub, target.title) } },
                    resize = { size -> reader.size = size; prefs.edit().putFloat("bookSize", size).apply() },
                ) { tint -> reader.tint = tint; prefs.edit().putString("tint", tint.key).apply() }
            }
        }
        when (val state = load.value) {
            Load.Loading -> Column(Modifier.fillMaxSize().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically)) {
                CircularProgressIndicator(Modifier.size(28.dp), strokeWidth = 2.5.dp)
                Text(stringResource(R.string.taking_book), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
            }
            is Load.Loaded -> BookOpen(s, state.value, fileId, target, reader, asking, file)
            is Load.Failed -> Failed(state.error) { retry.value++ }
        }
    } }
}

@Composable
private fun BookOpen(s: Screen, book: Book, fileId: String, target: PdfTarget, reader: BookReader, asking: PdfAsk, file: Held<File?>) {
    val context = LocalContext.current
    val places = remember { pdfPlaces(context) }
    val follow = rememberFollow(s.nav)
    val look = when { reader.tint == PageTint.SEPIA -> "sepia"; reader.tint == PageTint.DARK || wisp.dark -> "dark"; else -> "light" }
    // The page is told the system's own text size with the reader's.
    val times = reader.size * LocalDensity.current.fontScale
    val back = stringResource(R.string.book_back)
    val notFound = stringResource(R.string.book_quote_not_found)
    val notYet = stringResource(R.string.computer_not_yet)
    val refusal: (Int) -> String = { id -> context.getString(id, s.state.takes?.let { if (id == R.string.quote_too_long) it.quoteChars else if (id == R.string.quote_too_many) it.quotes else it.pictures } ?: 0) }
    val page = remember(reader.made) {
        reader.web ?: BookPage(MutableContextWrapper(context), book.json.encoded().toByteArray()).also { made ->
            if (reader.made == 0) s.entry.closers += { reader.web?.close(); reader.web = null }
            reader.web = made
        }
    }
    // The activity the screen is in now: a window made anew has another.
    SideEffect { (page.view.context as MutableContextWrapper).baseContext = context }
    // The pictures: read out of the file, which comes while the words are there to read.
    LaunchedEffect(page) {
        if (page.pictured) return@LaunchedEffect
        val epub = try { s.state.cache.fetch(fileId, target.library, target.paper, s.peer) { _, _ -> } } catch (e: CancellationException) { throw e } catch (_: Exception) { null }
        file.value = epub
        page.pictures(withContext(Dispatchers.IO) { epub?.let(EpubFile::open) })
    }
    page.heard = { message ->
        when (message.at("kind").text) {
            "ready" -> {
                val left = if (reader.page > 0) reader.piece to reader.through
                else if (target.page > 0) null
                else places.page(target.library, target.paper, fileId, s.peer.isDemo)?.let { it - 1 to 0.0 }
                page.open(jsonOf(
                    "look" to look, "size" to times.toDouble(), "page" to target.page, "quote" to target.quote, "words" to mapOf("back" to back),
                    "at" to left?.let { (piece, through) -> mapOf("piece" to piece, "through" to through) },
                ))
            }
            "open" -> reader.drawn = true
            "place" -> {
                reader.piece = message.at("piece").int ?: 0
                reader.through = message.at("through").double ?: 0.0
                reader.page = message.at("page").int ?: 0
                // The place of a book is the piece (from 1), where a PDF's is its page.
                places.keep(reader.piece + 1, target.library, target.paper, fileId, s.peer.isDemo)
            }
            "cited" -> if (message.at("found").bool == false) asking.say(notFound)
            "link" -> message.at("to").text.let { if (it.startsWith("https://", true) || it.startsWith("http://", true)) follow(it) }
            "failed" -> s.keep("load") { Held<Load<Book>>(Load.Loading) }.value = Load.Failed(PeerError(PeerError.Code.BROKEN))
        }
    }
    page.quoted = {
        page.selected { picked ->
            val text = picked.at("text").text
            if (text.isNotEmpty() && asking.ready(s, notYet)) {
                val from = picked.at("page").int ?: 1
                asking.give(s, target, Quoting.Chip(passage = Passage(text, from, picked.at("last").int ?: from, fileId)), refusal)
            }
        }
    }
    page.gone = { reader.drawn = false; reader.web = null; page.close(); reader.made++ }
    page.finds = { index, count -> reader.found = index to count; reader.asked = reader.query.trim() }
    SideEffect { page.show(look, times) }
    // Searched as it is typed, once the typing pauses.
    LaunchedEffect(reader.query, reader.searching, page, reader.drawn) {
        if (!reader.drawn) return@LaunchedEffect
        val query = reader.query.trim()
        if (!reader.searching || query.isEmpty()) { page.view.clearMatches(); reader.found = null; return@LaunchedEffect }
        delay(350)
        page.view.findAllAsync(query)
    }
    var numbered by remember { mutableIntStateOf(0) }
    LaunchedEffect(numbered) { if (numbered > 0) { delay(2500); numbered = 0 } }
    Column(Modifier.fillMaxSize()) {
        Box(Modifier.weight(1f).fillMaxWidth().background(ground(look)).pointerInput(Unit) {
            // Seen before the page takes it, and left to it: a tap on a link at the foot is still the link's.
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                val up = waitForUpOrCancellation(PointerEventPass.Initial) ?: return@awaitEachGesture
                val still = (up.position - down.position).getDistance() < viewConfiguration.touchSlop
                if (still && down.position.y > size.height * 0.85f && up.uptimeMillis - down.uptimeMillis < viewConfiguration.longPressTimeoutMillis) numbered++
            }
        }) {
            androidx.compose.runtime.key(page) { AndroidView({ page.view.also { (it.parent as? ViewGroup)?.removeView(it) } }, Modifier.fillMaxSize().alpha(if (reader.drawn) 1f else 0f).testTag("book")) }
            if (!reader.drawn) CircularProgressIndicator(Modifier.align(Alignment.Center).size(28.dp), strokeWidth = 2.5.dp)
            Said(asking)
            Column(Modifier.align(Alignment.BottomCenter)) {
                AnimatedVisibility(numbered > 0 && reader.page > 0, enter = fadeIn(), exit = fadeOut()) {
                    Text(
                        stringResource(R.string.page_of, reader.page, book.pages.size), style = MaterialTheme.typography.labelLarge, color = Color.White,
                        modifier = Modifier.padding(16.dp).background(Color(0xCC2B2B2B), RoundedCornerShape(50)).padding(horizontal = 14.dp, vertical = 7.dp).testTag("book-page"),
                    )
                }
            }
        }
        if (reader.searching) FindBar(
            reader.query, { reader.query = it }, stringResource(R.string.book_find), reader.found.takeIf { reader.query.trim() == reader.asked },
            step = { by -> page.view.findNext(by > 0) }, end = reader::end,
        )
    }
    if (reader.contentsShown) OutlineSheet(
        remember(book) { book.headings.map { OutlineEntry(it.title, it.depth, it.page - 1) } }, book.current(reader.piece), close = { reader.contentsShown = false },
    ) { index -> reader.contentsShown = false; page.go(book.headings[index].piece) }
    TooOld(asking)
}

/** The reader's menu: the book shared, the size of its words, the page's colour. */
@Composable
private fun BookMenu(reader: BookReader, share: (() -> Unit)?, resize: (Float) -> Unit, choose: (PageTint) -> Unit) {
    DropdownMenu(expanded = reader.menuShown, onDismissRequest = { reader.menuShown = false }) {
        if (share != null) DropdownMenuItem(text = { Text(stringResource(R.string.share_epub)) }, onClick = { reader.menuShown = false; share() })
        // Touched several times over: the menu stays.
        Row(Modifier.padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(R.string.text_size), style = MaterialTheme.typography.labelMedium, color = wisp.muted, modifier = Modifier.weight(1f).padding(end = 12.dp))
            val smaller = reader.stepped(-1)
            val larger = reader.stepped(1)
            IconButton(onClick = { smaller?.let(resize) }, enabled = smaller != null, modifier = Modifier.testTag("book-smaller")) { Icon(Icons.Outlined.TextDecrease, contentDescription = stringResource(R.string.text_smaller)) }
            IconButton(onClick = { larger?.let(resize) }, enabled = larger != null, modifier = Modifier.testTag("book-larger")) { Icon(Icons.Outlined.TextIncrease, contentDescription = stringResource(R.string.text_larger)) }
        }
        TintItems(reader.tint) { reader.menuShown = false; choose(it) }
    }
}

/** The page's own ground (`book.css`), behind it while it is drawn. */
private fun ground(look: String): Color = when (look) { "sepia" -> Color(0xFFF4ECD8); "dark" -> Color(0xFF1C1B19); else -> Color.White }

/** What the book's page calls: `WispBook.post` with a message as JSON (kept by proguard-rules.pro). */
class BookBridge(private val page: BookPage) {
    private val main = Handler(Looper.getMainLooper())

    @JavascriptInterface fun post(message: String) { main.post { page.told(message) } }
}

/**
 * The page a book is drawn in: it loads the app's own files, the book's words and its pictures, all served here under
 * the asset loader's address, and nothing from anywhere else.
 */
class BookPage(context: MutableContextWrapper, private val text: ByteArray) {
    var heard: (JsonElement) -> Unit = {}
    var quoted: () -> Unit = {}
    /** The system ended the page's process: the view is of no more use. */
    var gone: () -> Unit = {}
    /** A search's match shown (from 0) and how many there are. */
    var finds: (Int, Int) -> Unit = { _, _ -> }
    private var ready = false
    private var closed = false
    private var shown: Pair<String, Float>? = null
    /** The file, once it is here; the pictures asked for before wait for it. */
    private val pictures = CompletableDeferred<EpubFile?>()

    private val loader = WebViewAssetLoader.Builder().addPathHandler("/assets/", WebViewAssetLoader.AssetsPathHandler(context)).build()

    @SuppressLint("SetJavaScriptEnabled")
    val view: WebView = BookWebView(context) { quoted() }.apply {
        // As tall as what is in it, a web view takes `vh` for 0, and a picture kept under the view's height is not seen.
        layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        settings.javaScriptEnabled = true
        settings.allowFileAccess = false
        settings.allowContentAccess = false
        settings.domStorageEnabled = false
        settings.setGeolocationEnabled(false)
        settings.javaScriptCanOpenWindowsAutomatically = false
        settings.setSupportMultipleWindows(false)
        settings.builtInZoomControls = true
        settings.displayZoomControls = false
        // The system's text size is in the size the page is told, so that it changes with the place kept.
        settings.textZoom = 100
        addJavascriptInterface(BookBridge(this@BookPage), "WispBook")
        setFindListener { index, count, _ -> finds(index, count) }
        webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse {
                val path = request.url.path.orEmpty()
                return when {
                    request.url.host != WebViewAssetLoader.DEFAULT_DOMAIN -> null
                    path == "$FOLDER/book-data/text.json" -> served("application/json", text)
                    path.startsWith("$FOLDER/book-data/picture/") -> path.removePrefix("$FOLDER/book-data/picture/").let { name -> picture(name)?.let { served(EpubFile.type(name), it) } }
                    else -> loader.shouldInterceptRequest(request.url)
                } ?: WebResourceResponse("text/plain", "utf-8", 404, "Not found", emptyMap(), ByteArrayInputStream(ByteArray(0)))
            }

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean = request.url.toString() != PAGE

            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                if (!closed) gone()
                return true
            }
        }
        loadUrl(PAGE)
    }

    private fun served(type: String, bytes: ByteArray) = WebResourceResponse(type, if (type == "application/json") "utf-8" else null, 200, "OK", emptyMap(), ByteArrayInputStream(bytes))

    /** A picture out of the file, waited for on the web view's own thread of loading: the words have come before any. */
    private fun picture(name: String): ByteArray? = runBlocking { pictures.await() }?.file(name)

    val pictured: Boolean get() = pictures.isCompleted

    fun pictures(file: EpubFile?) { if (!pictures.complete(file) || closed) file?.close() }

    fun open(options: JsonElement) = run("wispBook.open(${options.encoded()})")

    fun show(look: String, size: Float) {
        view.setBackgroundColor(ground(look).toArgb())
        val before = shown
        shown = look to size
        if (!ready || before == shown) return
        run("wispBook.look('$look')" + if (before?.second != size) "; wispBook.size($size)" else "")
    }

    fun go(piece: Int) = run("wispBook.go($piece)")

    /** The words selected, with the pages they begin and end on; they are selected no more. */
    fun selected(done: (JsonElement?) -> Unit) = view.evaluateJavascript("(() => { const s = JSON.stringify(wispBook.selected()); wispBook.unselect(); return s })()") { answer ->
        // The script gives a JSON text, which comes as a JSON string.
        if (!closed) done(parseJson(parseJson(answer ?: "").str ?: ""))
    }

    private fun run(script: String) { if (!closed) view.evaluateJavascript(script, null) }

    internal fun told(message: String) {
        if (closed) return
        val json = parseJson(message) ?: return
        if (json.at("kind").text == "ready") ready = true
        heard(json)
    }

    @kotlin.OptIn(kotlinx.coroutines.ExperimentalCoroutinesApi::class)
    fun close() {
        closed = true
        // What waits for a picture is let go; a file that came is closed.
        if (!pictures.complete(null)) pictures.getCompleted()?.close()
        view.stopLoading()
        view.destroy()
    }

    private companion object {
        const val FOLDER = "/assets/web"
        const val PAGE = "https://${WebViewAssetLoader.DEFAULT_DOMAIN}$FOLDER/book.html"
    }
}

/** The web view with 引用给助手 first in its selection's menu. */
@SuppressLint("ViewConstructor")
private class BookWebView(context: Context, private val quoted: () -> Unit) : WebView(context) {
    override fun startActionMode(callback: ActionMode.Callback, type: Int): ActionMode? = super.startActionMode(Quoted(callback), type)

    private inner class Quoted(private val own: ActionMode.Callback) : ActionMode.Callback2() {
        override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean = own.onCreateActionMode(mode, menu).also { add(menu) }

        // The web view fills its menu anew each time the selection changes.
        override fun onPrepareActionMode(mode: ActionMode, menu: Menu): Boolean = own.onPrepareActionMode(mode, menu).also { add(menu) }

        private fun add(menu: Menu) {
            if (menu.findItem(R.id.quote_to_assistant) == null) menu.add(Menu.NONE, R.id.quote_to_assistant, Menu.FIRST - 1, R.string.quote_to_assistant).setShowAsAction(MenuItem.SHOW_AS_ACTION_ALWAYS)
        }

        override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
            if (item.itemId != R.id.quote_to_assistant) return own.onActionItemClicked(mode, item)
            // The selection is read before the menu, which goes with it, is closed.
            quoted()
            return true
        }

        override fun onDestroyActionMode(mode: ActionMode) = own.onDestroyActionMode(mode)

        override fun onGetContentRect(mode: ActionMode, view: View, outRect: Rect) {
            if (own is ActionMode.Callback2) own.onGetContentRect(mode, view, outRect) else super.onGetContentRect(mode, view, outRect)
        }
    }
}
