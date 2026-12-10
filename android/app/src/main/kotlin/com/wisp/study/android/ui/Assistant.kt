package com.wisp.study.android.ui

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.EditNote
import androidx.compose.material.icons.outlined.PanTool
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material.icons.rounded.Stop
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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import com.wisp.study.android.Quoting
import com.wisp.study.android.cuts
import com.wisp.study.android.passages
import com.wisp.study.remote.AskEvent
import com.wisp.study.remote.Cut
import com.wisp.study.remote.Passage
import com.wisp.study.remote.Asking
import com.wisp.study.remote.OpenLink
import com.wisp.study.remote.Peer
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.Presence
import com.wisp.study.remote.Question
import com.wisp.study.remote.ToolState
import com.wisp.study.remote.demo.DemoScript
import com.wisp.study.remote.jsonOf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import java.util.UUID

/** One turn of a conversation as the phone draws it. */
data class Turn(
    val question: String,
    /** What went with the question: passages quoted and pieces cut out of the paper's PDF. */
    val passages: List<Passage> = emptyList(),
    val cuts: List<Cut> = emptyList(),
    val tools: List<Tool> = emptyList(),
    val answer: String = "",
    val done: Boolean = false,
    val stopped: Boolean = false,
    val failure: String? = null,
    val key: String = UUID.randomUUID().toString(),
) {
    data class Tool(val id: String, val name: String, val title: String, val state: ToolState)
}

/**
 * A conversation with the computer's assistant while its screen is on the stack: the turns, the answer coming in,
 * and the conversation's id once the computer gave one. Going to a cited page and back leaves it running.
 */
class Chat(private val peer: Peer, private val scope: CoroutineScope, val library: String, val paper: String?, conversation: String?, private val started: (String) -> Unit = {}) {
    var conversation: String? = conversation; private set
    val turns = mutableStateListOf<Turn>()
    var asking by mutableStateOf<Asking?>(null); private set
    /** The earlier turns of a conversation gone on with: loading, loaded or why not. */
    var earlier by mutableStateOf<Load<Unit>?>(if (conversation == null) null else Load.Loading); private set
    var text by mutableStateOf("")
    private var running: Job? = null

    init {
        if (conversation != null) scope.launch {
            val loaded = load { turnsOf(peer.call("read_conversation", jsonOf("library" to library, "id" to conversation, "maxChars" to 100000)).json) }
            when (loaded) {
                is Load.Loaded -> { if (turns.isEmpty()) turns.addAll(loaded.value); earlier = Load.Loaded(Unit) }
                is Load.Failed -> earlier = loaded
                else -> {}
            }
        }
    }

    /** Asks [question] with what was [given] from the paper's PDF, which may go without words. */
    fun ask(question: String, awayWords: String, given: List<Quoting.Chip> = emptyList()) {
        val text = question.trim()
        if ((text.isEmpty() && given.isEmpty()) || asking != null) return
        this.text = ""
        turns += Turn(text, given.passages, given.cuts)
        val index = turns.size - 1
        val asking = peer.ask(Question(library, paper, conversation, text, given.passages, given.cuts))
        this.asking = asking
        running = scope.launch {
            fun change(update: (Turn) -> Turn) { if (index < turns.size) turns[index] = update(turns[index]) }
            try {
                asking.events.collect { event ->
                    when (event) {
                        is AskEvent.Started -> if (event.conversation.isNotEmpty()) { conversation = event.conversation; started(event.conversation) }
                        is AskEvent.Text -> change { it.copy(answer = it.answer + event.add) }
                        is AskEvent.Tool -> change { turn ->
                            val at = turn.tools.indexOfFirst { it.id == event.call }
                            if (at >= 0) turn.copy(tools = turn.tools.toMutableList().also { it[at] = it[at].copy(state = event.state) })
                            else turn.copy(tools = turn.tools + Turn.Tool(event.call, event.name, event.title, event.state))
                        }
                        is AskEvent.Done -> {
                            if (event.conversation.isNotEmpty()) conversation = event.conversation
                            change { it.copy(answer = event.shown.ifEmpty { it.answer }, stopped = event.stopped, done = true) }
                        }
                        is AskEvent.Failed -> change { it.copy(failure = event.error.said ?: awayWords, done = true) }
                    }
                }
            } catch (e: PeerError) {
                change { it.copy(failure = e.said ?: awayWords, done = true) }
            } finally {
                change { if (it.done) it else it.copy(done = true, failure = if (it.answer.isEmpty()) awayWords else it.failure) }
                this@Chat.asking = null
            }
        }
    }

    /** A question that could not go, shown with why; its words stay in the box. */
    fun refuse(question: String, why: String) {
        turns += Turn(question.trim(), done = true, failure = why)
    }

    fun stop() {
        val asking = asking ?: return
        scope.launch { runCatching { peer.stop(asking.id) } }
    }

    fun newConversation() {
        if (asking != null) return
        turns.clear()
        conversation = null
        earlier = null
    }

    fun close() { running?.cancel() }
}

/**
 * The assistant of a library or of a paper: the question in a grey bubble, tool lines folded, the answer drawn from
 * Markdown, one composer at the bottom. It runs on the computer; the phone shows it.
 */
@Composable
fun AssistantScreen(s: Screen, route: Route.Assistant) {
    val chat = s.keep("chat") { Chat(s.peer, s.state.scope, route.library, route.paper, route.conversation) { s.state.notices.showing = it }.also { s.entry.closers += it::close } }
    val list = s.keep("list") { LazyListState() }
    val keyboard = LocalSoftwareKeyboardController.current
    val focus = LocalFocusManager.current
    val away = stringResource(R.string.error_away)
    val follow = rememberFollow(s.nav)
    val quoting = s.state.quoting
    /** What waits at this paper's box, put there from its PDF. */
    val chips = route.paper?.let { quoting.chips(route.library, it) }.orEmpty()
    val notYet = stringResource(R.string.computer_not_yet)
    val tooOld = stringResource(R.string.computer_too_old)
    fun ask(text: String) {
        if (text.isBlank() && chips.isEmpty()) return
        keyboard?.hide()
        focus.clearFocus()
        // A computer of an earlier build would pass the passages and pictures over without a word: they stay at the box.
        if (chips.isNotEmpty() && s.state.takes == null) { chat.refuse(text, if (s.state.hello == null) notYet else tooOld); return }
        if (chat.asking != null) return
        chat.ask(text, away, route.paper?.let { quoting.take(route.library, it) }.orEmpty())
    }
    // A quick question is sent once, as the conversation opens; not again on coming back to it.
    val quick = s.keep("quick") { Held(route.ask) }
    LaunchedEffect(Unit) { quick.value?.let { quick.value = null; ask(it) } }
    // The newest of the conversation stays in view while it comes in, unless the person scrolled up to read.
    var stick by remember { mutableStateOf(true) }
    LaunchedEffect(list) {
        snapshotFlow { list.isScrollInProgress to list.canScrollForward }.distinctUntilChanged().collect { (scrolling, more) -> if (scrolling) stick = !more }
    }
    LaunchedEffect(chat.turns.size) {
        if (chat.turns.isEmpty()) return@LaunchedEffect
        stick = true
        list.animateScrollToItem(list.layoutInfo.totalItemsCount.coerceAtLeast(1) - 1)
    }
    // Whatever grows the end (more text, a tool line, an answer's page measuring itself) is followed while it sticks.
    LaunchedEffect(chat) {
        snapshotFlow { stick && chat.turns.isNotEmpty() && list.canScrollForward && !list.isScrollInProgress }.collect { go ->
            if (go) list.scrollToItem(list.layoutInfo.totalItemsCount.coerceAtLeast(1) - 1, Int.MAX_VALUE / 4)
        }
    }

    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(if (route.paper == null) R.string.assistant else R.string.ask_paper), subtitle = route.title, onBack = s.back) {
            IconButton(onClick = chat::newConversation, enabled = chat.turns.isNotEmpty() && chat.asking == null, modifier = Modifier.testTag("new-conversation")) {
                Icon(Icons.Outlined.EditNote, contentDescription = stringResource(R.string.new_conversation))
            }
        }
        LazyColumn(Modifier.weight(1f).fillMaxWidth().testTag("conversation"), state = list, contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 12.dp), verticalArrangement = Arrangement.spacedBy(18.dp)) {
            (chat.earlier as? Load.Failed)?.let { failed -> item { Text(wordsOf(failed.error), style = MaterialTheme.typography.bodySmall, color = wisp.muted) } }
            if (chat.earlier is Load.Loading) item { Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp) } }
            if (chat.turns.isEmpty() && chat.earlier == null) item { Opening(route.paper != null, s.peer.isDemo, ::ask) }
            items(chat.turns, key = { it.key }) { turn -> TurnView(turn, follow) }
        }
        Composer(
            text = chat.text, onText = { chat.text = it }, answering = chat.asking != null,
            away = !s.peer.isDemo && (s.state.presence == Presence.AWAY || s.state.presence == Presence.OFFLINE),
            send = { ask(chat.text) }, stop = chat::stop, given = chips.isNotEmpty(),
        ) {
            val paper = route.paper
            if (chips.isNotEmpty() && paper != null) QuoteChips(chips) { quoting.remove(it, route.library, paper) }
        }
    }
}

@Composable
private fun wordsOf(error: PeerError) = words(error)

/** What an empty conversation says, and in the demo the questions it knows. */
@Composable
private fun Opening(paper: Boolean, demo: Boolean, ask: (String) -> Unit) {
    val chinese = LocalConfiguration.current.locales[0].language == "zh"
    Column(Modifier.padding(top = 8.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(stringResource(if (paper) R.string.opening_paper else R.string.opening_library), style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
        if (demo) for (question in DemoScript.suggestions(chinese)) {
            Text(
                question, style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.border(0.5.dp, wisp.line, RoundedCornerShape(12.dp)).clickable { ask(question) }.padding(horizontal = 12.dp, vertical = 8.dp).testTag("suggestion"),
            )
        }
    }
}

@Composable
fun TurnView(turn: Turn, follow: (String) -> Unit) {
    val asked = stringResource(R.string.asked, turn.question)
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        val given = turn.passages.isNotEmpty() || turn.cuts.isNotEmpty()
        if (turn.question.isNotEmpty() || given) Row(Modifier.fillMaxWidth()) {
            Spacer(Modifier.weight(1f).widthIn(min = 48.dp))
            Column(Modifier.widthIn(max = 520.dp).background(wisp.bubble, RoundedCornerShape(18.dp)).padding(horizontal = 14.dp, vertical = 9.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (given) GivenView(turn.passages, turn.cuts)
                if (turn.question.isNotEmpty()) SelectionContainer(Modifier.semantics { contentDescription = asked }) {
                    Text(turn.question, style = MaterialTheme.typography.bodyLarge)
                }
            }
        }
        if (turn.tools.isNotEmpty()) ToolLines(turn.tools)
        if (turn.answer.isNotEmpty()) AnswerView(turn.answer, coming = !turn.done, onLink = follow, modifier = Modifier.testTag("answer"))
        else if (!turn.done) {
            val answering = stringResource(R.string.answering)
            CircularProgressIndicator(Modifier.size(18.dp).semantics { contentDescription = answering }, strokeWidth = 2.dp)
        }
        if (turn.stopped) Text(stringResource(R.string.stopped), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
        turn.failure?.let { failure ->
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Outlined.WarningAmber, contentDescription = null, tint = wisp.gone, modifier = Modifier.size(16.dp))
                Spacer(Modifier.size(6.dp))
                Text(failure, style = MaterialTheme.typography.bodySmall, color = wisp.gone)
            }
        }
    }
}

/** The tool calls of an answer, folded into one line; opened, a line each. */
@Composable
private fun ToolLines(tools: List<Turn.Tool>) {
    var open by remember { mutableStateOf(false) }
    val turn by animateFloatAsState(if (open) 90f else 0f, label = "chevron")
    val summaryState = when {
        tools.any { it.state == ToolState.RUNNING } -> ToolState.RUNNING
        tools.any { it.state == ToolState.FAILED } -> ToolState.FAILED
        tools.any { it.state == ToolState.REFUSED } -> ToolState.REFUSED
        else -> ToolState.DONE
    }
    val last = tools.last().let { it.title.ifEmpty { it.name } }
    Column(Modifier.animateContentSize(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(Modifier.clickable { open = !open }.padding(vertical = 2.dp).testTag("tool-lines"), verticalAlignment = Alignment.CenterVertically) {
            ToolMark(summaryState)
            Spacer(Modifier.size(6.dp))
            Text(if (tools.size == 1) last else pluralStringResource(R.plurals.tool_steps, tools.size, last, tools.size), style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, contentDescription = stringResource(if (open) R.string.fold_tools else R.string.unfold_tools), tint = wisp.muted, modifier = Modifier.size(16.dp).rotate(turn))
        }
        if (open) for (tool in tools) Row(Modifier.padding(start = 18.dp), verticalAlignment = Alignment.CenterVertically) {
            ToolMark(tool.state)
            Spacer(Modifier.size(6.dp))
            Text(tool.title.ifEmpty { tool.name }, style = MaterialTheme.typography.bodySmall, color = wisp.muted)
            if (tool.state == ToolState.REFUSED) Text("  " + stringResource(R.string.agree_on_computer), style = MaterialTheme.typography.bodySmall, color = wisp.warn)
        }
    }
}

@Composable
private fun ToolMark(state: ToolState) {
    when (state) {
        ToolState.RUNNING -> CircularProgressIndicator(Modifier.size(12.dp), strokeWidth = 1.5.dp, color = wisp.muted)
        ToolState.DONE -> Icon(Icons.Outlined.Check, contentDescription = stringResource(R.string.tool_done), tint = wisp.muted, modifier = Modifier.size(14.dp))
        ToolState.FAILED -> Icon(Icons.Outlined.Close, contentDescription = stringResource(R.string.tool_failed), tint = wisp.gone, modifier = Modifier.size(14.dp))
        ToolState.REFUSED -> Icon(Icons.Outlined.PanTool, contentDescription = stringResource(R.string.tool_refused), tint = wisp.warn, modifier = Modifier.size(14.dp))
    }
}

/** The one composer card at the bottom: what goes with the question ([chips]), the question, and send or stop; [given] lets it go without words. */
@Composable
private fun Composer(text: String, onText: (String) -> Unit, answering: Boolean, away: Boolean, send: () -> Unit, stop: () -> Unit, given: Boolean = false, chips: @Composable () -> Unit = {}) {
    Column(Modifier.fillMaxWidth().background(wisp.ground)) {
        HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
        Column(Modifier.padding(start = 12.dp, end = 12.dp, top = 6.dp, bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            if (away) Text(stringResource(R.string.composer_away), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
            chips()
            Row(
                Modifier.fillMaxWidth().background(wisp.sheet, RoundedCornerShape(22.dp)).border(0.5.dp, wisp.line, RoundedCornerShape(22.dp)).padding(start = 14.dp, end = 6.dp, top = 4.dp, bottom = 4.dp),
                verticalAlignment = Alignment.Bottom,
            ) {
                Box(Modifier.weight(1f).heightIn(min = 40.dp).padding(vertical = 9.dp), contentAlignment = Alignment.CenterStart) {
                    if (text.isEmpty()) Text(stringResource(R.string.ask_something), style = MaterialTheme.typography.bodyLarge, color = wisp.muted)
                    BasicTextField(
                        value = text, onValueChange = onText, maxLines = 6,
                        textStyle = MaterialTheme.typography.bodyLarge.copy(color = wisp.ink), cursorBrush = SolidColor(wisp.accent),
                        modifier = Modifier.fillMaxWidth().testTag("question"),
                    )
                }
                Spacer(Modifier.size(8.dp))
                val blank = text.isBlank() && !given
                if (answering) {
                    IconButton(onClick = stop, modifier = Modifier.size(40.dp).testTag("stop")) {
                        Box(Modifier.size(34.dp).background(wisp.ink, CircleShape), contentAlignment = Alignment.Center) {
                            Icon(Icons.Rounded.Stop, contentDescription = stringResource(R.string.stop), tint = wisp.ground, modifier = Modifier.size(20.dp))
                        }
                    }
                } else {
                    IconButton(onClick = send, enabled = !blank, modifier = Modifier.size(40.dp).testTag("send")) {
                        Box(Modifier.size(34.dp).background(if (blank) wisp.line else wisp.accent, CircleShape), contentAlignment = Alignment.Center) {
                            Icon(Icons.Outlined.ArrowUpward, contentDescription = stringResource(R.string.send), tint = if (blank) wisp.muted else androidx.compose.ui.graphics.Color.White, modifier = Modifier.size(20.dp))
                        }
                    }
                }
            }
        }
    }
}

/**
 * What a link touched in an answer does: a citation opens the paper at its page; any other address is offered to the
 * system only after a yes, since a model wrote it.
 */
@Composable
fun rememberFollow(nav: Nav): (String) -> Unit {
    val context = LocalContext.current
    var outside by remember { mutableStateOf<String?>(null) }
    outside?.let { address ->
        AlertDialog(
            onDismissRequest = { outside = null },
            title = { Text(stringResource(R.string.open_address_title)) },
            text = { Text(address, style = MaterialTheme.typography.bodySmall) },
            confirmButton = {
                TextButton(onClick = {
                    outside = null
                    runCatching { context.startActivity(android.content.Intent(android.content.Intent.ACTION_VIEW, android.net.Uri.parse(address))) }
                }) { Text(stringResource(R.string.open)) }
            },
            dismissButton = { TextButton(onClick = { outside = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
    return remember(nav) {
        { address ->
            val link = OpenLink.parse(address)
            val scheme = address.substringBefore(':', "").lowercase()
            when {
                link != null -> nav.open(link)
                scheme == "https" || scheme == "http" -> outside = address
            }
        }
    }
}
