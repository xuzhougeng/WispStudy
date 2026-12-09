package com.wisp.study.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.coerceIn
import androidx.compose.ui.unit.dp
import com.wisp.study.android.AppState
import com.wisp.study.android.R
import com.wisp.study.remote.Peer
import java.net.URI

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
    Column(Modifier.fillMaxSize()) {
        if (peer.isDemo) DemoBanner { state.leaveDemo() }
        BoxWithConstraints(Modifier.fillMaxSize()) {
            // A large screen (an unfolded phone, a tablet; not a phone turned on its side, which is low) shows the list
            // and what it opened side by side, and when wide enough a PDF beside the conversation that opened it.
            val panes = when {
                maxHeight < 480.dp || maxWidth < 700.dp -> Panes.ONE
                maxWidth < 900.dp -> Panes.TWO
                else -> Panes.WIDE
            }
            nav.panes = panes
            val listWidth = (maxWidth * 0.36f).coerceIn(300.dp, 400.dp)
            if (panes == Panes.ONE) {
                Pane(state, peer, nav, nav.top, Modifier.fillMaxSize())
            } else if (nav.beside) {
                Row(Modifier.fillMaxSize()) {
                    Pane(state, peer, nav, nav.stack[nav.stack.size - 2], Modifier.weight(1f).fillMaxHeight(), closes = nav.stack.size - 2 == nav.split)
                    VerticalDivider(color = wisp.line, thickness = 0.5.dp)
                    Pane(state, peer, nav, nav.top, Modifier.weight(1.2f).fillMaxHeight(), closes = true)
                }
            } else {
                Row(Modifier.fillMaxSize()) {
                    Pane(state, peer, nav, nav.list, Modifier.width(listWidth).fillMaxHeight())
                    VerticalDivider(color = wisp.line, thickness = 0.5.dp)
                    val opened = nav.opened
                    if (opened == null) Unopened(Modifier.weight(1f).fillMaxHeight())
                    else Pane(state, peer, nav, opened, Modifier.weight(1f).fillMaxHeight(), closes = nav.stack.size - 1 == nav.split)
                }
            }
        }
    }
}

/** One pane of the shell: the screen of [entry], faded in when another takes its place. */
@Composable
private fun Pane(state: AppState, peer: Peer, nav: Nav, entry: Entry, modifier: Modifier, closes: Boolean = false) {
    AnimatedContent(
        targetState = entry, label = "screen", modifier = modifier,
        transitionSpec = { fadeIn(tween(140)) togetherWith fadeOut(tween(90)) },
    ) { shown ->
        key(shown) {
            CompositionLocalProvider(LocalCloses provides closes) {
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
                    Route.Settings -> SettingsScreen(ctx)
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

/** The routes a notice opens from the shelf: the library, and in it the conversation when it has one. */
fun noticeRoutes(notice: com.wisp.study.remote.Notice): List<Route> {
    val library = Route.Library(notice.library, notice.libraryName)
    return if (notice.conversation.isEmpty()) listOf(library) else listOf(library, Route.Conversation(notice.library, notice.conversation, notice.paper.ifEmpty { null }))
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
