package com.wisp.study.android.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.RectF
import android.graphics.pdf.PdfRenderer
import android.os.Build
import android.os.ParcelFileDescriptor
import androidx.annotation.RequiresApi
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.at
import com.wisp.study.remote.jsonOf
import com.wisp.study.remote.list
import com.wisp.study.remote.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File

/** Where the PDF screen is: asking which file, taking it in parts, open, or why not. */
sealed class Fetch {
    data object Starting : Fetch()
    data class Taking(val held: Long, val total: Long) : Fetch()
    data class Ready(val file: File) : Fetch()
    data class Failed(val error: PeerError) : Fetch()
}

/** A paper's PDF: fetched in parts with progress, kept in the cache, opened at a page with a citation's quotation found on it. */
@Composable
fun PdfScreen(s: Screen, target: PdfTarget) {
    val fetch = s.keep("fetch") { Held<Fetch>(Fetch.Starting) }
    val retry = s.keep("retry") { Held(0) }
    val current = s.keep("page") { Held(0) }
    val count = s.keep("count") { Held(0) }
    val noPdf = stringResource(R.string.no_pdf)
    LaunchedEffect(retry.value) {
        if (fetch.value is Fetch.Ready) return@LaunchedEffect
        fetch.value = Fetch.Starting
        fetch.value = try {
            var file = target.file
            if (file.isEmpty()) {
                // A citation without a file: the paper's first PDF.
                val record = s.peer.call("get_paper", jsonOf("library" to target.library, "id" to target.paper)).json
                file = record.at("files").list.firstOrNull { it.at("format").text == "pdf" }?.at("id")?.text ?: throw PeerError(PeerError.Code.NOT_FOUND, noPdf)
            }
            fetch.value = Fetch.Taking(0, 0)
            Fetch.Ready(s.state.cache.fetch(file, target.library, target.paper, s.peer) { held, total -> fetch.value = Fetch.Taking(held, total) })
        } catch (e: PeerError) {
            Fetch.Failed(e)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Fetch.Failed(PeerError(PeerError.Code.FAILED, e.message))
        }
    }

    Column(Modifier.fillMaxSize()) {
        val title = if (count.value > 0) stringResource(R.string.page_of, current.value, count.value) else "PDF"
        Bar(title, subtitle = target.title.ifEmpty { null }, onBack = s.back)
        when (val state = fetch.value) {
            Fetch.Starting -> Loaded(Load.Loading, {}) {}
            is Fetch.Taking -> Column(Modifier.fillMaxSize().padding(32.dp).semantics(mergeDescendants = true) {}, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically)) {
                if (state.total > 0) LinearProgressIndicator(progress = { state.held.toFloat() / state.total }, modifier = Modifier.widthIn(max = 260.dp).fillMaxWidth())
                else LinearProgressIndicator(Modifier.widthIn(max = 260.dp).fillMaxWidth())
                if (state.total > 0) Text("${shownBytes(state.held)} / ${shownBytes(state.total)}", style = MaterialTheme.typography.bodySmall, color = wisp.muted)
                Text(stringResource(R.string.taking_pdf), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
            }
            is Fetch.Ready -> PdfPages(s, state.file, target, current, count)
            is Fetch.Failed -> Failed(state.error) { retry.value++ }
        }
    }
}

/** A PDF opened with the system's renderer: one page at a time is drawn, on a thread of its own. */
private class Document(file: File) : AutoCloseable {
    private val descriptor = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    private val renderer = PdfRenderer(descriptor)
    private val lock = Mutex()
    val count = renderer.pageCount
    /** Page sizes in points, read once. */
    val sizes: List<Size> = (0 until count).map { i -> renderer.openPage(i).use { Size(it.width.toFloat(), it.height.toFloat()) } }
    var closed = false; private set

    suspend fun draw(index: Int, width: Int): Bitmap? = lock.withLock {
        if (closed) return null
        withContext(Dispatchers.IO) {
            renderer.openPage(index).use { page ->
                val height = (width * page.height.toFloat() / page.width).toInt().coerceAtLeast(1)
                val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
                bitmap.eraseColor(android.graphics.Color.WHITE)
                page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                bitmap
            }
        }
    }

    /** Where a quotation is on a page, in the page's points; Android 15 and later only. */
    @RequiresApi(Build.VERSION_CODES.VANILLA_ICE_CREAM)
    suspend fun find(index: Int, quote: String): List<RectF> = lock.withLock {
        if (closed) return emptyList()
        withContext(Dispatchers.IO) {
            renderer.openPage(index).use { page ->
                // The whole quotation, else the longest beginning of it that is there (as the iPhone's reader does).
                val words = quote.split(Regex("\\s+")).filter { it.isNotEmpty() }
                var length = words.size
                while (length >= minOf(4, words.size) && length > 0) {
                    val found = page.searchText(words.take(length).joinToString(" "))
                    if (found.isNotEmpty()) return@withContext found.first().bounds
                    length -= if (length > 12) 3 else 1
                }
                emptyList()
            }
        }
    }

    /** Closed once the page being drawn, if any, is done; off the main thread, which it may not wait on. */
    override fun close() {
        if (closed) return
        closed = true
        Thread {
            runBlocking {
                lock.withLock {
                    runCatching { renderer.close() }
                    runCatching { descriptor.close() }
                }
            }
        }.start()
    }
}

/** What became of a citation's quotation: found at these marks, not on its page, or not to be looked for on this phone. */
private sealed class Quote {
    data object Looking : Quote()
    data class Found(val page: Int, val marks: List<RectF>) : Quote()
    data object NotFound : Quote()
    data object CannotLook : Quote()
}

@Composable
private fun PdfPages(s: Screen, file: File, target: PdfTarget, current: Held<Int>, count: Held<Int>) {
    val document = remember(file) { runCatching { Document(file) }.getOrNull() }
    DisposableEffect(document) { onDispose { document?.close() } }
    if (document == null) {
        Failed(PeerError(PeerError.Code.BROKEN), null)
        return
    }
    val list = s.keep("list") { LazyListState(firstVisibleItemIndex = (target.page - 1).coerceIn(0, maxOf(document.count - 1, 0))) }
    val quote by produceState<Quote?>(null, document) {
        if (target.quote.isBlank() || target.page <= 0) return@produceState
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) { value = Quote.CannotLook; return@produceState }
        value = Quote.Looking
        val page = (target.page - 1).coerceIn(0, document.count - 1)
        // The cited page first, then its neighbours: a page number may be off by one.
        for (index in listOf(page, page + 1, page - 1).filter { it in 0 until document.count }) {
            val marks = document.find(index, target.quote)
            if (marks.isNotEmpty()) { value = Quote.Found(index, marks); return@produceState }
        }
        value = Quote.NotFound
    }
    LaunchedEffect(quote) {
        val found = quote as? Quote.Found ?: return@LaunchedEffect
        if (found.page != list.firstVisibleItemIndex) list.scrollToItem(found.page)
    }
    // The page shown is the one across the middle of the view: at the end of a document the last page cannot reach the top.
    val visible by remember {
        derivedStateOf {
            val info = list.layoutInfo
            val middle = (info.viewportStartOffset + info.viewportEndOffset) / 2
            (info.visibleItemsInfo.firstOrNull { it.offset <= middle && it.offset + it.size > middle } ?: info.visibleItemsInfo.firstOrNull())?.index?.plus(1) ?: 1
        }
    }
    LaunchedEffect(visible, document) { current.value = visible; count.value = document.count }

    var zoom by remember { mutableFloatStateOf(1f) }
    var shift by remember { mutableStateOf(Offset.Zero) }
    BoxWithConstraints(Modifier.fillMaxSize().background(wisp.bubble).testTag("pdf")) {
        val width = constraints.maxWidth
        LazyColumn(
            Modifier.fillMaxSize()
                .pointerInput(Unit) {
                    detectTransformGestures { _, pan, gesture, _ ->
                        zoom = (zoom * gesture).coerceIn(1f, 4f)
                        val reach = width * (zoom - 1) / 2
                        shift = if (zoom == 1f) Offset.Zero else Offset((shift.x + pan.x).coerceIn(-reach, reach), 0f)
                    }
                }
                .pointerInput(Unit) { detectTapGestures(onDoubleTap = { zoom = if (zoom > 1f) 1f else 2f; if (zoom == 1f) shift = Offset.Zero }) }
                .graphicsLayer { scaleX = zoom; scaleY = zoom; translationX = shift.x },
            state = list, contentPadding = PaddingValues(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            items(document.count) { index ->
                val size = document.sizes[index]
                val marks = (quote as? Quote.Found)?.takeIf { it.page == index }?.marks.orEmpty()
                PageImage(document, index, size, width, marks)
            }
        }
        when (quote) {
            Quote.NotFound -> Toast(stringResource(R.string.quote_not_found), Modifier.align(Alignment.BottomCenter))
            Quote.CannotLook -> QuoteNote(target, Modifier.align(Alignment.BottomCenter))
            else -> {}
        }
    }
}

@Composable
private fun PageImage(document: Document, index: Int, size: Size, width: Int, marks: List<RectF>) {
    val label = stringResource(R.string.page_n, index + 1)
    val bitmap by produceState<Bitmap?>(null, document, index, width) {
        // Drawn at twice the screen's width at most, so a page read zoomed stays sharp enough.
        value = document.draw(index, (width * 1.5f).toInt().coerceIn(600, 2400))
    }
    Box(Modifier.fillMaxWidth().padding(horizontal = 8.dp).aspectRatio(size.width / size.height).background(Color.White).semantics { contentDescription = label }) {
        bitmap?.let { Image(it.asImageBitmap(), contentDescription = null, modifier = Modifier.fillMaxSize()) }
        if (marks.isNotEmpty()) Canvas(Modifier.fillMaxSize()) {
            val scale = this.size.width / size.width
            for (mark in marks) drawRect(
                Color(0x73FFD60A), topLeft = Offset(mark.left * scale, mark.top * scale),
                size = Size((mark.right - mark.left) * scale, (mark.bottom - mark.top) * scale),
            )
        }
    }
}

/** A sentence that shows for a few seconds over the page. */
@Composable
private fun Toast(text: String, modifier: Modifier) {
    var shown by remember { mutableStateOf(true) }
    LaunchedEffect(Unit) { delay(4000); shown = false }
    if (shown) Text(
        text, style = MaterialTheme.typography.bodySmall,
        modifier = modifier.padding(24.dp).background(wisp.sheet, RoundedCornerShape(50)).padding(horizontal = 14.dp, vertical = 8.dp),
    )
}

/** On a phone before Android 15 the reader cannot look for words in a PDF: it says so, with the quotation to find by eye. */
@Composable
private fun QuoteNote(target: PdfTarget, modifier: Modifier) {
    var shown by remember { mutableStateOf(true) }
    if (!shown) return
    Column(
        modifier.padding(12.dp).fillMaxWidth().background(wisp.sheet, RoundedCornerShape(14.dp)).pointerInput(Unit) { detectTapGestures { shown = false } }
            .padding(14.dp).testTag("quote-note"),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(stringResource(R.string.quote_cannot_look, target.page), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Text("“${target.quote}”", style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
        }
    }
}

/** A figure of the 图片库, as `view_figure` gives it: the picture with its label and legend. */
@Composable
fun FigureScreen(s: Screen, route: Route.Figure) {
    val load = s.keep("load") { Held<Load<Pair<Bitmap?, kotlinx.serialization.json.JsonElement>>>(Load.Loading) }
    val retry = s.keep("retry") { Held(0) }
    LaunchedEffect(retry.value) {
        if (retry.value == 0 && load.value is Load.Loaded) return@LaunchedEffect
        load.value = Load.Loading
        load {
            val answer = s.peer.call("view_figure", jsonOf("library" to route.library, "figure" to route.figure))
            val picture = answer.image?.let { withContext(Dispatchers.Default) { BitmapFactory.decodeByteArray(it, 0, it.size) } }
            picture to answer.json
        }?.let { load.value = it }
    }
    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(R.string.figure), onBack = s.back)
        Loaded(load.value, retry = { retry.value++ }) { (picture, json) ->
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                picture?.let { Image(it.asImageBitmap(), contentDescription = json.at("label").text, modifier = Modifier.fillMaxWidth().aspectRatio(it.width.toFloat() / it.height)) }
                Text(json.at("label").text, style = MaterialTheme.typography.titleMedium)
                Text(json.at("legend").text, style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
            }
        }
    }
}
