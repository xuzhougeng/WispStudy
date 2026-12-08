package com.wisp.study.android.ui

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

/** The shelf: the computer's libraries, and whether the computer is there. */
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

    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(R.string.libraries)) {
            IconButton(onClick = { s.nav.push(Route.Settings) }, modifier = Modifier.testTag("settings")) {
                Icon(Icons.Outlined.Settings, contentDescription = stringResource(R.string.settings))
            }
        }
        val hello = state.hello
        val failed = error.value
        when {
            hello != null -> PullToRefreshBox(isRefreshing = refreshing, onRefresh = { refreshing = true; reload() }, modifier = Modifier.fillMaxSize()) {
                val libraries = hello.libraries.list
                LazyColumn(Modifier.fillMaxSize(), state = list) {
                    item { UpdateNote(state, Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) }
                    if (!s.peer.isDemo) item {
                        PresenceBadge(state.presence, hello.name.ifEmpty { state.pairing?.name ?: "" }, Modifier.padding(horizontal = 16.dp, vertical = 12.dp).testTag("presence"))
                    }
                    if (libraries.isEmpty()) item {
                        Empty(Icons.Outlined.CollectionsBookmark, stringResource(R.string.shelf_empty), stringResource(R.string.shelf_empty_why))
                    }
                    items(libraries, key = { it.at("id").text }) { library ->
                        LibraryRow(library) { s.nav.push(Route.Library(library.at("id").text, library.at("name").text)) }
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
}

@Composable
private fun LibraryRow(library: JsonElement, open: () -> Unit) {
    // At the large text sizes the count goes under the name rather than squeezing it.
    val large = LocalDensity.current.fontScale > 1.4f
    val papers = library.at("papers").int
    Column(Modifier.fillMaxWidth().clickable(onClick = open).padding(horizontal = 16.dp, vertical = 14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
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
