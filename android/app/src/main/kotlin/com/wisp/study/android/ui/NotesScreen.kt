package com.wisp.study.android.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Notes
import androidx.compose.material.icons.outlined.BorderColor
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.FormatUnderlined
import androidx.compose.material.icons.outlined.SearchOff
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import com.wisp.study.remote.Notebook
import com.wisp.study.remote.at
import com.wisp.study.remote.list
import com.wisp.study.remote.text
import kotlinx.coroutines.delay

/**
 * 笔记 as the desktop's page lists them (`list_notes`): a paper's own notes and the marks on its PDFs that say
 * something, the latest written first. Of one library, of one paper, or of every library on the shelf.
 */
@Composable
fun NotesScreen(s: Screen, route: Route.Notes) {
    val load = s.keep("load") { Held<Load<Notebook.Listed>>(Load.Loading) }
    val query = s.keep("query") { Held("") }
    val shown = s.keep("shown") { Held<String?>(null) }
    val kind = s.keep("kind") { Held(route.kind?.let(Notebook.Kind::of)) }
    val list = s.keep("list") { LazyListState() }
    val held = s.keep("held") { Held<Notebook.Note?>(null) }
    suspend fun reload() {
        // Every library on the shelf when none is named: each is asked apart, as the computer lists them.
        val libraries = route.library?.let { listOf(it to route.title) }
            ?: s.state.hello?.libraries.list.map { it.at("id").text to it.at("name").text }
        load(work = { Notebook.load(s.peer, libraries, route.paper, query.value) })?.let { load.value = it; shown.value = query.value }
    }
    LaunchedEffect(query.value) {
        if (shown.value == query.value) return@LaunchedEffect
        if (shown.value != null) delay(300)
        reload()
    }
    val retry = s.keep("retry") { Held(0) }
    LaunchedEffect(retry.value) { if (retry.value > 0) { load.value = Load.Loading; reload() } }

    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(R.string.notes), subtitle = route.title, onBack = s.back)
        SearchField(query.value, { query.value = it }, stringResource(R.string.search_notes), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        Loaded(load.value, retry = { retry.value++ }) { listed ->
            KindChips(kind.value, marksOnly = listed.marksOnly) { kind.value = it }
            val notes = listed.notes.filter { kind.value == null || it.kind == kind.value }
            if (notes.isEmpty()) {
                if (query.value.isBlank()) Empty(Icons.AutoMirrored.Outlined.Notes, stringResource(R.string.notes_empty), stringResource(R.string.notes_empty_why))
                else Empty(Icons.Outlined.SearchOff, stringResource(R.string.notes_none_found), stringResource(R.string.notes_try_other))
            } else {
                LazyColumn(Modifier.fillMaxSize().testTag("notes"), state = list) {
                    val total = kind.value?.let { listed.counts[it] ?: 0 } ?: listed.total
                    if (total > notes.size) item {
                        Text(stringResource(R.string.notes_shown, total, notes.size), style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp))
                    }
                    items(notes, key = { it.id }) { note ->
                        NoteRow(note, showsPaper = route.paper == null, showsLibrary = route.library == null, open = {
                            s.nav.push(if (note.opensPaper) Route.Paper(note.library, note.paper, note.title) else Route.Pdf(PdfTarget(note.library, note.paper, note.file, note.title, note.page, note.quote)))
                        }, hold = { held.value = note })
                    }
                    if (listed.marksOnly) item {
                        Text(stringResource(R.string.notes_marks_only), style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.padding(16.dp))
                    }
                }
            }
        }
    }
    held.value?.let { note -> NoteActions(s, note) { held.value = null } }
}

@Composable
private fun KindChips(chosen: Notebook.Kind?, marksOnly: Boolean, choose: (Notebook.Kind?) -> Unit) {
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Chip(stringResource(R.string.notes_every), chosen == null) { choose(null) }
        for (kind in Notebook.Kind.entries) {
            if (kind == Notebook.Kind.NOTES && marksOnly) continue
            Chip(stringResource(kindLabel(kind)), chosen == kind) { choose(kind) }
        }
    }
}

@Composable
private fun Chip(label: String, selected: Boolean, onClick: () -> Unit) {
    FilterChip(
        selected = selected, onClick = onClick, label = { Text(label) },
        colors = FilterChipDefaults.filterChipColors(selectedContainerColor = wisp.accent.copy(alpha = 0.16f), selectedLabelColor = wisp.ink),
    )
}

fun kindLabel(kind: Notebook.Kind): Int = when (kind) {
    Notebook.Kind.NOTES -> R.string.notes_mine
    Notebook.Kind.COMMENTS -> R.string.notes_comments
    Notebook.Kind.HIGHLIGHTS -> R.string.mark_highlight
    Notebook.Kind.UNDERLINES -> R.string.mark_underline
}

fun kindIcon(kind: Notebook.Kind?): ImageVector = when (kind) {
    null -> Icons.AutoMirrored.Outlined.Notes
    Notebook.Kind.NOTES -> Icons.AutoMirrored.Outlined.Notes
    Notebook.Kind.COMMENTS -> Icons.Outlined.ChatBubbleOutline
    Notebook.Kind.HIGHLIGHTS -> Icons.Outlined.BorderColor
    Notebook.Kind.UNDERLINES -> Icons.Outlined.FormatUnderlined
}

/** A highlight's colour as the desktop paints it (`annotation::COLORS`), for the bar beside its words. */
private fun markColor(key: String): Color? = when (key) {
    "yellow" -> Color(0xFFF2C230)
    "green" -> Color(0xFF4CAF50)
    "blue" -> Color(0xFF3B82F6)
    "pink" -> Color(0xFFEC4899)
    "purple" -> Color(0xFF8B5CF6)
    "red" -> Color(0xFFEF4444)
    "orange" -> Color(0xFFF97316)
    else -> null
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun NoteRow(note: Notebook.Note, showsPaper: Boolean, showsLibrary: Boolean, open: () -> Unit, hold: () -> Unit) {
    val haptics = LocalHapticFeedback.current
    val tint = if (note.kind == Notebook.Kind.HIGHLIGHTS) markColor(note.color) ?: wisp.accent else wisp.accent
    Column(
        Modifier.fillMaxWidth().combinedClickable(onClick = open, onLongClick = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); hold() })
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(kindIcon(note.kind), contentDescription = null, tint = tint, modifier = Modifier.size(16.dp))
            Spacer(Modifier.size(6.dp))
            val head = buildList {
                add(stringResource(kindLabel(note.kind)))
                if (note.page > 0) add(stringResource(R.string.page_n, note.page))
                if (showsLibrary && note.libraryName.isNotEmpty()) add("· ${note.libraryName}")
            }.joinToString("  ")
            Text(head, style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (note.quote.isNotEmpty()) Row(Modifier.height(androidx.compose.foundation.layout.IntrinsicSize.Min)) {
            Box(Modifier.width(3.dp).fillMaxSize().background(if (note.kind == Notebook.Kind.HIGHLIGHTS) tint else wisp.line, RoundedCornerShape(2.dp)))
            Spacer(Modifier.size(8.dp))
            Text(note.quote, style = MaterialTheme.typography.bodyMedium, maxLines = 5, overflow = TextOverflow.Ellipsis)
        }
        if (note.note.isNotEmpty()) Text(note.note, style = MaterialTheme.typography.bodyMedium, color = if (note.quote.isEmpty()) wisp.ink else wisp.muted, maxLines = if (note.kind == Notebook.Kind.NOTES) 8 else 5, overflow = TextOverflow.Ellipsis)
        if (showsPaper && note.title.isNotEmpty()) Text(note.title, style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
    HorizontalDivider(Modifier.padding(start = 16.dp), color = wisp.line, thickness = 0.5.dp)
}
