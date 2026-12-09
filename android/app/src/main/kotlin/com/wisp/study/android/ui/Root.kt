package com.wisp.study.android.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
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
        AnimatedContent(
            targetState = nav.top, label = "screen",
            transitionSpec = { fadeIn(tween(140)) togetherWith fadeOut(tween(90)) },
        ) { entry ->
            key(entry) {
                val ctx = Screen(state, peer, nav, entry)
                when (val route = entry.route) {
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

/** The routes a notice opens from the shelf: the library, and in it the conversation when it has one. */
fun noticeRoutes(notice: com.wisp.study.remote.Notice): List<Route> {
    val library = Route.Library(notice.library, notice.libraryName)
    return if (notice.conversation.isEmpty()) listOf(library) else listOf(library, Route.Conversation(notice.library, notice.conversation, notice.paper.ifEmpty { null }))
}

/** What every screen of the shell is given. */
class Screen(val state: AppState, val peer: Peer, val nav: Nav, val entry: Entry) {
    fun <T : Any> keep(key: String, make: () -> T): T = entry.keep(key, make)
    val back: () -> Unit = { nav.back() }
}
