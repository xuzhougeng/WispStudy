package com.wisp.study.android.ui

import android.graphics.Bitmap
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.FormatQuote
import androidx.compose.material.icons.outlined.HighlightAlt
import androidx.compose.material.icons.outlined.Translate
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.wisp.study.android.Quoting
import com.wisp.study.android.R
import com.wisp.study.remote.Cut
import com.wisp.study.remote.Passage
import com.wisp.study.remote.PdfTranslation
import com.wisp.study.remote.jsonOf
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlin.math.roundToInt

// The assistant in the PDF reader (docs/dev/mobile.md, "引用给助手, 框一块问 and 对照译文"): a selection quoted to the
// paper's conversation, a box dragged over a figure, formula or table and cut out as a picture for it, and the computer's
// translation of the PDF drawn over its pages. The reader's own screen keeps to a menu item, two bar buttons and the box.

/** What became of the computer's translation of the PDF: not known (no button), none made yet, or these paragraphs. */
sealed class Translated {
    data object Unknown : Translated()
    data class None(val paragraphs: Int) : Translated()
    data class Some(val translation: PdfTranslation) : Translated()
}

/** The reader's asking, kept while its screen is on the stack: the box being drawn, the translation and whether it shows. */
class PdfAsk {
    var boxing by mutableStateOf(false)
    var translated by mutableStateOf<Translated>(Translated.Unknown)
    var facing by mutableStateOf(false)
    /** A sentence over the page for a while; [saidCount] makes the same one said again a new one. */
    var said by mutableStateOf<String?>(null); private set
    var saidCount by mutableIntStateOf(0); private set
    var tooOld by mutableStateOf(false)

    fun say(text: String) { said = text; saidCount++ }

    fun quiet() { said = null }

    /** The paragraphs to draw over page [index] (from 0) while the translation shows. */
    fun facingOn(index: Int): List<PdfTranslation.Paragraph> = if (facing) (translated as? Translated.Some)?.translation?.on(index + 1).orEmpty() else emptyList()
}

/** Reads the computer's translation of the PDF on show; an older computer or one away leaves it unknown, and no button. */
@Composable
fun ReadTranslation(s: Screen, target: PdfTarget, fileId: String, ask: PdfAsk) {
    LaunchedEffect(fileId) {
        if (fileId.isEmpty() || ask.translated !is Translated.Unknown) return@LaunchedEffect
        ask.translated = try {
            val translation = PdfTranslation.of(s.peer.call("read_pdf_translation", jsonOf("library" to target.library, "paperId" to target.paper, "fileId" to fileId)).json)
            if (translation.passages.isEmpty()) Translated.None(translation.paragraphs) else Translated.Some(translation)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            Translated.Unknown
        }
    }
}

/** Whether a question can carry a passage or a picture now: else why not, said or asked. */
fun PdfAsk.ready(s: Screen, notYet: String): Boolean {
    if (s.state.takes != null) return true
    if (s.state.hello == null) say(notYet) else tooOld = true
    return false
}

/** Puts a chip at the paper's box and opens its conversation, or says why not. */
fun PdfAsk.give(s: Screen, target: PdfTarget, chip: Quoting.Chip, refusal: (Int) -> String) {
    val takes = s.state.takes ?: return
    val refused = s.state.quoting.add(chip, target.library, target.paper, takes)
    if (refused != null) { say(refusal(refused)); return }
    boxing = false
    s.nav.talkOver(s.entry, Route.Assistant(target.library, target.paper, null, target.title))
}

/** A passage selected on page [index] (from 0) of the file, for the paper's box. */
fun passageOf(text: String, index: Int, fileId: String) = Quoting.Chip(passage = Passage(text, index + 1, index + 1, fileId))

/** The bar's two entries: the translation shown or put away, and a box to ask about. */
@Composable
fun AskButtons(s: Screen, ask: PdfAsk) {
    val none = stringResource(R.string.translation_none)
    val notYet = stringResource(R.string.computer_not_yet)
    val translated = ask.translated
    if (translated !is Translated.Unknown) {
        val partial = (translated as? Translated.Some)?.translation?.let { if (it.translated < it.paragraphs) stringResource(R.string.translation_partial, it.translated, it.paragraphs) else null }
        val state = stringResource(if (ask.facing) R.string.on else R.string.off)
        IconButton(
            onClick = {
                when {
                    translated is Translated.None -> ask.say(none)
                    ask.facing -> ask.facing = false
                    else -> { ask.facing = true; ask.boxing = false; partial?.let(ask::say) }
                }
            },
            modifier = Modifier.testTag("pdf-facing").semantics { stateDescription = state },
        ) {
            Icon(Icons.Outlined.Translate, contentDescription = stringResource(R.string.facing_translation), tint = if (ask.facing) wisp.accent else wisp.ink)
        }
    }
    IconButton(
        onClick = { if (ask.boxing) ask.boxing = false else if (ask.ready(s, notYet)) { ask.boxing = true; ask.facing = false } },
        modifier = Modifier.testTag("pdf-box"),
    ) {
        Icon(Icons.Outlined.HighlightAlt, contentDescription = stringResource(R.string.ask_box), tint = if (ask.boxing) wisp.accent else wisp.ink)
    }
    TooOld(ask)
}

/** Said when a computer of an earlier build cannot take a passage or a picture with a question. */
@Composable
fun TooOld(ask: PdfAsk) {
    if (ask.tooOld) AlertDialog(
        onDismissRequest = { ask.tooOld = false },
        title = { Text(stringResource(R.string.computer_too_old_title)) },
        text = { Text(stringResource(R.string.computer_too_old)) },
        confirmButton = { TextButton(onClick = { ask.tooOld = false }) { Text(stringResource(R.string.ok)) } },
    )
}

/**
 * The box drawn over the pages while [PdfAsk.boxing]: a drag frames a figure, a formula or a table; let go, [done] is
 * given the box in this layer's pixels and the layer, to find the page under it.
 */
@Composable
fun BoxScope.BoxOverlay(ask: PdfAsk, done: (Rect, LayoutCoordinates) -> Unit) {
    var start by remember { mutableStateOf<Offset?>(null) }
    var end by remember { mutableStateOf<Offset?>(null) }
    var layer by remember { mutableStateOf<LayoutCoordinates?>(null) }
    val accent = wisp.accent
    Box(
        Modifier.matchParentSize().background(Color.Black.copy(alpha = 0.06f)).onGloballyPositioned { layer = it }.testTag("pdf-box-layer")
            .pointerInput(Unit) {
                detectDragGestures(
                    onDragStart = { start = it; end = it },
                    onDrag = { change, _ -> change.consume(); end = change.position },
                    onDragEnd = {
                        val a = start; val b = end; val coordinates = layer
                        start = null; end = null
                        if (a != null && b != null && coordinates != null) done(Rect(minOf(a.x, b.x), minOf(a.y, b.y), maxOf(a.x, b.x), maxOf(a.y, b.y)), coordinates)
                    },
                    onDragCancel = { start = null; end = null },
                )
            },
    ) {
        val a = start; val b = end
        if (a != null && b != null) Canvas(Modifier.matchParentSize()) {
            val topLeft = Offset(minOf(a.x, b.x), minOf(a.y, b.y))
            val size = Size(kotlin.math.abs(a.x - b.x), kotlin.math.abs(a.y - b.y))
            drawRect(accent.copy(alpha = 0.12f), topLeft, size)
            drawRect(accent, topLeft, size, style = Stroke(width = 2.dp.toPx()))
        }
    }
    Row(
        Modifier.align(Alignment.TopCenter).padding(12.dp).background(wisp.sheet, RoundedCornerShape(50)).padding(start = 14.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(stringResource(R.string.box_hint), style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f, fill = false))
        TextButton(onClick = { ask.boxing = false }, modifier = Modifier.testTag("pdf-box-cancel")) { Text(stringResource(R.string.cancel)) }
    }
}

/** The page under a box: its index, and the box in its points clamped to it, or null when no page is under its middle. */
fun pageUnder(box: Rect, layer: LayoutCoordinates, laidOut: Map<Int, LayoutCoordinates>, pageWidth: (Int) -> Float): Pair<Int, Rect>? {
    for ((index, page) in laidOut) {
        if (!page.isAttached) continue
        val middle = page.localPositionOf(layer, box.center)
        val width = page.size.width.toFloat()
        val height = page.size.height.toFloat()
        if (middle.x !in 0f..width || middle.y !in 0f..height) continue
        val a = page.localPositionOf(layer, box.topLeft)
        val b = page.localPositionOf(layer, box.bottomRight)
        val points = pageWidth(index) / width
        return index to Rect(a.x.coerceIn(0f, width) * points, a.y.coerceIn(0f, height) * points, b.x.coerceIn(0f, width) * points, b.y.coerceIn(0f, height) * points)
    }
    return null
}

/** A piece of a page drawn as a JPEG within [budget] bytes, smaller until it is; null when it cannot be. */
suspend fun encodeCut(draw: suspend (Float) -> Bitmap?, longest: Float, budget: Int): ByteArray? = withContext(Dispatchers.Default) {
    // About twice the page's own scale, the longest side at most 1600 pixels.
    var scale = minOf(2.5f, 1600f / longest)
    repeat(4) {
        val bitmap = draw(scale) ?: return@withContext null
        for (quality in intArrayOf(85, 70, 55)) {
            val out = java.io.ByteArrayOutputStream()
            bitmap.compress(Bitmap.CompressFormat.JPEG, quality, out)
            if (out.size() <= budget) { bitmap.recycle(); return@withContext out.toByteArray() }
        }
        bitmap.recycle()
        scale *= 0.7f
    }
    null
}

/** A sentence over the page for four seconds. */
@Composable
fun BoxScope.Said(ask: PdfAsk) {
    val said = ask.said ?: return
    LaunchedEffect(ask.saidCount) { delay(4000); ask.quiet() }
    Text(
        said, style = MaterialTheme.typography.bodySmall,
        modifier = Modifier.align(Alignment.BottomCenter).padding(24.dp).widthIn(max = 420.dp).background(wisp.sheet, RoundedCornerShape(14.dp)).border(0.5.dp, wisp.line, RoundedCornerShape(14.dp)).padding(horizontal = 14.dp, vertical = 8.dp).testTag("pdf-said"),
    )
}

/**
 * The computer's translation over a page, each paragraph in the place of the original on a ground of the page's own
 * colour there, set in the size the computer fitted it to and smaller until it fits.
 */
@Composable
fun FacingText(paragraphs: List<PdfTranslation.Paragraph>, pageWidth: Float, bitmap: Bitmap?) {
    BoxWithConstraints(Modifier.fillMaxSize().clipToBounds().testTag("pdf-facing-text")) {
        val scale = constraints.maxWidth / pageWidth
        val density = LocalDensity.current
        for (paragraph in paragraphs) {
            val ground = remember(bitmap, paragraph) { groundOf(bitmap, paragraph, pageWidth) }
            val ink = if (ground.luminance() > 0.5f) Color(0xFF1A1A1A) else Color(0xFFF2F2F2)
            var shrink by remember(paragraph, scale) { mutableFloatStateOf(1f) }
            val size = with(density) { (paragraph.size * scale * shrink).toSp() }
            Box(
                Modifier.offset { IntOffset((paragraph.left * scale).roundToInt(), (paragraph.top * scale).roundToInt()) }
                    .size(with(density) { ((paragraph.right - paragraph.left) * scale).toDp() }, with(density) { ((paragraph.bottom - paragraph.top) * scale).toDp() })
                    .background(ground).clipToBounds(),
            ) {
                Text(
                    paragraph.text, color = ink, fontSize = size, lineHeight = size * 1.15f,
                    fontWeight = if (paragraph.heading) FontWeight.SemiBold else FontWeight.Normal, overflow = TextOverflow.Clip,
                    onTextLayout = { if (it.hasVisualOverflow && shrink > 0.45f) shrink *= 0.9f },
                )
            }
        }
    }
}

/** The page's colour around a paragraph: the commonest of its corners on the page as drawn, white when not drawn yet. */
private fun groundOf(bitmap: Bitmap?, paragraph: PdfTranslation.Paragraph, pageWidth: Float): Color {
    if (bitmap == null || bitmap.isRecycled) return Color.White
    val k = bitmap.width / pageWidth
    fun at(x: Float, y: Float) = bitmap.getPixel((x * k).roundToInt().coerceIn(0, bitmap.width - 1), (y * k).roundToInt().coerceIn(0, bitmap.height - 1))
    val corners = listOf(at(paragraph.left - 1, paragraph.top - 1), at(paragraph.right + 1, paragraph.top - 1), at(paragraph.left - 1, paragraph.bottom + 1), at(paragraph.right + 1, paragraph.bottom + 1))
    return Color(corners.groupingBy { it }.eachCount().maxBy { it.value }.key)
}

/** What waits at the paper's box, above the question: each passage and picture with a way to take it away. */
@Composable
fun QuoteChips(chips: List<Quoting.Chip>, remove: (String) -> Unit) {
    Row(Modifier.horizontalScroll(rememberScrollState()).testTag("chips"), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for (chip in chips) {
            Row(
                Modifier.heightIn(min = 36.dp).widthIn(max = 260.dp).background(wisp.bubble, RoundedCornerShape(10.dp)).padding(start = 8.dp).testTag("chip"),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                chip.passage?.let { passage ->
                    Icon(Icons.Outlined.FormatQuote, contentDescription = null, tint = wisp.muted, modifier = Modifier.size(16.dp))
                    Text(
                        stringResource(R.string.page_short, passage.page) + " " + passage.text, style = MaterialTheme.typography.bodySmall,
                        maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(start = 4.dp).weight(1f, fill = false),
                    )
                }
                chip.cut?.let { cut ->
                    CutImage(cut, Modifier.size(28.dp))
                    Text(stringResource(R.string.cut_of_page, cut.page), style = MaterialTheme.typography.bodySmall, maxLines = 1, modifier = Modifier.padding(start = 6.dp))
                }
                IconButton(onClick = { remove(chip.id) }, modifier = Modifier.size(32.dp).testTag("chip-remove")) {
                    Icon(Icons.Outlined.Close, contentDescription = stringResource(R.string.remove), tint = wisp.muted, modifier = Modifier.size(14.dp))
                }
            }
        }
    }
}

/** What went with a question, in its bubble: the passages as quotations with their pages, the pictures cut out. */
@Composable
fun GivenView(passages: List<Passage>, cuts: List<Cut>) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        for (passage in passages) Row {
            Box(Modifier.size(width = 2.dp, height = 18.dp).background(wisp.muted))
            Text(
                stringResource(R.string.page_short, passage.page) + "  " + passage.text, style = MaterialTheme.typography.bodySmall, color = wisp.muted,
                maxLines = 4, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(start = 8.dp),
            )
        }
        if (cuts.isNotEmpty()) Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            for (cut in cuts) CutImage(cut, Modifier.heightIn(max = 120.dp).widthIn(max = 200.dp).border(0.5.dp, wisp.line, RoundedCornerShape(6.dp)))
        }
    }
}

@Composable
private fun CutImage(cut: Cut, modifier: Modifier) {
    val picture = remember(cut) { android.graphics.BitmapFactory.decodeByteArray(cut.bytes, 0, cut.bytes.size)?.asImageBitmap() } ?: return
    val label = stringResource(R.string.cut_of_page, cut.page)
    Image(picture, contentDescription = label, modifier = modifier)
}
