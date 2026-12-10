package com.wisp.study.android.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.GraphicEq
import androidx.compose.material.icons.outlined.Headphones
import androidx.compose.material.icons.outlined.Replay
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.Listening
import com.wisp.study.android.R
import com.wisp.study.remote.Podcast
import com.wisp.study.remote.Podcasts
import com.wisp.study.remote.cacheScope
import com.wisp.study.remote.Script
import com.wisp.study.remote.Turn
import com.wisp.study.remote.at
import com.wisp.study.remote.list
import com.wisp.study.remote.text
import java.text.DateFormat
import java.time.Instant
import java.util.Date
import kotlin.math.roundToInt

/** 播客 of a library, or of every library on the shelf: one list, the latest made first; a row opens its player. */
@Composable
fun PodcastsScreen(s: Screen, route: Route.Podcasts) {
    val load = s.keep("load") { Held<Load<List<Podcast>>>(Load.Loading) }
    val list = s.keep("list") { LazyListState() }
    val retry = s.keep("retry") { Held(0) }
    LaunchedEffect(retry.value) {
        if (retry.value == 0 && load.value is Load.Loaded) return@LaunchedEffect
        if (retry.value > 0) load.value = Load.Loading
        val libraries = route.library?.let { listOf(it to route.title) } ?: s.state.hello?.libraries.list.map { it.at("id").text to it.at("name").text }
        load { Podcasts.list(s.peer, libraries) }?.let { load.value = it }
    }
    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(R.string.podcasts), subtitle = route.title.ifEmpty { null }, onBack = s.back)
        Loaded(load.value, retry = { retry.value++ }) { podcasts ->
            if (podcasts.isEmpty()) Empty(Icons.Outlined.Headphones, stringResource(R.string.podcasts_empty), stringResource(R.string.podcasts_empty_why))
            else LazyColumn(Modifier.fillMaxSize().testTag("podcasts"), state = list) {
                items(podcasts, key = { it.key }) { podcast ->
                    PodcastRow(s.state.listening, podcast, showsLibrary = route.library == null) {
                        s.open(Route.Podcast(podcast.library, podcast.paper, podcast.title, podcast.libraryName))
                    }
                }
            }
        }
    }
}

@Composable
private fun PodcastRow(listening: Listening, podcast: Podcast, showsLibrary: Boolean, open: () -> Unit) {
    val large = LocalDensity.current.fontScale > 1.4f
    val now = listening.now?.key == podcast.key
    Row(Modifier.fillMaxWidth().clickable(onClick = open).padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.Top) {
        Icon(if (now && listening.going && !listening.ended) Icons.Outlined.GraphicEq else Icons.Outlined.Headphones, contentDescription = null, tint = if (now) wisp.accent else wisp.muted, modifier = Modifier.padding(top = 2.dp).size(20.dp))
        Spacer(Modifier.size(12.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(podcast.title.ifEmpty { stringResource(R.string.untitled) }, style = MaterialTheme.typography.bodyLarge, maxLines = if (large) 8 else 3, overflow = TextOverflow.Ellipsis)
            val line = buildList {
                if (showsLibrary && podcast.libraryName.isNotEmpty()) add(podcast.libraryName)
                add(length(podcast.seconds))
                shownDay(podcast.at)?.let(::add)
            }.joinToString(" · ")
            Text(line, style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = if (large) 4 else 1, overflow = TextOverflow.Ellipsis)
            // Where it stands on this phone: playing now, left somewhere, or heard.
            val heard = when {
                now && listening.going && !listening.ended -> stringResource(R.string.podcast_playing)
                now && listening.ended -> stringResource(R.string.podcast_heard)
                now -> stringResource(R.string.podcast_left_at, clock(listening.position))
                else -> listening.left(podcast)?.let { left ->
                    if (Podcasts.resumeAt(left, podcast.seconds) == 0.0 && left > Podcasts.AGAIN) stringResource(R.string.podcast_heard)
                    else if (left > 0) stringResource(R.string.podcast_left_at, clock(left)) else null
                }
            }
            if (heard != null) Text(heard, style = MaterialTheme.typography.bodySmall, color = if (now) wisp.accent else wisp.muted, maxLines = 1)
        }
    }
    HorizontalDivider(Modifier.padding(start = 48.dp), color = wisp.line, thickness = 0.5.dp)
}

/**
 * A paper's podcast played: title and authors, its script with the turn heard marked and kept in view (unless the
 * person scrolled it), a tap on a turn going there; under it the place in the sound, what came of it, and the controls.
 */
@Composable
fun PodcastScreen(s: Screen, route: Route.Podcast) {
    val listening = s.state.listening
    val load = s.keep("load") { Held<Load<Script>>(Load.Loading) }
    val retry = s.keep("retry") { Held(0) }
    val list = s.keep("list") { LazyListState() }
    val following = s.keep("following") { Held(true) }
    LaunchedEffect(retry.value) {
        if (retry.value == 0 && load.value is Load.Loaded) return@LaunchedEffect
        if (retry.value > 0) load.value = Load.Loading
        load { Podcasts.read(s.peer, route.library, route.paper, route.libraryName) }?.let { answer ->
            load.value = answer
            // Opened, it plays, unless it is the one in the player already (then it stays as it is).
            if (answer is Load.Loaded && listening.now?.key != answer.value.podcast.key) listening.play(answer.value.podcast, s.peer)
        }
    }
    LaunchedEffect(list) {
        list.interactionSource.interactions.collect { if (it is DragInteraction.Start) following.value = false }
    }

    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(R.string.podcast), subtitle = route.libraryName.ifEmpty { null }, onBack = s.back)
        Loaded(load.value, retry = { retry.value++ }) { script ->
            val podcast = script.podcast
            val mine = listening.now?.key == podcast.key
            val position = if (mine) listening.position else Podcasts.resumeAt(listening.left(podcast), podcast.seconds)
            val heard = Podcasts.turnAt(script.turns, position)
            LaunchedEffect(heard, following.value, mine) {
                if (mine && following.value && heard >= 0) {
                    val shown = list.layoutInfo.visibleItemsInfo
                    // Kept in view: moved only when the turn heard is not wholly on show (index 0 is the head).
                    val item = shown.firstOrNull { it.index == heard + 1 }
                    val whole = item != null && item.offset >= 0 && item.offset + item.size <= list.layoutInfo.viewportEndOffset
                    if (!whole) list.animateScrollToItem(heard + 1)
                }
            }
            Box(Modifier.weight(1f)) {
                LazyColumn(Modifier.fillMaxSize().testTag("script"), state = list, contentPadding = PaddingValues(bottom = 16.dp)) {
                    item(key = "head") {
                        Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text(podcast.title.ifEmpty { stringResource(R.string.untitled) }, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.SemiBold)
                            if (podcast.authors.isNotEmpty()) Text(podcast.authors, style = MaterialTheme.typography.bodyMedium, color = wisp.muted, maxLines = 3, overflow = TextOverflow.Ellipsis)
                            val made = listOfNotNull(podcast.journal.ifEmpty { null }, podcast.year?.toString(), shownDay(podcast.at)?.let { stringResource(R.string.podcast_made_on, it) })
                            if (made.isNotEmpty()) Text(made.joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
                        }
                    }
                    if (script.turns.isEmpty()) item(key = "none") {
                        Text(stringResource(R.string.podcast_no_script), style = MaterialTheme.typography.bodyMedium, color = wisp.muted, modifier = Modifier.padding(16.dp))
                    }
                    itemsIndexed(script.turns, key = { index, _ -> index }) { index, turn ->
                        TurnRow(turn, heard = mine && index == heard) {
                            following.value = true
                            if (!mine) listening.play(podcast, s.peer)
                            listening.seek(turn.start)
                            listening.resume()
                        }
                    }
                }
                if (mine && !following.value && heard >= 0) TextButton(
                    onClick = { following.value = true },
                    modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 8.dp).background(wisp.sheet, RoundedCornerShape(50)),
                ) { Text(stringResource(R.string.podcast_follow)) }
            }
            HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
            Controls(listening, podcast, mine, s.peer.cacheScope) { listening.play(podcast, s.peer) }
        }
    }
}

@Composable
private fun TurnRow(turn: Turn, heard: Boolean, onClick: () -> Unit) {
    val name = stringResource(if (turn.host == 1) R.string.host_1 else R.string.host_0)
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 2.dp).clip(RoundedCornerShape(12.dp))
            .background(if (heard) wisp.accent.copy(alpha = 0.12f) else androidx.compose.ui.graphics.Color.Transparent)
            .clickable(onClick = onClick).padding(horizontal = 8.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Text(name, style = MaterialTheme.typography.labelLarge, color = if (heard) wisp.accent else if (turn.host == 1) wisp.warn else wisp.muted, fontWeight = FontWeight.SemiBold)
        Text(turn.text, style = MaterialTheme.typography.bodyLarge, color = wisp.ink)
    }
}

/** The place in the sound with what came of it, the time heard and the whole, play and pause, 15 s either way, and the speed. */
@Composable
private fun Controls(listening: Listening, podcast: Podcast, mine: Boolean, scope: String, start: () -> Unit) {
    val total = podcast.seconds.coerceAtLeast(0.1)
    val position = if (mine) listening.position else Podcasts.resumeAt(listening.left(podcast), podcast.seconds)
    val kept = remember(podcast.key, mine) { !mine && listening.cache.kept(podcast.sound, scope) }
    val arrived = if (!mine) (if (kept) total else 0.0) else if (listening.whole) total else Podcasts.heardUpTo(listening.held).coerceAtMost(total)
    Column(Modifier.fillMaxWidth().background(wisp.ground).padding(horizontal = 16.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        // What the sound is doing, when it is not simply playing.
        val note = when {
            !mine -> null
            listening.givenUp -> stringResource(R.string.podcast_failed) + (listening.problem?.let { " · " + words(it) } ?: "")
            listening.problem != null && !listening.whole -> stringResource(R.string.podcast_retrying)
            listening.waiting && listening.held <= Podcasts.HEADER + 1 -> stringResource(R.string.podcast_taking)
            listening.waiting && position < arrived - 1 -> null
            listening.waiting -> stringResource(R.string.podcast_waiting)
            else -> null
        }
        if (note != null) Row(verticalAlignment = Alignment.CenterVertically) {
            Text(note, style = MaterialTheme.typography.bodySmall, color = if (listening.givenUp) wisp.gone else wisp.muted, modifier = Modifier.weight(1f), maxLines = 3)
            if (listening.givenUp) TextButton(onClick = { listening.retry() }) { Text(stringResource(R.string.try_again)) }
            else if (!listening.whole) Text("${shownBytes(listening.held)} / ${shownBytes(podcast.bytes)}", style = MaterialTheme.typography.bodySmall, color = wisp.muted)
        }
        if (mine && listening.waiting && listening.held <= Podcasts.HEADER + 1 && !listening.givenUp) LinearProgressIndicator(Modifier.fillMaxWidth())
        SeekBar(position / total, arrived / total, enabled = mine) { listening.seek(it * total) }
        Row {
            Text(clock(position), style = MaterialTheme.typography.labelMedium, color = wisp.muted, modifier = Modifier.weight(1f))
            Text(clock(podcast.seconds), style = MaterialTheme.typography.labelMedium, color = wisp.muted)
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = { listening.skip(-15.0) }, enabled = mine, modifier = Modifier.size(56.dp).testTag("back-15")) {
                Fifteen(stringResource(R.string.back_15), forward = false, tint = if (mine) wisp.ink else wisp.muted)
            }
            Spacer(Modifier.size(20.dp))
            val playing = mine && listening.going && !listening.ended && !listening.givenUp
            IconButton(
                onClick = { if (!mine) start() else if (playing) listening.pause() else listening.resume() },
                modifier = Modifier.size(64.dp).background(wisp.accent, CircleShape).testTag("play"),
            ) {
                Icon(if (playing) Icons.Rounded.Pause else Icons.Rounded.PlayArrow, contentDescription = stringResource(if (playing) R.string.pause else R.string.play), tint = if (wisp.dark) androidx.compose.ui.graphics.Color(0xFF1A1530) else androidx.compose.ui.graphics.Color.White, modifier = Modifier.size(36.dp))
            }
            Spacer(Modifier.size(20.dp))
            IconButton(onClick = { listening.skip(15.0) }, enabled = mine, modifier = Modifier.size(56.dp).testTag("forward-15")) {
                Fifteen(stringResource(R.string.forward_15), forward = true, tint = if (mine) wisp.ink else wisp.muted)
            }
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
            for (speed in Listening.SPEEDS) FilterChip(
                selected = listening.speed == speed, onClick = { listening.speed(speed) },
                label = { Text(speedLabel(speed)) },
                colors = FilterChipDefaults.filterChipColors(selectedContainerColor = wisp.accent.copy(alpha = 0.16f), selectedLabelColor = wisp.ink),
                modifier = Modifier.semantics { contentDescription = speedLabel(speed) },
            )
        }
    }
}

/** The circling arrow with 15 in it: back, or turned over, forward (the icon set has 5, 10 and 30, not 15). */
@Composable
private fun Fifteen(description: String, forward: Boolean, tint: androidx.compose.ui.graphics.Color) {
    Box(Modifier.semantics(mergeDescendants = true) { contentDescription = description }, contentAlignment = Alignment.Center) {
        Icon(Icons.Outlined.Replay, contentDescription = null, tint = tint, modifier = Modifier.size(34.dp).graphicsLayer { if (forward) scaleX = -1f })
        Text("15", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold, color = tint, modifier = Modifier.padding(top = 3.dp))
    }
}

/**
 * The place in the sound: what was heard in the accent, what came of it lighter, the rest a line. A tap or a drag
 * goes there; a place that has not come is waited at until it does.
 */
@Composable
private fun SeekBar(heard: Double, arrived: Double, enabled: Boolean, seek: (Double) -> Unit) {
    var dragging by remember { mutableStateOf(false) }
    var dragged by remember { mutableFloatStateOf(0f) }
    val shown = if (dragging) dragged else heard.toFloat().coerceIn(0f, 1f)
    val accent = wisp.accent
    val came = wisp.muted.copy(alpha = 0.45f)
    val line = wisp.line
    Box(
        Modifier.fillMaxWidth().height(28.dp).testTag("seek")
            .semantics {
                progressBarRangeInfo = ProgressBarRangeInfo(shown, 0f..1f)
                if (enabled) setProgress { seek(it.toDouble().coerceIn(0.0, 1.0)); true }
            }
            .pointerInput(enabled) {
                if (!enabled) return@pointerInput
                detectTapGestures { seek((it.x / size.width).toDouble().coerceIn(0.0, 1.0)) }
            }
            .pointerInput(enabled) {
                if (!enabled) return@pointerInput
                detectHorizontalDragGestures(
                    onDragStart = { dragging = true; dragged = (it.x / size.width).coerceIn(0f, 1f) },
                    onDragEnd = { dragging = false; seek(dragged.toDouble()) },
                    onDragCancel = { dragging = false },
                ) { change, _ -> dragged = (change.position.x / size.width).coerceIn(0f, 1f) }
            },
    ) {
        Canvas(Modifier.fillMaxSize()) {
            val h = 4.dp.toPx()
            val y = size.height / 2 - h / 2
            val r = CornerRadius(h / 2)
            drawRoundRect(line, Offset(0f, y), Size(size.width, h), r)
            drawRoundRect(came, Offset(0f, y), Size(size.width * arrived.toFloat().coerceIn(0f, 1f), h), r)
            // Heard up to the place; past what came (a place waited at), the stretch not here yet is pale.
            val here = arrived.toFloat().coerceIn(0f, 1f)
            drawRoundRect(accent, Offset(0f, y), Size(size.width * minOf(shown, here), h), r)
            if (shown > here) drawRect(accent.copy(alpha = 0.3f), Offset(size.width * here, y), Size(size.width * (shown - here), h))
            drawCircle(accent, radius = (if (dragging) 9 else 7).dp.toPx(), center = Offset(size.width * shown, size.height / 2))
        }
    }
}

private fun speedLabel(speed: Float) = (if (speed == speed.roundToInt().toFloat()) speed.roundToInt().toString() else speed.toString()) + "×"

/** Seconds as m:ss, or h:mm:ss past an hour. */
fun clock(seconds: Double): String {
    val s = seconds.coerceAtLeast(0.0).toLong()
    return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
}

/** How long a podcast is: in minutes, or in seconds under one. */
@Composable
fun length(seconds: Double): String {
    if (seconds < 60) return stringResource(R.string.seconds_n, seconds.roundToInt())
    val minutes = (seconds / 60).roundToInt()
    return pluralStringResource(R.plurals.minutes, minutes, minutes)
}

/** A day of the tools' times, without the hour. */
private fun shownDay(text: String): String? = try {
    DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date.from(Instant.parse(text)))
} catch (_: Exception) { text.takeIf { it.isNotEmpty() } }
