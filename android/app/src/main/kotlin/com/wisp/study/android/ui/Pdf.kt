package com.wisp.study.android.ui

import android.app.ActivityOptions
import android.app.RemoteAction
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.ResolveInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.graphics.Point
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.pdf.PdfRenderer
import android.graphics.pdf.models.selection.SelectionBoundary
import android.os.Build
import android.os.ParcelFileDescriptor
import android.view.ActionMode
import android.view.Menu
import android.view.MenuItem
import android.view.View
import android.view.textclassifier.TextClassification
import android.view.textclassifier.TextClassificationManager
import androidx.annotation.RequiresApi
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.FormatListBulleted
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.KeyboardArrowUp
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.RadioButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect as Bounds
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import com.wisp.study.remote.Box as PageBox
import com.wisp.study.remote.Finds
import com.wisp.study.remote.LayoutFigure
import com.wisp.study.remote.LayoutPiece
import com.wisp.study.remote.LayoutTap
import com.wisp.study.remote.PageTint
import com.wisp.study.remote.PdfLayout
import com.wisp.study.remote.Reference
import com.wisp.study.remote.OutlineEntry
import com.wisp.study.remote.PdfOutline
import com.wisp.study.remote.PdfPlaces
import com.wisp.study.remote.PdfTranslation
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.at
import com.wisp.study.remote.isEpub
import com.wisp.study.remote.jsonOf
import com.wisp.study.remote.mainFile
import com.wisp.study.remote.text
import com.wisp.study.remote.wordSpan
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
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

/** Whether this phone's PDF renderer can search a page's text and select it (Android 15 and later). */
private val readsText = Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM

/**
 * A paper's PDF: fetched in parts with progress, kept in the cache, opened at a page with a citation's quotation found
 * on it, else at the page it was left at. Its bar shows the outline and searches the PDF; a long press selects text
 * to copy, share or hand to the system's own text actions (its translation among them).
 */
@Composable
fun PdfScreen(s: Screen, target: PdfTarget) {
    /** The file when it is an EPUB, which is read in a screen of its own. */
    val book = s.keep("epub") { Held(if (target.epub) target.file else "") }
    if (book.value.isNotEmpty()) { BookScreen(s, target, book.value); return }
    val fetch = s.keep("fetch") { Held<Fetch>(Fetch.Starting) }
    val retry = s.keep("retry") { Held(0) }
    val current = s.keep("page") { Held(0) }
    val count = s.keep("count") { Held(0) }
    /** The file shown: a citation without one is given the paper's main text. */
    val file = s.keep("file") { Held(target.file) }
    val reader = s.keep("reader") { PdfReader() }
    val asking = s.keep("asking") { PdfAsk() }
    val noPdf = stringResource(R.string.no_pdf)
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("reading", Context.MODE_PRIVATE) }
    LaunchedEffect(Unit) {
        if (!reader.tintRead) {
            reader.tint = PageTint.of(prefs.getString("tint", null))
            reader.spread = prefs.getInt("spread", Spread.BY_SCREEN)
            reader.tintRead = true
        }
    }
    LaunchedEffect(retry.value) {
        if (fetch.value is Fetch.Ready) return@LaunchedEffect
        fetch.value = Fetch.Starting
        fetch.value = try {
            if (file.value.isEmpty()) {
                // A citation without a file: the paper's main text.
                val record = s.peer.call("get_paper", jsonOf("library" to target.library, "paperId" to target.paper)).json
                val main = mainFile(record) ?: throw PeerError(PeerError.Code.NOT_FOUND, noPdf)
                if (main.isEpub) { book.value = main.at("id").text; return@LaunchedEffect }
                file.value = main.at("id").text
            }
            fetch.value = Fetch.Taking(0, 0)
            Fetch.Ready(s.state.cache.fetch(file.value, target.library, target.paper, s.peer) { held, total -> fetch.value = Fetch.Taking(held, total) })
        } catch (e: PeerError) {
            Fetch.Failed(e)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Fetch.Failed(PeerError(PeerError.Code.FAILED, e.message))
        }
    }

    BoxWithConstraints(Modifier.fillMaxSize()) { val wide = maxWidth >= 480.dp; Column(Modifier.fillMaxSize()) {
        // A phone's width leaves the title two letters beside the tools: it is said where there is room for it.
        Bar(if (wide) target.title.ifEmpty { "PDF" } else "PDF", onBack = s.back, lines = 1) {
            if (fetch.value is Fetch.Ready) {
                if (reader.outline.isNotEmpty()) IconButton(onClick = { reader.outlineShown = true }, modifier = Modifier.testTag("pdf-outline")) {
                    Icon(Icons.AutoMirrored.Outlined.FormatListBulleted, contentDescription = stringResource(R.string.pdf_outline))
                }
                // Before Android 15 the renderer cannot look for words: no button that could only fail.
                if (readsText) IconButton(onClick = { if (reader.searching) reader.end() else { reader.leave(); reader.searching = true } }, modifier = Modifier.testTag("pdf-find")) {
                    Icon(Icons.Outlined.Search, contentDescription = stringResource(R.string.pdf_find))
                }
                AskButtons(s, asking)
                Box {
                    IconButton(onClick = { reader.menuShown = true }, modifier = Modifier.testTag("pdf-menu")) {
                        Icon(Icons.Outlined.MoreVert, contentDescription = stringResource(R.string.pdf_menu))
                    }
                    ReaderMenu(reader, share = {
                        (fetch.value as? Fetch.Ready)?.let { sharePdf(s.state, context, it.file, target.title) }
                    }, spread = { on -> reader.spread = if (on) Spread.ON else Spread.OFF; prefs.edit().putInt("spread", reader.spread).apply() }) { tint ->
                        reader.tint = tint; prefs.edit().putString("tint", tint.key).apply()
                    }
                }
            }
        }
        when (val state = fetch.value) {
            Fetch.Starting -> Loaded(Load.Loading, {}) {}
            is Fetch.Taking -> Column(Modifier.fillMaxSize().padding(32.dp).semantics(mergeDescendants = true) {}, horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically)) {
                if (state.total > 0) LinearProgressIndicator(progress = { state.held.toFloat() / state.total }, modifier = Modifier.widthIn(max = 260.dp).fillMaxWidth())
                else LinearProgressIndicator(Modifier.widthIn(max = 260.dp).fillMaxWidth())
                if (state.total > 0) Text("${shownBytes(state.held)} / ${shownBytes(state.total)}", style = MaterialTheme.typography.bodySmall, color = wisp.muted)
                Text(stringResource(R.string.taking_pdf), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
            }
            is Fetch.Ready -> PdfPages(s, state.file, file.value, target, reader, asking, current, count)
            is Fetch.Failed -> Failed(state.error) { retry.value++ }
        }
    } }
}

/** A match of a search: its page (from 0) and where on it, in the page's points. */
class Match(val page: Int, val marks: List<RectF>)

/** Text selected on a page: from and to where the finger went (in the page's points), the text and where it stands. */
class Picked(val page: Int, val start: Offset, val stop: Offset, val text: String, val marks: List<RectF>, val done: Boolean = false)

/** What the bar, the search and a long press do to the PDF on show; kept while the screen is on the stack. */
class PdfReader {
    var outline by mutableStateOf<List<OutlineEntry>>(emptyList())
    var outlineRead = false
    var outlineShown by mutableStateOf(false)
    var searching by mutableStateOf(false)
    var query by mutableStateOf("")
    /** The query [matches] are of. */
    var found by mutableStateOf<String?>(null)
    var matches by mutableStateOf<List<Match>>(emptyList())
    var finds by mutableStateOf(Finds())
    /** Each step to a match is a new one, so the view goes to it even when it is the match it went to before. */
    var shown by mutableIntStateOf(0)
    var selection by mutableStateOf<Picked?>(null)
    var tint by mutableStateOf(PageTint.OFF)
    var tintRead = false
    var menuShown by mutableStateOf(false)
    /** What the computer read of the PDF's pages; null from a computer that sends none, and then nothing of it is offered. */
    var layout by mutableStateOf<PdfLayout?>(null)
    var layoutAsked = false
    /** Column-follow, from a piece and a distance into it in pixels; null while the pages are shown. */
    var following by mutableStateOf<Follow?>(null)
    /** Column-follow asked to go back to the pages at a page (from 0) and a point of it. */
    var back by mutableStateOf<Pair<Int, Offset>?>(null)
    /** A citation's number or a figure's name tapped: its card. */
    var tapped by mutableStateOf<LayoutTap?>(null)
    /** 并排下一页 as the person chose it ([Spread.BY_SCREEN], [Spread.OFF], [Spread.ON]), kept in the preferences. */
    var spread by mutableIntStateOf(Spread.BY_SCREEN)
    /** The pages have room to stand side by side: the menu offers it. */
    var roomy by mutableStateOf(false)
    /** The window has a fold the pages keep clear of: side by side is on by itself. */
    var folds by mutableStateOf(false)
    /** How many pages stand side by side now. */
    var across by mutableIntStateOf(1)
    /** The place kept while the pages are set anew ([Standing]). */
    val standing = Standing()
    /** The page (from 0) being read, where 按栏阅读 from the menu begins. */
    var top = 0
    /** The piece column-follow is at, kept for going back to the pages from the menu. */
    var piece = 0

    /** Column-follow left for the pages, at the piece it was at. */
    fun leave() {
        if (following == null) return
        val piece = layout?.reading?.getOrNull(piece)
        following = null
        if (piece != null) back = piece.page to Offset(piece.box.left, piece.box.top)
    }

    fun step(by: Int) {
        if (found != query.trim()) return
        finds = finds.step(by)
        shown++
    }

    /** The search closed: its marks go. */
    fun end() {
        searching = false
        query = ""
        found = null
        matches = emptyList()
        finds = Finds()
    }
}

/** Column-follow from a piece of [PdfLayout.reading], [offset] pixels into it at the top of the view. */
data class Follow(val index: Int, val offset: Int)

/** The reader's menu: the pages' tint, and column-follow when the paper has columns. */
@Composable
private fun ReaderMenu(reader: PdfReader, share: () -> Unit, spread: (Boolean) -> Unit, choose: (PageTint) -> Unit) {
    DropdownMenu(expanded = reader.menuShown, onDismissRequest = { reader.menuShown = false }) {
        DropdownMenuItem(text = { Text(stringResource(R.string.share_pdf)) }, onClick = { reader.menuShown = false; share() })
        TintItems(reader.tint) { choose(it); reader.menuShown = false }
        // 并排下一页, where the pages have the room: the page and the next beside it.
        if (reader.roomy) {
            val on = Spread.on(reader.spread, reader.folds)
            HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
            DropdownMenuItem(
                text = { Text(stringResource(R.string.pdf_spread)) },
                leadingIcon = { androidx.compose.material3.Checkbox(checked = on, onCheckedChange = null) },
                onClick = { reader.menuShown = false; reader.leave(); spread(!on) },
                modifier = Modifier.testTag("pdf-spread"),
            )
        }
        if (reader.layout?.follows == true) {
            HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
            DropdownMenuItem(
                text = { Text(stringResource(if (reader.following == null) R.string.pdf_columns else R.string.pdf_pages)) },
                onClick = {
                    reader.menuShown = false
                    if (reader.following == null) reader.layout?.reading?.indexOfFirst { it.page >= reader.top }?.takeIf { it >= 0 }?.let { reader.following = Follow(it, 0) }
                    else reader.leave()
                },
                modifier = Modifier.testTag("pdf-columns-toggle"),
            )
        }
    }
}

/** The page's colour in a reader's menu. */
@Composable
internal fun TintItems(chosen: PageTint, choose: (PageTint) -> Unit) {
    Text(stringResource(R.string.pdf_tint), style = MaterialTheme.typography.labelMedium, color = wisp.muted, modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp))
    for (tint in PageTint.entries) DropdownMenuItem(
        text = { Text(stringResource(tint.label)) },
        leadingIcon = { RadioButton(selected = chosen == tint, onClick = null) },
        onClick = { choose(tint) },
        modifier = Modifier.testTag("tint-${tint.key}"),
    )
}

private val PageTint.label get() = when (this) { PageTint.OFF -> R.string.tint_off; PageTint.SEPIA -> R.string.tint_sepia; PageTint.DARK -> R.string.tint_dark }

/** What a page's picture is drawn through: sepia multiplied in, or inverted and softened to a dark ground. */
private val PageTint.filter: ColorFilter?
    get() = when (this) {
        PageTint.OFF -> null
        PageTint.SEPIA -> ColorFilter.colorMatrix(ColorMatrix().apply { setToScale(0.957f, 0.925f, 0.847f, 1f) })
        // White to a dark grey, black to a light one, as the iPhone's reader draws it.
        PageTint.DARK -> ColorFilter.colorMatrix(ColorMatrix(floatArrayOf(-0.76f, 0f, 0f, 0f, 224f, 0f, -0.76f, 0f, 0f, 224f, 0f, 0f, -0.76f, 0f, 224f, 0f, 0f, 0f, 1f, 0f)))
    }

/** The ground the pages stand on. */
@Composable
private fun PageTint.ground(): Color = when (this) { PageTint.OFF -> wisp.bubble; PageTint.SEPIA -> Color(0xFFDBD1BD); PageTint.DARK -> Color(0xFF0F0F0F) }

/**
 * A picture of [region] of a page (in its points), tinted; dark, the page's pictures ([naturals]) are drawn again in
 * their own colours over it.
 */
@Composable
private fun TintedPicture(bitmap: Bitmap, region: PageBox, naturals: List<PageBox>, tint: PageTint, modifier: Modifier = Modifier) {
    val image = remember(bitmap) { bitmap.asImageBitmap() }
    Box(modifier) {
        Image(image, contentDescription = null, colorFilter = tint.filter, modifier = Modifier.fillMaxSize())
        val shown = if (tint == PageTint.DARK) naturals.filter { it.overlaps(region) } else emptyList()
        if (shown.isNotEmpty()) Canvas(Modifier.fillMaxSize()) { for (natural in shown) natural(image, region, natural) }
    }
}

/** A part of the picture drawn untinted where [natural] is. */
private fun androidx.compose.ui.graphics.drawscope.DrawScope.natural(image: ImageBitmap, region: PageBox, natural: PageBox) {
    val source = image.width / region.width
    val shown = size.width / region.width
    val left = maxOf(natural.left, region.left) - region.left
    val top = maxOf(natural.top, region.top) - region.top
    val right = minOf(natural.right, region.right) - region.left
    val bottom = minOf(natural.bottom, region.bottom) - region.top
    if (right - left < 1 || bottom - top < 1) return
    drawImage(
        image,
        srcOffset = IntOffset((left * source).toInt(), (top * source).toInt()),
        srcSize = IntSize(((right - left) * source).toInt().coerceAtMost(image.width), ((bottom - top) * source).toInt().coerceAtMost(image.height)),
        dstOffset = IntOffset((left * shown).toInt(), (top * shown).toInt()),
        dstSize = IntSize(((right - left) * shown).toInt(), ((bottom - top) * shown).toInt()),
    )
}

/** A PDF opened with the system's renderer: one page at a time is drawn, searched or read, on a thread of its own. */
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

    /** A part of a page (in its points) drawn [width] pixels wide: a column, a figure. */
    suspend fun drawPiece(index: Int, box: PageBox, width: Int): Bitmap? = lock.withLock {
        if (closed) return null
        withContext(Dispatchers.IO) {
            renderer.openPage(index).use { page ->
                val scale = width / box.width
                val bitmap = Bitmap.createBitmap(width, (box.height * scale).toInt().coerceAtLeast(1), Bitmap.Config.ARGB_8888)
                bitmap.eraseColor(android.graphics.Color.WHITE)
                val matrix = Matrix().apply { setScale(scale, scale); postTranslate(-box.left * scale, -box.top * scale) }
                page.render(bitmap, null, matrix, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                bitmap
            }
        }
    }

    /** A piece of a page (in its points) drawn at [scale] pixels a point, for 框一块问. */
    suspend fun cut(index: Int, left: Float, top: Float, right: Float, bottom: Float, scale: Float): Bitmap? = lock.withLock {
        if (closed) return null
        withContext(Dispatchers.IO) {
            renderer.openPage(index).use { page ->
                val bitmap = Bitmap.createBitmap(((right - left) * scale).toInt().coerceAtLeast(1), ((bottom - top) * scale).toInt().coerceAtLeast(1), Bitmap.Config.ARGB_8888)
                bitmap.eraseColor(android.graphics.Color.WHITE)
                page.render(bitmap, null, android.graphics.Matrix().apply { setScale(scale, scale); postTranslate(-left * scale, -top * scale) }, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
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

    /** Every match of [query] on a page, each where it stands in the page's points. */
    @RequiresApi(Build.VERSION_CODES.VANILLA_ICE_CREAM)
    suspend fun search(index: Int, query: String): List<List<RectF>> = lock.withLock {
        if (closed) return emptyList()
        withContext(Dispatchers.IO) { renderer.openPage(index).use { page -> page.searchText(query).map { it.bounds } } }
    }

    /**
     * The text between two points of a page in whole words (one point: the word there), and where it stands. The
     * renderer selects between points by the character, so each point is made a place in the page's text (the length of
     * what lies before it), widened to words ([wordSpan]) and selected by those places.
     */
    @RequiresApi(Build.VERSION_CODES.VANILLA_ICE_CREAM)
    suspend fun select(index: Int, start: Offset, stop: Offset): Pair<String, List<RectF>>? = lock.withLock {
        if (closed) return null
        withContext(Dispatchers.IO) {
            renderer.openPage(index).use { page ->
                val text = page.textContents.joinToString("") { it.text }
                fun place(at: Offset) = page.selectContent(SelectionBoundary(0), SelectionBoundary(Point(at.x.toInt(), at.y.toInt())))
                    ?.selectedTextContents?.sumOf { it.text.length }?.coerceIn(0, text.length) ?: 0
                val from = place(start)
                val span = wordSpan(text, from, if (stop == start) from else place(stop)) ?: return@use null
                val picked = page.selectContent(SelectionBoundary(span.first), SelectionBoundary(span.last + 1)) ?: return@use null
                val contents = picked.selectedTextContents
                val chosen = contents.joinToString("") { it.text }.trim()
                if (chosen.isEmpty()) null else chosen to contents.flatMap { it.bounds }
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

/** A mark drawn over a page: where, in the page's points, and in what colour. */
private class Mark(val rect: RectF, val color: Color)

private val QuoteColor = Color(0x73FFD60A)
private val MatchColor = Color(0x59FFD60A)
private val CurrentColor = Color(0xB3FF7A00)

/** The pages PDFs (and the places books) were left at, in the app's preferences. */
internal fun pdfPlaces(context: Context): PdfPlaces {
    val prefs = context.getSharedPreferences("reading", Context.MODE_PRIVATE)
    return PdfPlaces({ prefs.getString("places", null) }, { prefs.edit().putString("places", it).apply() })
}

@Composable
private fun PdfPages(s: Screen, file: File, fileId: String, target: PdfTarget, reader: PdfReader, asking: PdfAsk, current: Held<Int>, count: Held<Int>) {
    val context = LocalContext.current
    val document = remember(file) { runCatching { Document(file) }.getOrNull() }
    DisposableEffect(document) { onDispose { document?.close() } }
    if (document == null) {
        Failed(PeerError(PeerError.Code.BROKEN), null)
        return
    }
    val places = remember { pdfPlaces(context) }
    val list = s.keep("list") {
        // A citation opens at its page; anything else where the PDF was left.
        val page = if (target.page > 0) target.page else places.page(target.library, target.paper, fileId, s.peer.isDemo) ?: 1
        LazyListState(firstVisibleItemIndex = (page - 1).coerceIn(0, maxOf(document.count - 1, 0)))
    }
    val scope = rememberCoroutineScope()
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
        val row = found.page / reader.across
        if (row != list.firstVisibleItemIndex) list.scrollToItem(row)
    }
    // The page shown is the one across the middle of the view: at the end of a document the last page cannot reach the top.
    val visible by remember {
        derivedStateOf {
            val info = list.layoutInfo
            val middle = (info.viewportStartOffset + info.viewportEndOffset) / 2
            (info.visibleItemsInfo.firstOrNull { it.offset <= middle && it.offset + it.size > middle } ?: info.visibleItemsInfo.firstOrNull())?.index?.plus(1)
        }
    }
    LaunchedEffect(visible, document, reader.across) {
        count.value = document.count
        // Of pages side by side, the row across the middle and its left page.
        val page = visible?.let { ((it - 1) * reader.across + 1).coerceIn(1, maxOf(document.count, 1)) }
        if (page == null) { if (current.value == 0) current.value = (list.firstVisibleItemIndex * reader.across + 1).coerceIn(1, maxOf(document.count, 1)); return@LaunchedEffect }
        // While the columns are followed, the page read is theirs (`ColumnPages`).
        if (reader.following != null) return@LaunchedEffect
        current.value = page
        reader.top = page - 1
        places.keep(page, target.library, target.paper, fileId, s.peer.isDemo)
    }
    // The layout the computer read of the file. A computer that does not know the tool, or a PDF it cannot read, leaves
    // the reader as it was.
    LaunchedEffect(document) {
        if (reader.layoutAsked) return@LaunchedEffect
        reader.layout = try {
            s.peer.call("read_layout", jsonOf("library" to target.library, "paperId" to target.paper, "resourceId" to fileId)).json.let { PdfLayout.read(it) }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            null
        }
        reader.layoutAsked = true
    }
    LaunchedEffect(document) {
        if (reader.outlineRead) return@LaunchedEffect
        reader.outline = withContext(Dispatchers.IO) { PdfOutline.read(file) }
        reader.outlineRead = true
    }
    // Searched as it is typed, once the typing pauses, through every page.
    LaunchedEffect(reader.query, reader.searching, document) {
        if (!reader.searching || Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) return@LaunchedEffect
        val query = reader.query.trim()
        if (query == reader.found) return@LaunchedEffect
        delay(350)
        val matches = if (query.isEmpty()) emptyList() else (0 until document.count).flatMap { page -> document.search(page, query).map { Match(page, it) } }
        reader.matches = matches
        reader.finds = Finds.from(matches.map { it.page }, current.value - 1)
        reader.found = query
        reader.shown++
    }

    ReadTranslation(s, target, fileId, asking)
    // A box drawn or the translation laid over the pages acts on the pages: column-follow is left for them.
    LaunchedEffect(asking.boxing, asking.facing) { if (asking.boxing || asking.facing) reader.leave() }
    val notYet = stringResource(R.string.computer_not_yet)
    val tooSmall = stringResource(R.string.box_too_small)
    val refusal: (Int) -> String = { id -> context.getString(id, s.state.takes?.let { if (id == R.string.quote_too_long) it.quoteChars else if (id == R.string.quote_too_many) it.quotes else it.pictures } ?: 0) }
    val view = LocalView.current
    val menu = remember(view) { SelectionMenu(view) }
    DisposableEffect(menu) { onDispose { menu.hide() } }
    /** Where each page on screen is laid out, for the selection's menu to stand by it. */
    val laidOut = remember { HashMap<Int, LayoutCoordinates>() }
    // A selection goes when the pages move under it.
    LaunchedEffect(list.isScrollInProgress) { if (list.isScrollInProgress && reader.selection != null) { menu.hide(); reader.selection = null } }
    val picked = reader.selection
    LaunchedEffect(picked?.done, picked?.text) {
        val selection = reader.selection?.takeIf { it.done } ?: run { menu.hide(); return@LaunchedEffect }
        val actions = withContext(Dispatchers.Default) { smartActions(context, selection.text) }
        if (reader.selection !== selection) return@LaunchedEffect
        // 引用给助手: not while the translation stands over the text selected.
        val quote = if (asking.facing) null else { ->
            reader.selection = null
            if (asking.ready(s, notYet)) asking.give(s, target, passageOf(selection.text, selection.page, fileId), refusal)
        }
        menu.show(selection.text, actions, quote, rect = {
            val coordinates = laidOut[selection.page]?.takeIf { it.isAttached } ?: return@show null
            val size = document.sizes[selection.page]
            val scale = coordinates.size.width / size.width
            val left = selection.marks.minOf { it.left } * scale
            val top = selection.marks.minOf { it.top } * scale
            val right = selection.marks.maxOf { it.right } * scale
            val bottom = selection.marks.maxOf { it.bottom } * scale
            val a = coordinates.localToRoot(Offset(left, top))
            val b = coordinates.localToRoot(Offset(right, bottom))
            Rect(a.x.toInt(), a.y.toInt(), b.x.toInt(), b.y.toInt())
        }) { reader.selection = null }
    }
    /** The selection being worked out: a newer place of the finger cancels it. */
    val choosing = remember { arrayOfNulls<Job>(1) }
    fun choose(page: Int, start: Offset, stop: Offset) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) return
        choosing[0]?.cancel()
        choosing[0] = scope.launch {
            val (text, marks) = document.select(page, start, stop) ?: return@launch
            reader.selection = Picked(page, start, stop, text, marks)
        }
    }

    // The page's number: in the page, for a moment, when its foot is touched.
    var numbered by remember { mutableIntStateOf(0) }
    LaunchedEffect(numbered) { if (numbered > 0) { delay(2500); numbered = 0 } }
    var zoom by remember { mutableFloatStateOf(1f) }
    var shift by remember { mutableStateOf(Offset.Zero) }
    val inset = with(LocalDensity.current) { 8.dp.toPx() }
    val density = LocalDensity.current.density
    /** How far a finger reaches beside a citation's number, in dp. */
    val fingerDp = 14f
    Column(Modifier.fillMaxSize()) {
        var bounds by remember { mutableStateOf(Bounds.Zero) }
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth().onGloballyPositioned { bounds = it.boundsInWindow() }.background(reader.tint.ground()).testTag("pdf").pointerInput(Unit) {
            // Seen before the pages take it, and left to them: a tap on a citation there is still the citation's.
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                val up = waitForUpOrCancellation(PointerEventPass.Initial) ?: return@awaitEachGesture
                if (down.position.y > size.height * 0.85f && up.uptimeMillis - down.uptimeMillis < viewConfiguration.longPressTimeoutMillis) numbered++
            }
        }) {
            val width = constraints.maxWidth
            // 并排下一页 (design.md 132): one page to each screen the pane spans, so that none is drawn across a hinge.
            val folds = LocalFolds.current
            val panes = if (s.nav.layered) 1 else when (s.nav.panes) { Panes.ONE -> 1; Panes.TWO -> 2; Panes.THREE -> 3 }
            val screens = if (bounds.width <= 0f) 1 else folds.spanned(bounds.left, bounds.right, view.rootView.width.toFloat(), panes)
            // Half open on a table the pages have a layer wide and low: one across unless the person asks for more.
            val folded = folds.known && !s.nav.layered
            val across = Spread.across(width / density, screens, reader.spread, folded)
            SideEffect { reader.roomy = width / density >= Spread.ROOM; reader.folds = folded; reader.across = across }
            /** How wide a page is drawn, in pixels: the pages of a row share the width, a gap between them. */
            val cell = (width - 2 * inset - (across - 1) * inset) / across
            KeepStand(s.keep("stand") { Held(0f to 1) }, cell, across, list, reader.standing, document.count) { document.sizes[it].width }
            /** Pixels of the screen to a point of page [index]. */
            fun scale(index: Int) = cell / document.sizes[index].width
            /** The row page [index] stands in. */
            fun row(index: Int) = index / across
            // The match shown stands a quarter of the way down the view.
            LaunchedEffect(reader.shown) {
                val match = reader.finds.index?.let { reader.matches.getOrNull(it) } ?: return@LaunchedEffect
                val top = match.marks.minOfOrNull { it.top } ?: 0f
                list.scrollToItem(row(match.page), (top * scale(match.page) - constraints.maxHeight / 4).toInt().coerceAtLeast(0))
            }
            /** A page of the document, with its marks and what a finger does on it. */
            val page: @Composable (Int, Modifier) -> Unit = { index, modifier ->
                    val size = document.sizes[index]
                    val marks = buildList {
                        (quote as? Quote.Found)?.takeIf { it.page == index }?.marks?.forEach { add(Mark(it, QuoteColor)) }
                        reader.matches.forEachIndexed { i, match ->
                            if (match.page == index) match.marks.forEach { add(Mark(it, if (i == reader.finds.index) CurrentColor else MatchColor)) }
                        }
                        reader.selection?.takeIf { it.page == index }?.marks?.forEach { add(Mark(it, wisp.accent.copy(alpha = 0.3f))) }
                    }
                    PageImage(
                        document, index, size, cell.toInt(), modifier, marks, reader.tint, reader.layout?.naturals(index).orEmpty(),
                        tap = { at ->
                            if (reader.selection != null) { menu.hide(); reader.selection = null }
                            else reader.layout?.tap(index, at.x, at.y, fingerDp * density / (scale(index) * zoom))?.let { reader.tapped = it }
                        },
                        double = { at ->
                            val layout = reader.layout
                            val piece = if (layout?.follows == true) layout.pieceAt(index, at.x, at.y) else null
                            if (piece != null) {
                                val box = layout!!.reading[piece].box
                                zoom = 1f; shift = Offset.Zero
                                reader.end()
                                reader.following = Follow(piece, ((at.y - box.top) * (width - 2 * inset) / box.width - constraints.maxHeight / 3).toInt().coerceAtLeast(0))
                            } else {
                                zoom = if (zoom > 1f) 1f else 2f; if (zoom == 1f) shift = Offset.Zero
                            }
                        },
                        select = if (readsText) Selecting(
                            start = { at -> menu.hide(); reader.selection = null; choose(index, at, at) },
                            move = { at -> reader.selection?.takeIf { it.page == index }?.let { choose(index, it.start, at) } },
                            end = { scope.launch { choosing[0]?.join(); reader.selection?.let { reader.selection = Picked(it.page, it.start, it.stop, it.text, it.marks, done = true) } } },
                        ) else null,
                        laidOut = laidOut,
                        facing = asking.facingOn(index),
                    )
            }
            LazyColumn(
                Modifier.fillMaxSize()
                    .pointerInput(Unit) {
                        detectTransformGestures { _, pan, gesture, _ ->
                            zoom = (zoom * gesture).coerceIn(1f, 4f)
                            val reach = width * (zoom - 1) / 2
                            shift = if (zoom == 1f) Offset.Zero else Offset((shift.x + pan.x).coerceIn(-reach, reach), 0f)
                        }
                    }
                    .graphicsLayer { scaleX = zoom; scaleY = zoom; translationX = shift.x },
                state = list, contentPadding = PaddingValues(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                items((document.count + across - 1) / across) { row ->
                    // The page and the next beside it; the last row's empty places keep the pages their width.
                    if (across == 1) page(row, Modifier.fillMaxWidth().padding(horizontal = 8.dp))
                    else Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Top) {
                        for (k in 0 until across) {
                            val index = row * across + k
                            if (index < document.count) page(index, Modifier.weight(1f)) else Spacer(Modifier.weight(1f))
                        }
                    }
                }
            }
            // Back from column-follow: the page and the point it was at, a third of the way down.
            LaunchedEffect(reader.back) {
                val (page, at) = reader.back ?: return@LaunchedEffect
                list.scrollToItem(row(page), (at.y * scale(page) - constraints.maxHeight / 3).toInt().coerceAtLeast(0))
                reader.back = null
            }
            val layout = reader.layout
            val following = reader.following
            if (layout != null && following != null) ColumnPages(document, layout, reader, following, width - 2 * inset.toInt()) { page ->
                current.value = page + 1
                places.keep(page + 1, target.library, target.paper, fileId, s.peer.isDemo)
            }
            when (val tapped = reader.tapped) {
                is LayoutTap.Cited -> CiteCard(tapped.number, tapped.reference, close = { reader.tapped = null }) { paper -> reader.tapped = null; s.open(Route.Paper(target.library, paper, "")) }
                is LayoutTap.Figure -> FigureCard(document, tapped.figure, reader.tint, width, close = { reader.tapped = null }) {
                    reader.tapped = null
                    val (page, box) = tapped.figure.pieces.firstOrNull() ?: return@FigureCard
                    if (reader.following != null) layout?.pieceOf(tapped.figure)?.let { reader.following = Follow(it, 0) }
                    else scope.launch { list.scrollToItem(row(page), (box.top * scale(page) - inset * 2).toInt().coerceAtLeast(0)) }
                }
                null -> {}
            }
            if (reader.outlineShown) OutlineSheet(reader.outline, PdfOutline.current(reader.outline, (visible ?: 1) - 1), close = { reader.outlineShown = false }) { at ->
                val entry = reader.outline[at]
                reader.outlineShown = false
                reader.following = null
                scope.launch {
                    val page = entry.page.coerceIn(0, document.count - 1)
                    // A heading's top is counted up from the page's foot; a line of margin is left above it.
                    val offset = entry.top?.let { ((document.sizes[page].height - it) * scale(page) - inset * 2).toInt().coerceAtLeast(0) } ?: 0
                    list.scrollToItem(row(page), offset)
                }
            }
            if (asking.boxing) BoxOverlay(asking) { box, layer ->
                val (index, points) = pageUnder(box, layer, laidOut) { document.sizes[it].width } ?: return@BoxOverlay
                if (points.width < 12f || points.height < 12f) { asking.say(tooSmall); return@BoxOverlay }
                val held = s.state.quoting.chips(target.library, target.paper).sumOf { it.cut?.bytes?.size ?: 0 }
                val budget = (s.state.takes?.pictureBytes ?: 0) - held
                scope.launch {
                    val bytes = encodeCut({ scale -> document.cut(index, points.left, points.top, points.right, points.bottom, scale) }, maxOf(points.width, points.height), budget)
                    if (bytes == null) asking.say(tooSmall)
                    else asking.give(s, target, com.wisp.study.android.Quoting.Chip(cut = com.wisp.study.remote.Cut("image/jpeg", bytes, index + 1)), refusal)
                }
            }
            Said(asking)
            Column(Modifier.align(Alignment.BottomCenter), horizontalAlignment = Alignment.CenterHorizontally) {
                AnimatedVisibility(numbered > 0 && count.value > 0, enter = fadeIn(), exit = fadeOut()) {
                    // Of pages side by side, the ones of the row read: 「第 3–4 / 4 页」.
                    val last = minOf(current.value + reader.across - 1, count.value)
                    Text(
                        if (reader.following == null && last > current.value) stringResource(R.string.page_span, current.value, last, count.value)
                        else stringResource(R.string.page_of, current.value, count.value), style = MaterialTheme.typography.labelLarge, color = Color.White,
                        // Dark on any tint of the page: the sheet's white has no edge on paper.
                        modifier = Modifier.padding(16.dp).background(Color(0xCC2B2B2B), RoundedCornerShape(50)).padding(horizontal = 14.dp, vertical = 7.dp).testTag("pdf-page"),
                    )
                }
                when (quote) {
                    Quote.NotFound -> Toast(stringResource(R.string.quote_not_found), Modifier)
                    Quote.CannotLook -> QuoteNote(target, Modifier)
                    else -> {}
                }
            }
        }
        if (reader.searching) FindBar(
            reader.query, { reader.query = it }, stringResource(R.string.pdf_find),
            if (reader.found == reader.query.trim()) (reader.finds.index ?: 0) to reader.finds.pages.size else null, step = reader::step, end = reader::end,
        )
    }

}

/**
 * The line being read kept at the top when the pages grow or shrink with their pane (a column put away or brought back,
 * the phone folded): the place in the page is kept in its share of the page, not in pixels. [was] is the width before.
 */
@Composable
private fun KeepPlace(was: Held<Int>, width: Int, list: LazyListState) {
    SideEffect {
        val before = was.value
        if (before == width) return@SideEffect
        was.value = width
        if (before > 0) list.requestScrollToItem(list.firstVisibleItemIndex, (list.firstVisibleItemScrollOffset.toFloat() * width / before).toInt())
    }
}

/**
 * The line being read kept at the top when the pages are set anew: fitted to another width, or more or fewer of them
 * side by side ([Standing]). [was] is how wide a page was drawn and how many stood in a row; [widthOf] a page's width
 * in points. The list is made for one page to a row, so the first time more stand in one its row is found here.
 */
@Composable
private fun KeepStand(was: Held<Pair<Float, Int>>, cell: Float, across: Int, list: LazyListState, standing: Standing, count: Int, widthOf: (Int) -> Float) {
    SideEffect {
        val (cellBefore, acrossBefore) = was.value
        if (cellBefore == cell && acrossBefore == across) return@SideEffect
        was.value = cell to across
        if (count <= 0) return@SideEffect
        val left = (list.firstVisibleItemIndex * acrossBefore).coerceIn(0, count - 1)
        if (cellBefore <= 0f) {
            if (across > 1) list.requestScrollToItem(left / across, 0)
            return@SideEffect
        }
        val now = Stand(left, list.firstVisibleItemScrollOffset * widthOf(left) / cellBefore)
        val to = if (acrossBefore == across) now else standing.turn(now, across)
        list.requestScrollToItem(to.page / across, (to.down * cell / widthOf(to.page)).toInt())
    }
}

/** What a long press on a page does: the word under the finger, then the text up to where it goes, then done. */
private class Selecting(val start: (Offset) -> Unit, val move: (Offset) -> Unit, val end: () -> Unit)

@Composable
private fun PageImage(
    document: Document, index: Int, size: Size, width: Int, modifier: Modifier, marks: List<Mark>, tint: PageTint, naturals: List<PageBox>,
    tap: (Offset) -> Unit, double: (Offset) -> Unit, select: Selecting?, laidOut: HashMap<Int, LayoutCoordinates>,
    facing: List<PdfTranslation.Paragraph> = emptyList(),
) {
    val label = stringResource(R.string.page_n, index + 1)
    val bitmap by produceState<Bitmap?>(null, document, index, width) {
        // Drawn at twice the screen's width at most, so a page read zoomed stays sharp enough.
        value = document.draw(index, (width * 1.5f).toInt().coerceIn(600, 2400))
    }
    DisposableEffect(index) { onDispose { laidOut.remove(index) } }
    var box = modifier.aspectRatio(size.width / size.height).background(if (tint == PageTint.DARK) Color(0xFF1E1E1E) else Color.White)
        .semantics { contentDescription = label }
        .onGloballyPositioned { laidOut[index] = it }
        .pointerInput(index) {
            fun points(at: Offset) = Offset(at.x * size.width / this.size.width, at.y * size.height / this.size.height)
            detectTapGestures(onTap = { tap(points(it)) }, onDoubleTap = { double(points(it)) })
        }
    if (select != null) box = box.pointerInput(index) {
        // The finger's place in the page's points.
        fun points(at: Offset) = Offset(at.x * size.width / this.size.width, at.y * size.height / this.size.height)
        detectDragGesturesAfterLongPress(
            onDragStart = { select.start(points(it)) },
            onDrag = { change, _ -> change.consume(); select.move(points(change.position)) },
            onDragEnd = select.end,
            onDragCancel = select.end,
        )
    }
    Box(box) {
        bitmap?.let { TintedPicture(it, PageBox(0f, 0f, size.width, size.height), naturals, tint, Modifier.fillMaxSize()) }
        if (marks.isNotEmpty()) Canvas(Modifier.fillMaxSize()) {
            val scale = this.size.width / size.width
            for (mark in marks) drawRect(
                mark.color, topLeft = Offset(mark.rect.left * scale, mark.rect.top * scale),
                size = Size((mark.rect.right - mark.rect.left) * scale, (mark.rect.bottom - mark.rect.top) * scale),
            )
        }
        if (facing.isNotEmpty()) FacingText(facing, size.width, bitmap)
    }
}

/**
 * Column-follow: the paper's pieces one under the other, each fitted to the width, so that the end of a column is
 * followed by the next (the right column, then the next page's left) and a figure across the columns is passed whole.
 * A double tap goes back to the pages, at the place tapped; a tap on a citation or a figure's name shows its card.
 */
@Composable
private fun ColumnPages(document: Document, layout: PdfLayout, reader: PdfReader, following: Follow, width: Int, shown: (Int) -> Unit) {
    val columns = remember { LazyListState(following.index, following.offset) }
    LaunchedEffect(following) { columns.scrollToItem(following.index, following.offset) }
    KeepPlace(remember { Held(width) }, width, columns)
    // The page of the piece at the top is the page read: its number is this one's and it is kept for next time.
    LaunchedEffect(columns.firstVisibleItemIndex) {
        val page = layout.reading.getOrNull(columns.firstVisibleItemIndex)?.page ?: return@LaunchedEffect
        reader.piece = columns.firstVisibleItemIndex
        reader.top = page
        shown(page)
    }
    val density = LocalDensity.current.density
    LazyColumn(
        Modifier.fillMaxSize().background(reader.tint.ground()).testTag("pdf-columns"),
        state = columns, contentPadding = PaddingValues(vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        items(layout.reading.size) { at ->
            val piece = layout.reading[at]
            PieceImage(
                document, piece, width, reader.tint, layout.naturals(piece.page),
                tap = { point, scale -> layout.tap(piece.page, point.x, point.y, 14f * density / scale)?.let { reader.tapped = it } },
                double = { point -> reader.following = null; reader.back = piece.page to point },
            )
        }
    }
}

/** A piece of a page drawn [width] pixels wide and tinted; a tap on it is a tap on its page (in its points). */
@Composable
private fun PieceImage(
    document: Document, piece: LayoutPiece, width: Int, tint: PageTint, naturals: List<PageBox>,
    tap: ((Offset, Float) -> Unit)? = null, double: ((Offset) -> Unit)? = null,
) {
    val box = piece.box
    val label = stringResource(R.string.page_n, piece.page + 1)
    val bitmap by produceState<Bitmap?>(null, document, piece, width) { value = document.drawPiece(piece.page, box, width.coerceIn(200, 2400)) }
    var shape = Modifier.fillMaxWidth().padding(horizontal = 8.dp).aspectRatio(box.width / box.height)
        .background(if (tint == PageTint.DARK) Color(0xFF1E1E1E) else Color.White)
        .semantics { contentDescription = label }
    if (tap != null || double != null) shape = shape.pointerInput(piece) {
        fun points(at: Offset) = Offset(box.left + at.x * box.width / size.width, box.top + at.y * box.height / size.height)
        detectTapGestures(onTap = { tap?.invoke(points(it), size.width / box.width) }, onDoubleTap = { double?.invoke(points(it)) })
    }
    Box(shape) { bitmap?.let { TintedPicture(it, box, naturals, tint, Modifier.fillMaxSize()) } }
}

/** A citation's card: the entry of the reference list its number stands under, and the paper when the library has it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CiteCard(number: Int, reference: Reference?, close: () -> Unit, open: (String) -> Unit) {
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(), containerColor = wisp.ground) {
        Column(Modifier.fillMaxWidth().navigationBarsPadding().padding(start = 20.dp, end = 20.dp, bottom = 20.dp).testTag("cite-card"), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(stringResource(R.string.reference_n, number), style = MaterialTheme.typography.titleMedium)
            if (reference == null) {
                Text(stringResource(R.string.reference_unread), style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
            } else {
                Column(Modifier.heightIn(max = 220.dp).verticalScroll(rememberScrollState())) {
                    androidx.compose.foundation.text.selection.SelectionContainer { Text(reference.text, style = MaterialTheme.typography.bodyMedium) }
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    reference.paperId?.let { paper -> Button(onClick = { open(paper) }, modifier = Modifier.testTag("cite-open")) { Text(stringResource(R.string.open)) } }
                    if (reference.doi.isNotEmpty()) Text("doi:${reference.doi}", style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

/** A figure's card: the figure as the page shows it, its label and legend, and the way to its page. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun FigureCard(document: Document, figure: LayoutFigure, tint: PageTint, width: Int, close: () -> Unit, go: () -> Unit) {
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(), containerColor = wisp.ground) {
        Column(Modifier.fillMaxWidth().navigationBarsPadding().verticalScroll(rememberScrollState()).padding(start = 12.dp, end = 12.dp, bottom = 20.dp).testTag("figure-card"), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(Modifier.padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(figure.label.ifEmpty { figure.key }, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                TextButton(onClick = go, modifier = Modifier.testTag("figure-go")) { Text(stringResource(R.string.page_n, figure.page + 1)) }
            }
            for ((page, box) in figure.pieces) PieceImage(document, LayoutPiece(page, com.wisp.study.remote.PieceKind.FIGURE, box), width, if (tint == PageTint.DARK) PageTint.DARK else PageTint.OFF, listOf(box))
            if (figure.legend.isNotEmpty()) androidx.compose.foundation.text.selection.SelectionContainer {
                Text(figure.legend, style = MaterialTheme.typography.bodyMedium, color = wisp.muted, modifier = Modifier.padding(horizontal = 8.dp))
            }
        }
    }
}

/**
 * The search over a PDF or a book, under it as the iPhone's is: the words, which match (from 0) of how many ([found],
 * null while they are looked for), the previous and next, done.
 */
@Composable
internal fun FindBar(query: String, change: (String) -> Unit, hint: String, found: Pair<Int, Int>?, step: (Int) -> Unit, end: () -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    Column(Modifier.background(wisp.ground)) {
        HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
        Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 4.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            SearchField(query, change, hint, Modifier.weight(1f).focusRequester(focus), onSubmit = { step(1) })
            if (query.isNotBlank() && found != null) Text(
                if (found.second > 0) "${found.first + 1} / ${found.second}" else stringResource(R.string.pdf_find_none),
                style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 1,
                modifier = Modifier.padding(start = 8.dp).testTag("pdf-search-count"),
            )
            val more = (found?.second ?: 0) > 1
            IconButton(onClick = { step(-1) }, enabled = more) { Icon(Icons.Outlined.KeyboardArrowUp, contentDescription = stringResource(R.string.pdf_find_previous)) }
            IconButton(onClick = { step(1) }, enabled = more) { Icon(Icons.Outlined.KeyboardArrowDown, contentDescription = stringResource(R.string.pdf_find_next)) }
            TextButton(onClick = end, modifier = Modifier.testTag("pdf-search-done")) { Text(stringResource(R.string.pdf_find_done)) }
        }
    }
}

/** A PDF's outline or a book's contents: its headings, indented by level, each with its page; the one being read stands out. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun OutlineSheet(outline: List<OutlineEntry>, current: Int?, close: () -> Unit, go: (Int) -> Unit) {
    val list = rememberLazyListState(initialFirstVisibleItemIndex = ((current ?: 0) - 3).coerceAtLeast(0))
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(), containerColor = wisp.ground) {
        Text(
            stringResource(R.string.pdf_outline), style = MaterialTheme.typography.titleMedium,
            modifier = Modifier.padding(start = 20.dp, end = 20.dp, bottom = 8.dp),
        )
        LazyColumn(Modifier.fillMaxWidth().navigationBarsPadding().testTag("pdf-outline-list"), state = list) {
            itemsIndexed(outline) { i, entry ->
                val here = i == current
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { go(i) }
                        .padding(start = 20.dp + 16.dp * minOf(entry.depth, 4), end = 20.dp, top = 10.dp, bottom = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        entry.title, style = if (entry.depth == 0) MaterialTheme.typography.bodyLarge else MaterialTheme.typography.bodyMedium,
                        fontWeight = if (here) FontWeight.SemiBold else FontWeight.Normal, color = if (here) wisp.accent else wisp.ink,
                        maxLines = 3, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
                    )
                    Text("${entry.page + 1}", style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.padding(start = 12.dp))
                }
            }
        }
    }
}

/** What the system offers for a text (a translation when it is in another language), as a text field's menu has it; off the main thread. */
private fun smartActions(context: Context, text: String): List<RemoteAction> {
    if (text.length > 2000) return emptyList()
    return try {
        val classifier = context.getSystemService(TextClassificationManager::class.java)?.textClassifier ?: return emptyList()
        classifier.classifyText(TextClassification.Request.Builder(text, 0, text.length).build()).actions
    } catch (_: Exception) {
        emptyList()
    }
}

/**
 * The floating menu over a selection, as a text field's: copy, share, what the system offers for the text (its
 * translation among them), and the apps that take a selected text (`ACTION_PROCESS_TEXT`, a translator's for one).
 */
private class SelectionMenu(private val view: View) {
    private var mode: ActionMode? = null
    private var hiding = false

    fun show(text: String, actions: List<RemoteAction>, quote: (() -> Unit)?, rect: () -> Rect?, gone: () -> Unit) {
        hide()
        val context = view.context
        val manager = context.packageManager
        val titles = actions.map { it.title.toString() }.toSet()
        val takers: List<ResolveInfo> = runCatching { manager.queryIntentActivities(Intent(Intent.ACTION_PROCESS_TEXT).setType("text/plain"), 0) }
            .getOrDefault(emptyList()).filter { it.loadLabel(manager).toString() !in titles }
        val callback = object : ActionMode.Callback2() {
            override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                if (quote != null) menu.add(Menu.NONE, QUOTE, 0, context.getString(R.string.quote_to_assistant))
                menu.add(Menu.NONE, COPY, 0, context.getString(R.string.copy))
                menu.add(Menu.NONE, SHARE, 1, context.getString(R.string.share))
                actions.forEachIndexed { i, action -> menu.add(Menu.NONE, ACTION + i, 2 + i, action.title) }
                takers.forEachIndexed { i, taker -> menu.add(Menu.NONE, TAKER + i, 100 + i, taker.loadLabel(manager)) }
                return true
            }

            override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = false

            override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                val id = item.itemId
                runCatching {
                    when {
                        id == QUOTE -> quote?.invoke()
                        id == COPY -> context.getSystemService(ClipboardManager::class.java)?.setPrimaryClip(ClipData.newPlainText(null, text))
                        id == SHARE -> context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), null))
                        id - ACTION in actions.indices -> send(context, actions[id - ACTION])
                        id - TAKER in takers.indices -> {
                            val activity = takers[id - TAKER].activityInfo
                            context.startActivity(
                                Intent(Intent.ACTION_PROCESS_TEXT).setType("text/plain").setClassName(activity.packageName, activity.name)
                                    .putExtra(Intent.EXTRA_PROCESS_TEXT, text).putExtra(Intent.EXTRA_PROCESS_TEXT_READONLY, true),
                            )
                        }
                    }
                }
                mode.finish()
                return true
            }

            override fun onDestroyActionMode(mode: ActionMode) {
                if (this@SelectionMenu.mode !== mode) return
                this@SelectionMenu.mode = null
                if (!hiding) gone()
            }

            override fun onGetContentRect(mode: ActionMode, view: View, outRect: Rect) {
                rect()?.let { outRect.set(it) }
            }
        }
        mode = view.startActionMode(callback, ActionMode.TYPE_FLOATING)
    }

    /** A system action's intent sent from the app in front, which lets it open its own window. */
    private fun send(context: Context, action: RemoteAction) {
        val options = when {
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA ->
                ActivityOptions.makeBasic().setPendingIntentBackgroundActivityStartMode(ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOW_IF_VISIBLE).toBundle()
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE ->
                @Suppress("DEPRECATION") ActivityOptions.makeBasic().setPendingIntentBackgroundActivityStartMode(ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED).toBundle()
            else -> null
        }
        action.actionIntent.send(context, 0, null, null, null, null, options)
    }

    fun hide() {
        val shown = mode ?: return
        hiding = true
        shown.finish()
        mode = null
        hiding = false
    }

    private companion object {
        const val QUOTE = 3
        const val COPY = 1
        const val SHARE = 2
        const val ACTION = 100
        const val TAKER = 200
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
