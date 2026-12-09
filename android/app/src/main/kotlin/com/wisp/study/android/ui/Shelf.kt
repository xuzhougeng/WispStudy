package com.wisp.study.android.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.outlined.Inbox
import androidx.compose.material.icons.outlined.SearchOff
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import com.wisp.study.remote.Notebook
import com.wisp.study.remote.jsonOf
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CollectionsBookmark
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.Presence
import com.wisp.study.remote.at
import com.wisp.study.remote.int
import com.wisp.study.remote.list
import com.wisp.study.remote.text
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement

/**
 * The shelf: the computer's libraries, and whether the computer is there; a search over every library's papers at the
 * top, and the ways into 笔记 above the libraries.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ShelfScreen(s: Screen) {
    val state = s.state
    val error = s.keep("error") { Held<PeerError?>(null) }
    val list = s.keep("list") { LazyListState() }
    val scope = rememberCoroutineScope()
    var refreshing by remember { mutableStateOf(false) }
    // What the computer said last stays on show when it is away now.
    fun reload() = scope.launch {
        val failed = state.sayHello()
        error.value = if (failed != null && (state.hello == null || (failed.code != PeerError.Code.AWAY && failed.code != PeerError.Code.OFFLINE))) failed else null
        refreshing = false
    }
    LaunchedEffect(Unit) { if (state.hello == null) reload() }
    val query = s.keep("query") { Held("") }
    val held = s.keep("held") { Held<JsonElement?>(null) }
    val context = LocalContext.current

    Box(Modifier.fillMaxSize()) {
    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(R.string.libraries)) {
            IconButton(onClick = { s.nav.push(Route.Settings) }, modifier = Modifier.testTag("settings")) {
                Icon(Icons.Outlined.Settings, contentDescription = stringResource(R.string.settings))
            }
        }
        val hello = state.hello
        val failed = error.value
        if (hello != null) SearchField(query.value, { query.value = it }, stringResource(R.string.search_shelf), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        when {
            hello != null && query.value.isNotBlank() -> ShelfSearch(s, hello.libraries.list, query.value.trim())
            hello != null -> PullToRefreshBox(isRefreshing = refreshing, onRefresh = { refreshing = true; reload() }, modifier = Modifier.fillMaxSize()) {
                val libraries = hello.libraries.list
                LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = PaddingValues(bottom = ASK_ROOM)) {
                    item { UpdateNote(state, Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) }
                    item { NotesShortcuts(s) }
                    if (!s.peer.isDemo) item {
                        PresenceBadge(state.presence, hello.name.ifEmpty { state.pairing?.name ?: "" }, Modifier.padding(horizontal = 16.dp, vertical = 12.dp).testTag("presence"))
                    }
                    if (libraries.isEmpty()) item {
                        Empty(Icons.Outlined.CollectionsBookmark, stringResource(R.string.shelf_empty), stringResource(R.string.shelf_empty_why))
                    }
                    items(libraries, key = { it.at("id").text }) { library ->
                        LibraryRow(library, hold = { held.value = library }) { s.nav.push(Route.Library(library.at("id").text, library.at("name").text)) }
                        HorizontalDivider(Modifier.padding(start = 16.dp), color = wisp.line, thickness = 0.5.dp)
                    }
                    if (!s.peer.isDemo && (state.presence == Presence.AWAY || state.presence == Presence.OFFLINE)) item {
                        Text(stringResource(R.string.shelf_away), style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.padding(16.dp))
                    }
                }
            }
            failed != null -> Failed(failed) { error.value = null; reload() }
            else -> Loaded(Load.Loading, {}) {}
        }
    }
    // The shelf's button asks the library the person was last in, or the first.
    val libraries = state.hello?.libraries?.list.orEmpty()
    val ask = libraries.firstOrNull { it.at("id").text == LastLibrary.get(context) } ?: libraries.firstOrNull()
    if (ask != null && query.value.isBlank()) AskButton(s, AskTarget(ask.at("id").text, null, ask.at("name").text), Modifier.align(Alignment.BottomEnd))
    }
    held.value?.let { library -> LibraryActions(s, library) { held.value = null } }
}

/** The ways into 笔记 the shelf keeps at hand: every library's notes, or those of one kind. */
@Composable
private fun NotesShortcuts(s: Screen) {
    val tiles = listOf<Notebook.Kind?>(null, Notebook.Kind.NOTES, Notebook.Kind.HIGHLIGHTS, Notebook.Kind.COMMENTS)
    Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp).testTag("notes-shortcuts"), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        for (pair in tiles.chunked(2)) Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            for (kind in pair) {
                val label = stringResource(if (kind == null) R.string.notes_all else kindLabel(kind))
                Row(
                    Modifier.weight(1f).heightIn(min = 52.dp).background(wisp.bubble, RoundedCornerShape(12.dp)).clip(RoundedCornerShape(12.dp))
                        .clickable { s.nav.push(Route.Notes(null, null, "", kind?.key)) }.padding(horizontal = 12.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(if (kind == null) Icons.Outlined.Inbox else kindIcon(kind), contentDescription = null, tint = wisp.accent, modifier = Modifier.size(22.dp))
                    Spacer(Modifier.size(10.dp))
                    Text(label, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

/** The shelf searched: every library's papers that say the words, each library under a head of its own. */
@Composable
private fun ShelfSearch(s: Screen, libraries: List<JsonElement>, query: String) {
    class Found(val id: String, val name: String, val papers: List<JsonElement>, val total: Int)
    val load = s.keep("search") { Held<Load<List<Found>>>(Load.Loading) }
    val held = s.keep("paper-held") { Held<Pair<String, JsonElement>?>(null) }
    val retry = remember { mutableStateOf(0) }
    LaunchedEffect(query, retry.value) {
        load.value = Load.Loading
        delay(300)
        load(work = {
            // Each library is asked at once; one that fails is left out unless every one did.
            val asked = coroutineScope {
                libraries.map { library ->
                    async {
                        runCatching {
                            val answer = s.peer.call("list_papers", jsonOf("library" to library.at("id").text, "query" to query, "limit" to EACH)).json
                            Found(library.at("id").text, library.at("name").text, answer.at("papers").list, answer.at("total").int ?: 0)
                        }
                    }
                }.awaitAll()
            }
            val found = asked.mapNotNull { it.getOrNull() }
            if (found.isEmpty()) asked.firstNotNullOfOrNull { it.exceptionOrNull() }?.let { throw it }
            found
        })?.let { load.value = it }
    }
    Loaded(load.value, retry = { retry.value++ }) { found ->
        val hits = found.filter { it.papers.isNotEmpty() }
        if (hits.isEmpty()) Empty(Icons.Outlined.SearchOff, stringResource(R.string.search_nothing, query), null)
        else LazyColumn(Modifier.fillMaxSize().testTag("shelf-search")) {
            for (library in hits) {
                item(key = "head-" + library.id) { SectionHead(library.name) }
                items(library.papers, key = { library.id + "/" + it.at("id").text }) { paper ->
                    PaperRow(paper, hold = { held.value = library.id to paper }) { s.nav.push(Route.Paper(library.id, paper.at("id").text, paper.at("title").text)) }
                    HorizontalDivider(Modifier.padding(start = 16.dp), color = wisp.line, thickness = 0.5.dp)
                }
                if (library.total > library.papers.size) item(key = "more-" + library.id) {
                    Text(stringResource(R.string.shelf_more, library.name, library.total), style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp))
                }
            }
        }
    }
    held.value?.let { (library, paper) -> PaperActions(s, library, paper) { held.value = null } }
}

/** How many papers each library shows when the shelf is searched. */
private const val EACH = 20

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun LibraryRow(library: JsonElement, hold: () -> Unit, open: () -> Unit) {
    // At the large text sizes the count goes under the name rather than squeezing it.
    val large = LocalDensity.current.fontScale > 1.4f
    val papers = library.at("papers").int
    val haptics = LocalHapticFeedback.current
    Column(Modifier.fillMaxWidth().combinedClickable(onClick = open, onLongClick = { haptics.performHapticFeedback(HapticFeedbackType.LongPress); hold() }).padding(horizontal = 16.dp, vertical = 14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (large) {
            Text(library.at("name").text, style = MaterialTheme.typography.titleMedium)
            if (papers != null) Text(pluralStringResource(R.plurals.papers, papers, papers), style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
        } else {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(library.at("name").text, style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.size(8.dp))
                if (papers != null) Text(pluralStringResource(R.plurals.papers, papers, papers), style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
            }
        }
        val topic = library.at("topic").text
        if (topic.isNotEmpty()) Text(topic, style = MaterialTheme.typography.bodyMedium, color = wisp.muted, maxLines = if (large) 5 else 2, overflow = TextOverflow.Ellipsis)
    }
}
