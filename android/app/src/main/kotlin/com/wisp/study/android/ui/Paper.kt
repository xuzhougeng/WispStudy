package com.wisp.study.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.InsertDriveFile
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.outlined.MenuBook
import androidx.compose.material.icons.outlined.BorderColor
import androidx.compose.material.icons.outlined.CropFree
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.FormatUnderlined
import androidx.compose.material.icons.outlined.Headphones
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.PictureAsPdf
import androidx.compose.material.icons.automirrored.outlined.StickyNote2
import androidx.compose.material.icons.outlined.TextFields
import androidx.compose.material.icons.rounded.Star
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.Makings
import com.wisp.study.android.R
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.Podcast
import com.wisp.study.remote.Podcasts
import com.wisp.study.remote.at
import com.wisp.study.remote.bool
import com.wisp.study.remote.double
import com.wisp.study.remote.fields
import com.wisp.study.remote.int
import com.wisp.study.remote.isEpub
import com.wisp.study.remote.isNull
import com.wisp.study.remote.jsonOf
import com.wisp.study.remote.list
import com.wisp.study.remote.long
import com.wisp.study.remote.mainFile
import com.wisp.study.remote.text
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.serialization.json.JsonElement

/** A paper as the phone shows it: what `get_paper` gives, its marks and its conversations. */
class Sheet(val record: JsonElement, val marks: List<JsonElement>, val conversations: List<JsonElement>, val podcast: Podcast? = null)

/**
 * A paper: the record, the journal's metrics, abstract, notes, tags, files, its conversations and its marks; its
 * podcast, or 生成播客 when it has none.
 */
@Composable
fun PaperScreen(s: Screen, route: Route.Paper) {
    val load = s.keep("load") { Held<Load<Sheet>>(Load.Loading) }
    val list = s.keep("list") { LazyListState() }
    val retry = s.keep("retry") { Held(0) }
    LaunchedEffect(retry.value) {
        if (retry.value == 0 && load.value is Load.Loaded) return@LaunchedEffect
        if (retry.value > 0) load.value = Load.Loading
        load {
            coroutineScope {
                val record = async { s.peer.call("get_paper", jsonOf("library" to route.library, "paperId" to route.paper)).json }
                // Marks and conversations are extras: the paper is shown without them when they fail.
                val marks = async { runCatching { s.peer.call("list_pdf_annotations", jsonOf("library" to route.library, "paperId" to route.paper, "limit" to 200)).json.at("annotations").list }.getOrDefault(emptyList()) }
                val talks = async { runCatching { s.peer.call("list_note_sources", jsonOf("library" to route.library, "paperId" to route.paper)).json.at("conversations").list }.getOrDefault(emptyList()) }
                // An earlier computer refuses `list_podcasts`: no podcast, quietly.
                val podcast = async { runCatching { Podcasts.list(s.peer, listOf(route.library to ""), route.paper, limit = 1).firstOrNull() }.getOrNull() }
                Sheet(record.await(), marks.await(), talks.await(), podcast.await())
            }
        }?.let { load.value = it; it.loaded?.let { sheet -> s.state.opened(sheet.record, route.library, s.peer) } }
    }

    // 生成播客: asked after a yes; once made, the paper's podcast is read again and takes the row's place. A failure
    // that will not pass by asking again is let go of when the paper is opened anew.
    val confirming = s.keep("confirming") { Held(false) }
    val making = s.state.makings[route.library, route.paper]
    LaunchedEffect(Unit) { if (making?.running == false && !making.mayPass) s.state.makings.forget(route.library, route.paper) }
    val made = making?.state as? Makings.Making.State.Done
    LaunchedEffect(made) {
        val sheet = load.value.loaded ?: return@LaunchedEffect
        if (made == null || sheet.podcast != null) return@LaunchedEffect
        val podcast = runCatching { Podcasts.list(s.peer, listOf(route.library to ""), route.paper, limit = 1).firstOrNull() }.getOrNull() ?: return@LaunchedEffect
        load.value = Load.Loaded(Sheet(sheet.record, sheet.marks, sheet.conversations, podcast))
    }

    Box(Modifier.fillMaxSize()) {
    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(R.string.paper), onBack = s.back) {
            IconButton(onClick = { s.open(Route.History(route.library, route.paper, route.title)) }) {
                Icon(Icons.Outlined.History, contentDescription = stringResource(R.string.paper_history))
            }
        }
        Loaded(load.value, retry = { retry.value++ }) { sheet ->
            val record = sheet.record
            val title = record.at("title").text
            val files = record.at("files").list
            val main = mainFile(record)
            LazyColumn(Modifier.fillMaxSize().testTag("paper"), state = list, contentPadding = PaddingValues(bottom = ASK_ROOM)) {
                item {
                    SelectionContainer {
                        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(title.ifEmpty { stringResource(R.string.untitled) }, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold, modifier = Modifier.semantics { heading() })
                            val authors = record.at("authors").text
                            if (authors.isNotEmpty()) Text(authors, style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
                            val source = source(record)
                            if (source.isNotEmpty()) Text(source, style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
                            StatusLine(record)
                        }
                    }
                }
                item {
                    if (main != null) Action(fileIcon(main), stringResource(if (main.isEpub) R.string.read_epub else R.string.read_pdf), if (main.isEpub) "read-epub" else "read-pdf") {
                        s.open(Route.Pdf(PdfTarget(route.library, route.paper, main.at("id").text, title, epub = main.isEpub)))
                    }
                }
                val podcast = sheet.podcast
                item {
                    when {
                        podcast != null -> Action(Icons.Outlined.Headphones, stringResource(R.string.podcast_row, length(podcast.seconds)), "podcast") {
                            s.open(Route.Podcast(route.library, route.paper, title))
                        }
                        // 生成播客 asked from the phone: how far the computer is, or why it ended without one.
                        making != null && making.state !is Makings.Making.State.Done -> MakingRow(making) { s.state.makings.start(s.peer, route.library, route.paper) }
                        else -> Action(Icons.Outlined.Headphones, stringResource(R.string.podcast_make), "make-podcast") { confirming.value = true }
                    }
                }
                val metrics = record.at("journalMetrics")
                if (!metrics.isNull) section(R.string.journal) { Metrics(metrics) }
                val abstract = record.at("abstract").text
                if (abstract.isNotEmpty()) section(R.string.abstract_) { Body(abstract) }
                val notes = record.at("notes").text
                if (notes.isNotEmpty()) section(R.string.notes) { Body(notes) }
                val tags = record.at("tags").list.map { it.text }.filter { it.isNotEmpty() }
                val fields = record.at("fields").fields.filter { it.value.list.isNotEmpty() }
                if (tags.isNotEmpty() || fields.isNotEmpty()) section(R.string.tags_and_fields) {
                    if (tags.isNotEmpty()) Text(tags.joinToString("  ") { "#$it" }, style = MaterialTheme.typography.bodyMedium, color = wisp.accent, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
                    for (name in fields.keys.sorted()) Labeled(name, fields.getValue(name).list.joinToString("、") { it.text })
                }
                if (sheet.marks.isNotEmpty()) {
                    item { SectionHead(stringResource(R.string.marks)) }
                    items(sheet.marks) { mark ->
                        MarkRow(mark) { s.open(Route.Pdf(PdfTarget(route.library, route.paper, mark.at("resourceId").text, title, mark.at("page").int ?: 0, mark.at("quote").text))) }
                    }
                }
                if (sheet.conversations.isNotEmpty()) {
                    item { SectionHead(stringResource(R.string.conversations)) }
                    items(sheet.conversations.take(5)) { conversation ->
                        ConversationRow(conversation) { s.open(Route.Conversation(route.library, conversation.at("id").text, route.paper)) }
                    }
                    if (sheet.conversations.size > 5) item {
                        Action(null, stringResource(R.string.all_conversations, sheet.conversations.size), "all-conversations") {
                            s.open(Route.History(route.library, route.paper, title))
                        }
                    }
                }
                val others = files.filter { it != main }
                if (others.isNotEmpty()) {
                    item { SectionHead(stringResource(R.string.attachments)) }
                    items(others) { file ->
                        val open = if (file.at("format").text == "pdf" || file.isEpub) ({ s.open(Route.Pdf(PdfTarget(route.library, route.paper, file.at("id").text, file.at("title").text, epub = file.isEpub))) }) else null
                        FileRow(file, open)
                    }
                }
                item { Spacer(Modifier.size(24.dp)) }
            }
        }
    }
    AskButton(s, AskTarget(route.library, route.paper, route.title), Modifier.align(Alignment.BottomEnd))
    }
    if (confirming.value) AlertDialog(
        onDismissRequest = { confirming.value = false },
        title = { Text(stringResource(R.string.podcast_make_title)) },
        text = { Text(stringResource(R.string.podcast_make_body)) },
        confirmButton = { TextButton(onClick = { confirming.value = false; s.state.makings.start(s.peer, route.library, route.paper) }, modifier = Modifier.testTag("make-podcast-yes")) { Text(stringResource(R.string.podcast_make_yes)) } },
        dismissButton = { TextButton(onClick = { confirming.value = false }) { Text(stringResource(R.string.cancel)) } },
    )
}

/**
 * A podcast being made on the computer from the phone: a spinner and how far it is (「已写好并读出 N 段 · m:ss」), or
 * the sentence it ended with and 再试一次 when that may pass.
 */
@Composable
private fun MakingRow(making: Makings.Making, again: () -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = 10.dp).testTag("podcast-making"), verticalAlignment = Alignment.CenterVertically) {
        when (val state = making.state) {
            is Makings.Making.State.Failed -> {
                Icon(Icons.Outlined.ErrorOutline, contentDescription = null, tint = wisp.warn, modifier = Modifier.size(22.dp))
                Spacer(Modifier.size(14.dp))
                Text(if (state.error.code == PeerError.Code.NOT_IN_DEMO) stringResource(R.string.podcast_make_demo) else words(state.error), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                if (making.mayPass) TextButton(onClick = again) { Text(stringResource(R.string.try_again)) }
            }
            else -> {
                CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                Spacer(Modifier.size(16.dp))
                val said = when (state) {
                    is Makings.Making.State.Speaking -> stringResource(R.string.podcast_making_progress, state.turns, clock(state.seconds))
                    else -> stringResource(R.string.podcast_making)
                }
                Text(said, style = MaterialTheme.typography.bodyLarge, color = wisp.muted, modifier = Modifier.weight(1f))
            }
        }
    }
    HorizontalDivider(Modifier.padding(start = 16.dp), color = wisp.line, thickness = 0.5.dp)
}

private fun LazyListScope.section(title: Int, content: @Composable ColumnScope.() -> Unit) {
    item {
        Column {
            SectionHead(stringResource(title))
            content()
        }
    }
}

@Composable
private fun Body(text: String) {
    SelectionContainer { Text(text, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) }
}

/** A row that goes somewhere: an icon, the words, the arrow. */
@Composable
fun Action(icon: ImageVector?, label: String, tag: String, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 10.dp).testTag(tag), verticalAlignment = Alignment.CenterVertically) {
        if (icon != null) {
            Icon(icon, contentDescription = null, tint = wisp.accent, modifier = Modifier.size(22.dp))
            Spacer(Modifier.size(14.dp))
        }
        Text(label, style = MaterialTheme.typography.bodyLarge, color = if (icon == null) wisp.accent else wisp.ink, modifier = Modifier.weight(1f))
        Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, contentDescription = null, tint = wisp.muted)
    }
    HorizontalDivider(Modifier.padding(start = 16.dp), color = wisp.line, thickness = 0.5.dp)
}

/** A name and its value on one line, or the value under it when the line is too narrow. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Labeled(label: String, value: String, valueColor: Color = wisp.ink, under: String? = null) {
    FlowRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.SpaceBetween, verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(end = 16.dp))
        Column(horizontalAlignment = Alignment.End) {
            Text(value, style = MaterialTheme.typography.bodyMedium, color = valueColor, textAlign = TextAlign.End)
            if (!under.isNullOrEmpty()) Text(under, style = MaterialTheme.typography.bodySmall, color = wisp.muted, textAlign = TextAlign.End)
        }
    }
}

private fun source(record: JsonElement): String {
    val issue = record.at("issue").text
    return listOf(
        record.at("journal").text,
        record.at("year").int?.toString() ?: "",
        record.at("volume").text + if (issue.isEmpty()) "" else "($issue)",
        record.at("pages").text,
        record.at("doi").text.let { if (it.isEmpty()) "" else "DOI $it" },
    ).filter { it.isNotEmpty() }.joinToString(" · ")
}

/** Reading and screening state, and whether it is starred, as one quiet line. */
@Composable
fun StatusLine(record: JsonElement) {
    val words = listOfNotNull(Labels.reading(record.at("reading").text), Labels.screening(record.at("screening").text), Labels.publication(record.at("publicationStatus").text)).map { stringResource(it) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (record.at("starred").bool == true) {
            Icon(Icons.Rounded.Star, contentDescription = stringResource(R.string.starred), tint = Color(0xFFE9B10F), modifier = Modifier.size(16.dp))
            Spacer(Modifier.size(8.dp))
        }
        Text(words.joinToString("  ·  "), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
    }
}

/**
 * A journal's metrics as the desktop's 分区 column writes them (`journals::Journal::summary`): the impact factor to
 * one decimal, the JCR quartile and the two Chinese partitions with their categories, a warning.
 */
@Composable
private fun Metrics(metrics: JsonElement) {
    metrics.at("impact").double?.let { Labeled(stringResource(R.string.impact_factor), "%.1f".format(it)) }
    val quartile = metrics.at("quartile").text
    if (quartile.isNotEmpty()) Labeled("JCR", quartile, under = metrics.at("quartileCategory").text)
    metrics.at("cas").int?.let { Labeled(stringResource(R.string.cas), zone(it, metrics.at("casTop").bool == true), under = metrics.at("casCategory").text) }
    metrics.at("xr").int?.let { Labeled(stringResource(R.string.xr), zone(it, metrics.at("xrTop").bool == true), under = metrics.at("xrCategory").text) }
    val warning = metrics.at("warning").text
    if (warning.isNotEmpty()) Labeled(stringResource(R.string.warning), warning, valueColor = wisp.warn)
}

@Composable
private fun zone(number: Int, top: Boolean): String = if (top) stringResource(R.string.zone_top, number) else stringResource(R.string.zone, number)

private fun markIcon(kind: String): ImageVector = when (kind) {
    "highlight" -> Icons.Outlined.BorderColor
    "underline" -> Icons.Outlined.FormatUnderlined
    "box", "cut" -> Icons.Outlined.CropFree
    "note" -> Icons.AutoMirrored.Outlined.StickyNote2
    "text" -> Icons.Outlined.TextFields
    else -> Icons.Outlined.BorderColor
}

@Composable
fun MarkRow(mark: JsonElement, open: () -> Unit) {
    Column(Modifier.fillMaxWidth().clickable(onClick = open).padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(markIcon(mark.at("kind").text), contentDescription = null, tint = wisp.accent, modifier = Modifier.size(16.dp))
            Spacer(Modifier.size(6.dp))
            Text(stringResource(Labels.mark(mark.at("kind").text)) + "  " + stringResource(R.string.page_n, mark.at("page").int ?: 0), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
        }
        val quote = mark.at("quote").text
        if (quote.isNotEmpty()) Text(quote, style = MaterialTheme.typography.bodyMedium, maxLines = 4, overflow = TextOverflow.Ellipsis)
        val note = mark.at("note").text
        if (note.isNotEmpty()) Text(note, style = MaterialTheme.typography.bodyMedium, color = wisp.muted, maxLines = 4, overflow = TextOverflow.Ellipsis)
    }
    HorizontalDivider(Modifier.padding(start = 16.dp), color = wisp.line, thickness = 0.5.dp)
}

@Composable
fun ConversationRow(conversation: JsonElement, open: () -> Unit) {
    val questions = conversation.at("questions").list
    Column(Modifier.fillMaxWidth().clickable(onClick = open).padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(conversation.at("title").text.ifEmpty { questions.firstOrNull().at("text").text }, style = MaterialTheme.typography.bodyLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (questions.size > 1) Text(pluralStringResource(R.plurals.n_questions, questions.size, questions.size), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
    }
    HorizontalDivider(Modifier.padding(start = 16.dp), color = wisp.line, thickness = 0.5.dp)
}

private fun fileIcon(file: JsonElement): ImageVector = when {
    file.at("format").text == "pdf" -> Icons.Outlined.PictureAsPdf
    file.isEpub -> Icons.AutoMirrored.Outlined.MenuBook
    else -> Icons.AutoMirrored.Outlined.InsertDriveFile
}

@Composable
private fun FileRow(file: JsonElement, open: (() -> Unit)?) {
    val modifier = if (open != null) Modifier.clickable(onClick = open) else Modifier
    Row(modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(fileIcon(file), contentDescription = null, tint = wisp.muted, modifier = Modifier.size(20.dp))
        Spacer(Modifier.size(12.dp))
        Text(file.at("title").text, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
        file.at("sizeBytes").long?.let { Text(shownBytes(it), style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.padding(start = 8.dp)) }
    }
    HorizontalDivider(Modifier.padding(start = 16.dp), color = wisp.line, thickness = 0.5.dp)
}
