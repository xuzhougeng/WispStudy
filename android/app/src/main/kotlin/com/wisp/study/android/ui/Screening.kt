package com.wisp.study.android.ui

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.automirrored.outlined.Undo
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.FilterList
import androidx.compose.material.icons.outlined.QuestionMark
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import com.wisp.study.remote.Screening
import com.wisp.study.remote.at
import com.wisp.study.remote.double
import com.wisp.study.remote.int
import com.wisp.study.remote.isNull
import com.wisp.study.remote.text
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement
import kotlin.math.abs
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * 筛选 on the phone, the iPhone's `ScreeningView`: the queue a paper at a time, decided by the three buttons or a swipe
 * (right 纳入, left 排除), with the assistant's suggestion over the paper. The model is [Screening] in `remote`; it runs
 * in the app's scope, so decisions made just before leaving still go.
 */
@Composable
fun ScreeningScreen(s: Screen, route: Route.Screening) {
    val screening = s.keep("screening") { Screening.of(route.library, s.peer, s.state.scope).also { m -> s.state.scope.launch { m.start() } } }
    val state by screening.state.collectAsState()
    val scope = s.state.scope
    val haptics = LocalHapticFeedback.current
    val decide: (String) -> Unit = { status -> haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove); screening.decide(status) }
    var menu by remember { mutableStateOf(false) }

    Column(Modifier.fillMaxSize().background(wisp.ground)) {
        Bar(stringResource(R.string.screening), route.title, onBack = s.back) {
            if (!state.loading && state.error == null) {
                IconButton(
                    onClick = { scope.launch { screening.undo() } }, enabled = state.canUndo,
                    modifier = Modifier.testTag("screen-undo"),
                ) { Icon(Icons.AutoMirrored.Outlined.Undo, contentDescription = stringResource(R.string.screen_undo)) }
                Box {
                    IconButton(onClick = { menu = true }, modifier = Modifier.testTag("screen-filter")) {
                        Icon(Icons.Outlined.FilterList, contentDescription = stringResource(R.string.screen_filter), tint = if (state.group.isEmpty()) wisp.ink else wisp.accent)
                    }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        for (group in Screening.GROUPS.filter { it.isEmpty() || (state.counts[it] ?: 0) > 0 || it == state.group }) {
                            val label = stringResource(groupLabel(group))
                            DropdownMenuItem(
                                text = { Text(if (group.isEmpty()) label else "$label  ${state.counts[group] ?: 0}") },
                                leadingIcon = { if (group == state.group) Icon(Icons.Outlined.Check, contentDescription = null) else Spacer(Modifier.size(24.dp)) },
                                onClick = { menu = false; scope.launch { screening.show(group) } },
                            )
                        }
                    }
                }
            }
        }
        when {
            state.loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(28.dp), strokeWidth = 2.5.dp) }
            state.error != null -> Failed(state.error!!, retry = { scope.launch { screening.retry() } })
            else -> {
                Header(state)
                val paper = state.current
                if (paper != null) {
                    androidx.compose.runtime.key(paper.at("id").text) {
                        Card(paper, Modifier.weight(1f), decide) { s.open(Route.Paper(route.library, paper.at("id").text, paper.at("title").text)) }
                    }
                    Buttons(paper, decide)
                } else if (state.ended) {
                    Finished(state) { scope.launch { screening.show("") } }
                } else {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(28.dp), strokeWidth = 2.5.dp) }
                }
            }
        }
    }
}

@Composable
private fun Header(state: Screening.State) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            val left = if (state.group.isEmpty()) stringResource(R.string.screen_left, state.total)
            else stringResource(R.string.screen_left_part, state.counts[state.group] ?: 0, state.total)
            val decided = if (state.decided.isEmpty()) "" else stringResource(R.string.screen_decided_now, state.decided.size)
            val muted = wisp.muted
            // One text, so that the two parts wrap as a sentence does at a large type or in English.
            val line = buildAnnotatedString {
                withStyle(SpanStyle(fontWeight = FontWeight.Medium)) { append(left) }
                if (decided.isNotEmpty()) withStyle(SpanStyle(color = muted)) { append(" "); append(decided) }
            }
            Text(line, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
            if (state.sending) CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 1.5.dp)
        }
        if (state.goal.isNotEmpty()) Text(stringResource(R.string.screen_goal, state.goal), style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 2, overflow = TextOverflow.Ellipsis)
        // A weak network: the decisions wait on the phone and are sent again; deciding goes on.
        if (state.retrying != null && state.unsent > 0) {
            Text(
                pluralStringResource(R.plurals.screen_retrying, state.unsent, state.unsent), style = MaterialTheme.typography.bodySmall, color = wisp.muted,
                modifier = Modifier.testTag("screen-retrying"),
            )
        }
        val failure = state.failure
        if (failure != null || state.changedSince) {
            Row(Modifier.testTag("screen-failure"), verticalAlignment = Alignment.Top) {
                Icon(Icons.Outlined.WarningAmber, contentDescription = null, tint = wisp.away, modifier = Modifier.size(16.dp).padding(top = 1.dp))
                Spacer(Modifier.width(6.dp))
                Text(if (failure != null) words(failure) else stringResource(R.string.screen_changed_since), style = MaterialTheme.typography.bodySmall, color = wisp.away)
            }
        }
    }
}

/** The colour of a decision: green, orange, red. */
@Composable
private fun tint(status: String): Color = when (status) {
    "included" -> wisp.here
    "uncertain" -> wisp.away
    "irrelevant" -> wisp.gone
    else -> wisp.muted
}

/** Text on a decision's colour. */
@Composable
private fun onTint(): Color = if (wisp.dark) Color(0xFF161514) else Color.White

/** The paper on show: the suggestion, the paper, its abstract; dragged across, it decides. */
@Composable
private fun Card(paper: JsonElement, modifier: Modifier, decide: (String) -> Unit, open: () -> Unit) {
    val scope = rememberCoroutineScope()
    val reach = with(LocalDensity.current) { 110.dp.toPx() }
    val drag = remember { Animatable(0f) }
    val dragState = rememberDraggableState { delta -> scope.launch { drag.snapTo(drag.value + delta) } }
    BoxWithConstraints(modifier.fillMaxWidth().padding(horizontal = 12.dp), contentAlignment = Alignment.TopCenter) {
        val away = constraints.maxWidth.toFloat() * 1.2f
        val across = drag.value
        val strength = min(abs(across) / reach, 1f)
        val right = across > 0
        val mark = tint(if (right) "included" else "irrelevant")
        Box(
            Modifier.widthIn(max = 640.dp).fillMaxWidth().fillMaxHeight()
                .graphicsLayer { translationX = across; rotationZ = across / 40f / density; transformOrigin = TransformOrigin(0.5f, 1f) }
                .draggable(
                    dragState, Orientation.Horizontal,
                    onDragStopped = {
                        val went = drag.value
                        if (abs(went) > reach) {
                            drag.animateTo(if (went > 0) away else -away, tween(150))
                            decide(if (went > 0) "included" else "irrelevant")
                        } else {
                            drag.animateTo(0f, spring())
                        }
                    },
                )
                .background(wisp.sheet, RoundedCornerShape(14.dp))
                .then(if (strength > 0.05f) Modifier.border(3.dp, mark.copy(alpha = strength), RoundedCornerShape(14.dp)) else Modifier),
        ) {
            SelectionContainer {
                Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                    Suggestion(paper)
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text(paper.at("title").text.ifEmpty { stringResource(R.string.untitled) }, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold, modifier = Modifier.testTag("screen-title"))
                        val authors = paper.at("authors").text
                        if (authors.isNotEmpty()) Text(authors, style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 3, overflow = TextOverflow.Ellipsis)
                        val byline = listOf(paper.at("journal").text, paper.at("year").int?.toString() ?: "").filter { it.isNotEmpty() }.joinToString(" · ")
                        if (byline.isNotEmpty()) Text(byline, style = MaterialTheme.typography.bodySmall, color = wisp.muted)
                    }
                    val abstract = paper.at("abstract").text
                    if (abstract.isEmpty()) Text(stringResource(R.string.screen_no_abstract), style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
                    else Text(abstract, style = MaterialTheme.typography.bodyMedium.copy(lineHeight = MaterialTheme.typography.bodyMedium.lineHeight * 1.15f))
                    Row(Modifier.clickable(onClick = open).padding(vertical = 6.dp).testTag("screen-open"), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.AutoMirrored.Outlined.OpenInNew, contentDescription = null, tint = wisp.accent, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text(stringResource(if (paper.at("fulltext").text == "stored") R.string.screen_open_pdf else R.string.screen_open), style = MaterialTheme.typography.bodySmall, color = wisp.accent)
                    }
                }
            }
            if (strength > 0.05f) {
                Text(
                    stringResource(if (right) R.string.screen_include else R.string.screen_exclude),
                    style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = onTint(),
                    modifier = Modifier.align(if (right) Alignment.TopStart else Alignment.TopEnd).padding(12.dp)
                        .graphicsLayer { alpha = strength }.background(mark, RoundedCornerShape(50)).padding(horizontal = 10.dp, vertical = 4.dp),
                )
            }
        }
    }
}

/** What the assistant suggested, and why; or that it has not judged the paper. */
@Composable
private fun Suggestion(paper: JsonElement) {
    val s = paper.at("suggestion")
    if (s.isNull) {
        Text(stringResource(R.string.screen_no_suggestion), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
        return
    }
    val verdict = s.at("verdict").text
    Column(
        Modifier.fillMaxWidth().background(wisp.bubble.copy(alpha = 0.6f), RoundedCornerShape(10.dp)).padding(12.dp).testTag("screen-suggestion"),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Outlined.AutoAwesome, contentDescription = null, tint = wisp.accent, modifier = Modifier.size(16.dp))
            Labels.screening(verdict)?.let { label ->
                Spacer(Modifier.width(6.dp))
                Text(
                    stringResource(label), style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold, color = tint(verdict),
                    modifier = Modifier.background(tint(verdict).copy(alpha = 0.14f), RoundedCornerShape(50)).padding(horizontal = 8.dp, vertical = 2.dp),
                )
            }
            Spacer(Modifier.width(6.dp))
            Text(facts(s), style = MaterialTheme.typography.labelSmall, color = wisp.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        val group = paper.at("group").text
        val mine = Labels.screening(paper.at("screening").text)
        if (group == "differs" && mine != null) Text(stringResource(R.string.screen_differs, stringResource(mine)), style = MaterialTheme.typography.labelMedium, color = wisp.away)
        else if (group == "stale") Text(stringResource(R.string.screen_stale), style = MaterialTheme.typography.labelMedium, color = wisp.muted)
        val reason = s.at("reason").text
        if (reason.isNotEmpty()) Text(reason, style = MaterialTheme.typography.bodyMedium)
        val excerpt = s.at("excerpt").text
        if (excerpt.isNotEmpty()) Row(Modifier.height(IntrinsicSize.Min)) {
            Box(Modifier.width(3.dp).fillMaxHeight().background(wisp.line))
            Spacer(Modifier.width(10.dp))
            Text(excerpt, style = MaterialTheme.typography.bodySmall, color = wisp.muted)
        }
    }
}

/** 把握 90% · 读了全文 · demo: what the suggestion says of itself. */
@Composable
private fun facts(s: JsonElement): String {
    val parts = mutableListOf<String>()
    s.at("confidence").double?.let { parts += stringResource(R.string.screen_sure, (it * 100).roundToInt()) }
    when (s.at("basis").text) {
        "fulltext" -> parts += stringResource(R.string.screen_read_fulltext)
        "abstract" -> parts += stringResource(R.string.screen_read_abstract)
    }
    s.at("author").text.takeIf { it.isNotEmpty() }?.let { parts += it }
    return parts.joinToString(" · ")
}

private val CHOICES = listOf(
    Triple("included", R.string.screen_include, Icons.Outlined.Check),
    Triple("uncertain", R.string.screen_uncertain, Icons.Outlined.QuestionMark),
    Triple("irrelevant", R.string.screen_exclude, Icons.Outlined.Close),
)

/** 纳入 / 不确定 / 排除, the one the assistant suggested filled in its colour. */
@Composable
private fun Buttons(paper: JsonElement, decide: (String) -> Unit) {
    val suggested = paper.at("suggestion").at("verdict").text
    Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
        Row(Modifier.widthIn(max = 664.dp).fillMaxWidth().padding(start = 12.dp, end = 12.dp, top = 10.dp, bottom = 8.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            for ((status, label, icon) in CHOICES) {
                val chosen = status == suggested
                val color = tint(status)
                val fore = if (chosen) onTint() else color
                val words = stringResource(label)
                val spoken = if (chosen) stringResource(R.string.screen_suggested, words) else words
                Column(
                    Modifier.weight(1f).heightIn(min = 56.dp)
                        .background(if (chosen) color else color.copy(alpha = 0.12f), RoundedCornerShape(12.dp))
                        .clickable { decide(status) }
                        .semantics(mergeDescendants = true) { contentDescription = spoken }
                        .padding(vertical = 8.dp)
                        .testTag("screen-$status"),
                    horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center,
                ) {
                    Icon(icon, contentDescription = null, tint = fore, modifier = Modifier.size(22.dp))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        if (chosen) {
                            Icon(Icons.Outlined.AutoAwesome, contentDescription = null, tint = fore, modifier = Modifier.size(12.dp))
                            Spacer(Modifier.width(2.dp))
                        }
                        Text(words, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium, color = fore, maxLines = 1)
                    }
                }
            }
        }
    }
}

@Composable
private fun Finished(state: Screening.State, rest: () -> Unit) {
    val tally = state.decided.groupingBy { it.status }.eachCount()
    Box(Modifier.testTag("screen-finished")) {
        Empty(
            Icons.Outlined.CheckCircle,
            stringResource(if (state.group.isEmpty()) R.string.screen_all_done else R.string.screen_part_done),
            if (state.decided.isEmpty()) stringResource(R.string.screen_nothing_waiting)
            else stringResource(R.string.screen_tally, state.decided.size, tally["included"] ?: 0, tally["uncertain"] ?: 0, tally["irrelevant"] ?: 0) +
                (if (state.unsent > 0) "\n" + pluralStringResource(R.plurals.screen_still_sending, state.unsent, state.unsent) else ""),
        ) {
            if (state.group.isNotEmpty() && state.total > 0) OutlinedButton(onClick = rest) { Text(stringResource(R.string.screen_rest, state.total)) }
        }
    }
}

private fun groupLabel(group: String): Int = when (group) {
    "included" -> R.string.screen_group_included
    "uncertain" -> R.string.screen_group_uncertain
    "irrelevant" -> R.string.screen_group_irrelevant
    "differs" -> R.string.screen_group_differs
    "stale" -> R.string.screen_group_stale
    "none" -> R.string.screen_group_none
    else -> R.string.screen_group_all
}
