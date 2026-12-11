package com.wisp.study.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import com.wisp.study.android.AppState
import com.wisp.study.android.R
import com.wisp.study.remote.Peer
import java.net.URI
import kotlin.math.abs

/** The app: the welcome screen, or the shelf and everything under it for a computer or the demo. */
@Composable
fun Root(state: AppState) {
    Box(Modifier.fillMaxSize().background(wisp.ground).windowInsetsPadding(WindowInsets.safeDrawing)) {
        val peer = state.peer
        if (peer != null && state.mode != AppState.Mode.WELCOME) {
            key(peer) { Shell(state, peer) }
        } else {
            Welcome(state)
        }
    }
    // Shared from another app while no computer is paired (or in the demo): it needs one first.
    if (state.shared != null && (state.mode != AppState.Mode.PAIRED || state.peer == null)) {
        val dismiss = { state.shared?.let { com.wisp.study.android.Incoming.letGo(it.files) }; state.shared = null }
        AlertDialog(
            onDismissRequest = dismiss,
            title = { Text(stringResource(R.string.add_needs_pairing_title)) },
            text = { Text(stringResource(R.string.add_needs_pairing)) },
            confirmButton = { TextButton(onClick = dismiss) { Text(stringResource(R.string.ok)) } },
        )
    }
    state.offeredLink?.let { link ->
        val name = link.name.ifEmpty { runCatching { URI(link.relay).host }.getOrNull() ?: "" }
        AlertDialog(
            onDismissRequest = { state.offeredLink = null },
            title = { Text(stringResource(R.string.pair_offer_title)) },
            text = { Text(stringResource(R.string.pair_offer_body, name)) },
            confirmButton = { TextButton(onClick = { state.offeredLink = null; state.pair(link) }) { Text(stringResource(R.string.pair)) } },
            dismissButton = { TextButton(onClick = { state.offeredLink = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

/** The shelf's stack, with the 演示 banner above it in the demo. Back goes one screen. */
@Composable
fun Shell(state: AppState, peer: Peer) {
    val nav = remember(peer) { Nav() }
    BackHandler(enabled = nav.stack.size > 1) { nav.back() }
    LaunchedEffect(state.openedLink) {
        state.openedLink?.let { nav.open(it); state.openedLink = null }
    }
    // 接力: a notice opened goes where it leads, over whatever was open; the conversation on screen is known so that a
    // notice about it is not shown.
    LaunchedEffect(state.notices.toOpen) {
        state.notices.toOpen?.let { nav.reset(noticeRoutes(it)); state.notices.toOpen = null }
    }
    LaunchedEffect(nav) { snapshotFlow { nav.conversation }.collect { state.notices.showing = it } }
    // A paper on screen whose podcast is being made from the phone says itself when it is done.
    LaunchedEffect(nav) {
        snapshotFlow {
            nav.visible.firstNotNullOfOrNull { entry -> (entry.route as? Route.Paper)?.takeIf { state.makings[it.library, it.paper] != null } }
        }.collect { paper -> state.notices.showingPaper = paper?.let { if (state.makings.watched(it.library, it.paper)) "${it.library}/${it.paper}" else null } }
    }
    // Shared from another app (a text, PDFs, a file of references), or a link on the clipboard: 添加文献 to a library
    // of this computer, by the 待发箱. Shared again while the sheet is open, the sheet is made anew with all of it.
    state.shared?.let { shared ->
        if (!peer.isDemo) key(shared) { AddPaperSheet(state, peer, library = null, shared = shared, open = { route -> nav.push(route, from = nav.list) }) { state.shared = null } }
    }
    // The 待发箱's notification tapped.
    LaunchedEffect(state.toOutbox) {
        if (!state.toOutbox) return@LaunchedEffect
        state.toOutbox = false
        if (nav.top.route != Route.Outbox) nav.push(Route.Outbox, from = nav.list)
    }
    // The podcast's notification tapped: its player, unless it is on show.
    LaunchedEffect(state.listening.toOpen) {
        if (!state.listening.toOpen) return@LaunchedEffect
        state.listening.toOpen = false
        val now = state.listening.now ?: return@LaunchedEffect
        val shown = nav.stack.any { (it.route as? Route.Podcast)?.let { r -> r.library == now.library && r.paper == now.paper } == true }
        if (!shown) nav.push(Route.Podcast(now.library, now.paper, now.title, now.libraryName))
    }
    Column(Modifier.fillMaxSize()) {
        if (peer.isDemo) DemoBanner { state.leaveDemo() }
        OfflineBanner(state, peer)
        BoxWithConstraints(Modifier.fillMaxSize()) {
            // One pane to a screen of a tri-fold: folded (a phone, about 340 dp) one; half open (about 680 dp, nearly
            // square) two; all open (about 1060 dp) three, a third each, so the panes meet at the hinges. A phone on its
            // side, which is low, stays one. Low is the window's height, not what the keyboard leaves of it
            // (safeDrawing pads this box by the keyboard): typing a question in all open would make it one.
            val low = LocalConfiguration.current.screenHeightDp < 480
            val panes = when {
                low || maxWidth < 600.dp -> Panes.ONE
                maxWidth < 900.dp -> Panes.TWO
                else -> Panes.THREE
            }
            nav.panes = panes
            if (panes == Panes.ONE) {
                Pane(state, peer, nav, nav.top, Modifier.fillMaxSize())
            } else {
                PaneRow(state, peer, nav, panes, constraints.maxWidth.toFloat())
            }
        }
    }
}

/** A pane right of the list: its entry, its share of the width, and whether its back closes it ([LocalCloses]). */
private class Placed(val entry: Entry, val weight: Float, val closes: Boolean, val sight: Boolean = false)

/**
 * The panes of a large screen: the list, unless the person put it away while something is open; what it opened; and
 * on the third screen a PDF or figure beside that, the two in the order the person dragged them to ([Nav.swapped]).
 * Every pane is keyed by its entry in one row, so a pane that moves (swapped, the list put away, a PDF coming beside
 * it) is the same screen moved, not a new one.
 */
@Composable
private fun PaneRow(state: AppState, peer: Peer, nav: Nav, panes: Panes, width: Float) {
    val opened = nav.opened
    val listShown = opened == null || !nav.listHidden
    // What is open has two thirds of an all-open tri-fold, or all of the window with the list away; beside a
    // conversation a PDF has a third, or the two thirds the list gave up.
    val right = when {
        opened == null -> emptyList()
        nav.beside -> {
            val under = nav.stack[nav.stack.size - 2]
            val pair = listOf(
                Placed(under, 1f, closes = nav.stack.size - 2 == nav.split),
                Placed(opened, if (listShown) 1f else 2f, closes = true, sight = true),
            )
            if (nav.swapped) pair.reversed() else pair
        }
        else -> listOf(Placed(opened, if (listShown && panes == Panes.THREE) 2f else 1f, closes = nav.stack.size - 1 == nav.split))
    }
    // A pane being dragged by its bar towards the other: it follows the finger over the other, and past half a third
    // the two change places.
    var dragged by remember { mutableStateOf<Entry?>(null) }
    var dragX by remember { mutableFloatStateOf(0f) }
    val third = width / 3f
    val two = right.size == 2
    // Every lambda here is made whatever the branch: one made only in an `if` inside the keyed loop had Compose's
    // remembered lambdas read back in the wrong slots when the panes changed (a ClassCastException on the first drag).
    val swap: () -> Unit = { nav.swapped = !nav.swapped }
    val toggle: () -> Unit = { nav.listHidden = !nav.listHidden }
    Row(Modifier.fillMaxSize()) {
        if (listShown) {
            key(nav.list) { Pane(state, peer, nav, nav.list, Modifier.weight(1f).fillMaxHeight()) }
            VerticalDivider(color = wisp.line, thickness = 0.5.dp)
        }
        if (opened == null) Unopened(Modifier.weight(if (panes == Panes.THREE) 2f else 1f).fillMaxHeight())
        right.forEachIndexed { i, placed ->
            if (i > 0) VerticalDivider(color = wisp.line, thickness = 0.5.dp)
            key(placed.entry) {
                val entry = placed.entry
                val toward = if (i == 0) 1f else -1f
                val drag = Modifier.pointerInput(entry, toward, third, two) {
                    if (!two) return@pointerInput
                    detectHorizontalDragGestures(
                        onDragStart = { dragged = entry; dragX = 0f },
                        onDragEnd = { if (abs(dragX) > third / 2) swap(); dragged = null; dragX = 0f },
                        onDragCancel = { dragged = null; dragX = 0f },
                    ) { change, amount ->
                        change.consume()
                        dragX = if (toward > 0) (dragX + amount).coerceIn(0f, third * 2) else (dragX + amount).coerceIn(-third * 2, 0f)
                    }
                }
                val moving = Modifier.zIndex(if (dragged == entry) 1f else 0f).graphicsLayer {
                    val held = dragged == entry
                    translationX = if (held) dragX else 0f
                    shadowElevation = if (held) 12f else 0f
                }
                val bar = PaneBar(listHidden = !listShown, toggleList = toggle.takeIf { i == 0 }, drag = drag, swap = swap.takeIf { two })
                Pane(state, peer, nav, entry, moving.weight(placed.weight).fillMaxHeight(), closes = placed.closes, bar = bar)
            }
        }
    }
}

/** One pane of the shell: the screen of [entry], faded in when another takes its place. */
@Composable
private fun Pane(state: AppState, peer: Peer, nav: Nav, entry: Entry, modifier: Modifier, closes: Boolean = false, bar: PaneBar? = null) {
    AnimatedContent(
        targetState = entry, label = "screen", modifier = modifier,
        transitionSpec = { fadeIn(tween(140)) togetherWith fadeOut(tween(90)) },
    ) { shown ->
        key(shown) {
            CompositionLocalProvider(LocalCloses provides closes, LocalPaneBar provides bar) {
                val ctx = Screen(state, peer, nav, shown)
                when (val route = shown.route) {
                    Route.Shelf -> ShelfScreen(ctx)
                    is Route.Library -> LibraryScreen(ctx, route)
                    is Route.Paper -> PaperScreen(ctx, route)
                    is Route.Pdf -> PdfScreen(ctx, route.target)
                    is Route.Assistant -> AssistantScreen(ctx, route)
                    is Route.History -> HistoryScreen(ctx, route)
                    is Route.Conversation -> ConversationScreen(ctx, route)
                    is Route.Figure -> FigureScreen(ctx, route)
                    is Route.Notes -> NotesScreen(ctx, route)
                    is Route.Podcasts -> PodcastsScreen(ctx, route)
                    is Route.Podcast -> PodcastScreen(ctx, route)
                    Route.Settings -> SettingsScreen(ctx)
                    Route.Outbox -> OutboxScreen(ctx)
                    is Route.Screening -> ScreeningScreen(ctx, route)
                }
            }
        }
    }
}

/** The right pane of a large screen with nothing open yet: a quiet line, no more. */
@Composable
private fun Unopened(modifier: Modifier) {
    Box(modifier.background(wisp.ground), contentAlignment = Alignment.Center) {
        Text(stringResource(R.string.nothing_open), style = MaterialTheme.typography.bodyMedium, color = wisp.muted, textAlign = TextAlign.Center, modifier = Modifier.padding(32.dp))
    }
}

/**
 * The routes a notice opens from the shelf: the library, and in it the conversation when it has one, or the paper a
 * run names (a podcast made of it).
 */
fun noticeRoutes(notice: com.wisp.study.remote.Notice): List<Route> {
    val library = Route.Library(notice.library, notice.libraryName)
    return when {
        notice.conversation.isNotEmpty() -> listOf(library, Route.Conversation(notice.library, notice.conversation, notice.paper.ifEmpty { null }))
        notice.what == com.wisp.study.remote.Notice.What.RUN && notice.paper.isNotEmpty() -> listOf(library, Route.Paper(notice.library, notice.paper, ""))
        else -> listOf(library)
    }
}

/** What every screen of the shell is given. */
class Screen(val state: AppState, val peer: Peer, val nav: Nav, val entry: Entry) {
    fun <T : Any> keep(key: String, make: () -> T): T = entry.keep(key, make)
    /** Back from this screen ([Nav.close]): on a large screen the list's back leaves the right pane as it is. */
    val back: () -> Unit = { nav.close(entry) }

    /** True for the list on the left of a large screen. */
    val inList: Boolean get() = nav.panes != Panes.ONE && nav.stack.indexOf(entry) in 0 until nav.split

    /** [route] opened from this screen ([Nav.push]). */
    fun open(route: Route) = nav.push(route, from = entry)
}
