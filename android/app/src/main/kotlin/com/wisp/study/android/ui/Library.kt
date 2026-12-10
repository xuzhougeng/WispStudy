package com.wisp.study.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Notes
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Headphones
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.PictureAsPdf
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.SearchOff
import androidx.compose.material.icons.rounded.Star
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import com.wisp.study.remote.Podcasts
import com.wisp.study.remote.at
import com.wisp.study.remote.bool
import com.wisp.study.remote.int
import com.wisp.study.remote.jsonOf
import com.wisp.study.remote.list
import com.wisp.study.remote.text
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonElement

/** A library's papers, with search; 添加文献 ([AddPaperSheet]), 笔记 and 历史 in the bar, the library's assistant at the bottom right ([AskButton]); a long press on a paper offers
 * quick questions and the ways to its PDF, notes and conversations ([PaperActions]). */
@Composable
fun LibraryScreen(s: Screen, route: Route.Library) {
    val load = s.keep("load") { Held<Load<JsonElement>>(Load.Loading) }
    val query = s.keep("query") { Held("") }
    val shown = s.keep("shown") { Held<String?>(null) }
    val list = s.keep("list") { LazyListState() }
    suspend fun reload() {
        val args = buildMap<String, Any?> { put("library", route.id); put("limit", 200); if (query.value.isNotBlank()) put("query", query.value.trim()) }
        load(work = { s.peer.call("list_papers", jsonOf(*args.toList().toTypedArray())).json })?.let { load.value = it; shown.value = query.value }
    }
    LaunchedEffect(query.value) {
        if (shown.value == query.value) return@LaunchedEffect
        if (shown.value != null) delay(300)
        reload()
    }
    val retry = s.keep("retry") { Held(0) }
    LaunchedEffect(retry.value) { if (retry.value > 0) { load.value = Load.Loading; reload() } }
    val held = s.keep("held") { Held<JsonElement?>(null) }
    val context = LocalContext.current
    LaunchedEffect(route.id) { LastLibrary.set(context, route.id) }
    // 播客 is offered only when the library has one.
    val podcasts = s.keep("podcasts") { Held(0) }
    LaunchedEffect(route.id) { podcasts.value = Podcasts.count(s.peer, listOf(route.id)) }
    // 添加文献: the sheet, and the list read again once a paper was added here from the phone.
    val adding = s.keep("adding") { Held(false) }
    val added = s.keep("added") { Held(s.state.added[route.id] ?: 0) }
    val addedNow = s.state.added[route.id] ?: 0
    LaunchedEffect(addedNow) { if (addedNow != added.value) { added.value = addedNow; reload() } }

    Box(Modifier.fillMaxSize()) {
    Column(Modifier.fillMaxSize()) {
        Bar(route.name, onBack = s.back) {
            IconButton(onClick = { adding.value = true }, modifier = Modifier.testTag("add-paper-open")) {
                Icon(Icons.Outlined.Add, contentDescription = stringResource(R.string.add_paper))
            }
            if (podcasts.value > 0) IconButton(onClick = { s.open(Route.Podcasts(route.id, route.name)) }, modifier = Modifier.testTag("podcasts")) {
                Icon(Icons.Outlined.Headphones, contentDescription = stringResource(R.string.podcasts))
            }
            IconButton(onClick = { s.open(Route.Notes(route.id, null, route.name)) }, modifier = Modifier.testTag("notes")) {
                Icon(Icons.AutoMirrored.Outlined.Notes, contentDescription = stringResource(R.string.notes))
            }
            IconButton(onClick = { s.open(Route.History(route.id, null, route.name)) }, modifier = Modifier.testTag("history")) {
                Icon(Icons.Outlined.History, contentDescription = stringResource(R.string.history))
            }
        }
        SearchField(query.value, { query.value = it }, stringResource(R.string.search_papers), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        Loaded(load.value, retry = { retry.value++ }) { answer ->
            val papers = answer.at("papers").list
            if (papers.isEmpty()) {
                if (query.value.isBlank()) Empty(Icons.Outlined.Description, stringResource(R.string.library_empty), stringResource(R.string.library_empty_why))
                else Empty(Icons.Outlined.SearchOff, stringResource(R.string.search_nothing, query.value), null)
            } else {
                LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = PaddingValues(bottom = ASK_ROOM)) {
                    val total = answer.at("total").int
                    if (total != null && total > papers.size) item {
                        Text(stringResource(R.string.papers_shown, total, papers.size), style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp))
                    }
                    items(papers, key = { it.at("id").text }) { paper ->
                        PaperRow(paper, hold = { held.value = paper }) { s.open(Route.Paper(route.id, paper.at("id").text, paper.at("title").text)) }
                        HorizontalDivider(Modifier.padding(start = 16.dp), color = wisp.line, thickness = 0.5.dp)
                    }
                }
            }
        }
    }
    AskButton(s, AskTarget(route.id, null, route.name), Modifier.align(Alignment.BottomEnd))
    }
    held.value?.let { paper -> PaperActions(s, route.id, paper) { held.value = null } }
    if (adding.value) AddPaperSheet(s.state, s.peer, library = route.id, libraryName = route.name, open = s::open) { adding.value = false }
}

/** A field to search in: a grey pill with the magnifier, cleared by its ×. */
@Composable
fun SearchField(value: String, onChange: (String) -> Unit, hint: String, modifier: Modifier = Modifier, onSubmit: (() -> Unit)? = null) {
    val focus = LocalFocusManager.current
    Row(
        modifier.fillMaxWidth().heightIn(min = 44.dp).background(wisp.bubble, RoundedCornerShape(12.dp)).padding(start = 12.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Outlined.Search, contentDescription = null, tint = wisp.muted, modifier = Modifier.size(20.dp))
        Spacer(Modifier.size(8.dp))
        Box(Modifier.weight(1f).padding(vertical = 10.dp)) {
            if (value.isEmpty()) Text(hint, style = MaterialTheme.typography.bodyLarge, color = wisp.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            BasicTextField(
                value = value, onValueChange = onChange, singleLine = true,
                textStyle = MaterialTheme.typography.bodyLarge.copy(color = wisp.ink), cursorBrush = SolidColor(wisp.accent),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { onSubmit?.invoke(); focus.clearFocus() }),
                modifier = Modifier.fillMaxWidth().testTag("search"),
            )
        }
        if (value.isNotEmpty()) IconButton(onClick = { onChange("") }) { Icon(Icons.Outlined.Close, contentDescription = stringResource(R.string.clear), tint = wisp.muted) }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun PaperRow(paper: JsonElement, hold: (() -> Unit)? = null, open: () -> Unit) {
    val large = LocalDensity.current.fontScale > 1.4f
    val haptics = LocalHapticFeedback.current
    val press = if (hold == null) Modifier.clickable(onClick = open) else Modifier.combinedClickable(onClick = open, onLongClick = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); hold() })
    Column(Modifier.fillMaxWidth().then(press).padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(paper.at("title").text.ifEmpty { stringResource(R.string.untitled) }, style = MaterialTheme.typography.bodyLarge, maxLines = if (large) 8 else 3, overflow = TextOverflow.Ellipsis)
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (paper.at("starred").bool == true) {
                Icon(Icons.Rounded.Star, contentDescription = stringResource(R.string.starred), tint = Color(0xFFE9B10F), modifier = Modifier.size(14.dp))
                Spacer(Modifier.size(6.dp))
            }
            if (paper.at("fulltext").text == "stored") {
                Icon(Icons.Outlined.PictureAsPdf, contentDescription = stringResource(R.string.has_pdf), tint = wisp.muted, modifier = Modifier.size(14.dp))
                Spacer(Modifier.size(6.dp))
            }
            val byline = listOf(paper.at("authors").text, paper.at("year").int?.toString() ?: "", paper.at("journal").text).filter { it.isNotEmpty() }.joinToString(" · ")
            Text(byline, style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = if (large) 4 else 1, overflow = TextOverflow.Ellipsis)
        }
    }
}
