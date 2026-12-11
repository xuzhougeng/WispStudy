package com.wisp.study.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Reply
import androidx.compose.material.icons.outlined.Forum
import androidx.compose.material.icons.outlined.SearchOff
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import com.wisp.study.remote.Passage
import com.wisp.study.remote.at
import com.wisp.study.remote.int
import com.wisp.study.remote.jsonOf
import com.wisp.study.remote.list
import com.wisp.study.remote.str
import com.wisp.study.remote.text
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement

/** 历史 of a library or of a paper: its saved conversations, the latest first (`list_note_sources`), and a search in them. */
@Composable
fun HistoryScreen(s: Screen, route: Route.History) {
    val load = s.keep("load") { Held<Load<List<JsonElement>>>(Load.Loading) }
    val query = s.keep("query") { Held("") }
    val found = s.keep("found") { Held<Load<List<JsonElement>>?>(null) }
    val list = s.keep("list") { LazyListState() }
    val retry = s.keep("retry") { Held(0) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(retry.value) {
        if (retry.value == 0 && load.value is Load.Loaded) return@LaunchedEffect
        if (retry.value > 0) load.value = Load.Loading
        val args = jsonOf("library" to route.library, "paperId" to route.paper).let { if (route.paper == null) jsonOf("library" to route.library) else it }
        load { s.peer.call("list_note_sources", args).json.at("conversations").list }?.let { load.value = it }
    }
    fun search() {
        val text = query.value.trim()
        if (text.isEmpty()) return
        found.value = Load.Loading
        scope.launch { load { s.peer.call("search_conversations", jsonOf("library" to route.library, "query" to text)).json.at("conversations").list }?.let { found.value = it } }
    }
    LaunchedEffect(query.value) { if (query.value.isEmpty()) found.value = null }

    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(R.string.history), subtitle = route.title, onBack = s.back)
        SearchField(query.value, { query.value = it }, stringResource(R.string.search_conversations), Modifier.padding(horizontal = 16.dp, vertical = 8.dp), onSubmit = ::search)
        val hits = found.value
        if (hits != null && query.value.isNotEmpty()) {
            Loaded(hits, retry = ::search) { conversations ->
                if (conversations.isEmpty()) Empty(Icons.Outlined.SearchOff, stringResource(R.string.search_nothing, query.value), null)
                else LazyColumn(Modifier.fillMaxSize()) {
                    items(conversations) { hit ->
                        Column(Modifier.fillMaxWidth().clickable { s.open(Route.Conversation(route.library, hit.at("id").text, route.paper)) }.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(hit.at("title").text, style = MaterialTheme.typography.bodyLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text(hit.at("excerpt").text, style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 3, overflow = TextOverflow.Ellipsis)
                        }
                        HorizontalDivider(Modifier.padding(start = 16.dp), color = wisp.line, thickness = 0.5.dp)
                    }
                }
            }
        } else {
            Loaded(load.value, retry = { retry.value++ }) { conversations ->
                if (conversations.isEmpty()) Empty(Icons.Outlined.Forum, stringResource(R.string.no_conversations), stringResource(if (route.paper == null) R.string.no_conversations_library else R.string.no_conversations_paper))
                else LazyColumn(Modifier.fillMaxSize().testTag("history-list"), state = list) {
                    items(conversations) { conversation ->
                        ConversationRow(conversation) { s.open(Route.Conversation(route.library, conversation.at("id").text, route.paper)) }
                    }
                }
            }
        }
    }
}

/**
 * An earlier conversation, read as it was saved: each answer drawn from its `shown` text, so its citations open the
 * paper at the page as a new answer's do. 接着问 goes on with it in the assistant.
 */
@Composable
fun ConversationScreen(s: Screen, route: Route.Conversation) {
    val load = s.keep("load") { Held<Load<JsonElement>>(Load.Loading) }
    val list = s.keep("list") { LazyListState() }
    val retry = s.keep("retry") { Held(0) }
    LaunchedEffect(retry.value) {
        if (retry.value == 0 && load.value is Load.Loaded) return@LaunchedEffect
        if (retry.value > 0) load.value = Load.Loading
        load { s.peer.call("read_conversation", jsonOf("library" to route.library, "id" to route.id, "maxChars" to 100000)).json }?.let { load.value = it }
    }
    // The computer said this conversation has more: read again, keeping what is shown until the new one came.
    val freshened = s.state.notices.freshened
    LaunchedEffect(freshened) {
        if (freshened?.conversation != route.id) return@LaunchedEffect
        load { s.peer.call("read_conversation", jsonOf("library" to route.library, "id" to route.id, "maxChars" to 100000)).json }?.let { if (it is Load.Loaded) load.value = it }
    }
    val follow = rememberFollow(s.nav)
    Column(Modifier.fillMaxSize()) {
        Bar(load.value.loaded?.at("title")?.text ?: "", onBack = s.back)
        Loaded(load.value, retry = { retry.value++ }) { answer ->
            val turns = turnsOf(answer)
            Box(Modifier.weight(1f)) {
                LazyColumn(Modifier.fillMaxSize(), state = list, contentPadding = androidx.compose.foundation.layout.PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
                    item {
                        Text(shownDate(answer.at("updatedAt").text), style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.fillMaxWidth(), textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                    }
                    val omitted = answer.at("omitted").list.size
                    if (omitted > 0) item { Text(stringResource(R.string.omitted_questions, omitted), style = MaterialTheme.typography.bodySmall, color = wisp.muted) }
                    items(turns, key = { it.key }) { turn -> TurnView(turn, follow) }
                }
            }
            Column {
                HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
                Button(
                    onClick = { s.open(Route.Assistant(route.library, answer.at("about").at("paperId").str ?: route.paper, route.id, answer.at("title").text)) },
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).heightIn(min = 48.dp).testTag("go-on"),
                    shape = RoundedCornerShape(14.dp),
                ) {
                    Icon(Icons.AutoMirrored.Outlined.Reply, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.size(8.dp))
                    Text(stringResource(R.string.go_on))
                }
            }
        }
    }
}

/**
 * The turns of `read_conversation`'s messages: a question, the tool lines under it, its answer as `shown`. A question that
 * quoted the PDF (引用给助手) has its passages drawn as they were when it was asked, apart from its words (`quotes`,
 * `words`); a computer of an earlier build sends neither, and the question is its text.
 */
fun turnsOf(answer: JsonElement): List<Turn> {
    val turns = mutableListOf<Turn>()
    for (message in answer.at("messages").list) {
        when (message.at("role").text) {
            "user" -> {
                val quotes = message.at("quotes").list.map { Passage(it.at("text").text, it.at("page").int ?: 1, it.at("last").int ?: it.at("page").int ?: 1) }
                turns += Turn(question = if (quotes.isEmpty()) message.at("text").text else message.at("words").text, passages = quotes, done = true)
            }
            "tool" -> {
                val last = turns.lastOrNull() ?: continue
                val name = message.at("name").text
                turns[turns.size - 1] = last.copy(tools = last.tools + Turn.Tool("${last.tools.size}", name, message.at("title").str ?: message.at("text").str ?: name, com.wisp.study.remote.ToolState.DONE))
            }
            "assistant" -> {
                val text = message.at("shown").str ?: message.at("text").text
                if (turns.isEmpty()) turns += Turn(question = "", done = true)
                val last = turns.last()
                turns[turns.size - 1] = last.copy(answer = if (last.answer.isEmpty()) text else last.answer + "\n\n" + text)
            }
        }
    }
    return turns
}
