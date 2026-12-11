package com.wisp.study.android.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.DesktopAccessDisabled
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.FolderOff
import androidx.compose.material.icons.outlined.SystemUpdate
import androidx.compose.material.icons.outlined.ViewSidebar
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.Presence
import kotlinx.coroutines.CancellationException
import java.text.DateFormat
import java.time.Instant
import java.util.Date

/** What a screen has from the computer: nothing yet, the answer, or why there is none. */
sealed class Load<out T> {
    data object Loading : Load<Nothing>()
    data class Loaded<T>(val value: T) : Load<T>()
    data class Failed(val error: PeerError) : Load<Nothing>()

    val loaded: T? get() = (this as? Loaded<T>)?.value
}

/** The work's answer as a [Load]; null when the work was cancelled (the screen went away). */
suspend fun <T> load(work: suspend () -> T): Load<T>? = try {
    Load.Loaded(work())
} catch (e: PeerError) {
    Load.Failed(e)
} catch (e: CancellationException) {
    null
} catch (e: Exception) {
    Load.Failed(PeerError(PeerError.Code.FAILED, e.message))
}

/** A value a screen keeps in its [Entry] and draws from. */
class Held<T>(initial: T) {
    var value by mutableStateOf(initial)
}

/** The words for an error: the computer's own sentence when it gave one, else the app's for its code. */
@Composable
fun words(error: PeerError): String = error.said ?: stringResource(
    when (error.code) {
        PeerError.Code.AWAY -> R.string.error_away
        PeerError.Code.OFFLINE -> if (error.localOnly) R.string.error_offline_near else R.string.error_offline
        PeerError.Code.UNPAIRED -> R.string.error_unpaired
        PeerError.Code.APP_TOO_OLD, PeerError.Code.TOO_NEW -> R.string.error_app_too_old
        PeerError.Code.BROKEN -> R.string.error_broken
        PeerError.Code.NOT_TAKEN -> R.string.error_not_taken
        PeerError.Code.NOT_IN_DEMO -> R.string.error_not_in_demo
        PeerError.Code.CANNOT_SCREEN -> R.string.error_cannot_screen
        PeerError.Code.PAPER_GONE -> R.string.error_paper_gone
        else -> R.string.error_failed
    }
)

@StringRes
private fun title(code: PeerError.Code): Int = when (code) {
    PeerError.Code.AWAY -> R.string.error_title_away
    PeerError.Code.OFFLINE -> R.string.error_title_offline
    PeerError.Code.NOT_FOUND, PeerError.Code.NOT_IN_DEMO, PeerError.Code.PAPER_GONE -> R.string.error_title_not_found
    PeerError.Code.REFUSED -> R.string.error_title_refused
    PeerError.Code.BUSY -> R.string.error_title_busy
    PeerError.Code.APP_TOO_OLD, PeerError.Code.TOO_NEW -> R.string.error_title_app_too_old
    PeerError.Code.UNPAIRED -> R.string.error_title_unpaired
    else -> R.string.error_title_failed
}

private fun symbol(code: PeerError.Code): ImageVector = when (code) {
    PeerError.Code.AWAY -> Icons.Outlined.DesktopAccessDisabled
    PeerError.Code.OFFLINE -> Icons.Outlined.CloudOff
    PeerError.Code.NOT_FOUND, PeerError.Code.NOT_IN_DEMO -> Icons.Outlined.FolderOff
    PeerError.Code.APP_TOO_OLD, PeerError.Code.TOO_NEW -> Icons.Outlined.SystemUpdate
    else -> Icons.Outlined.ErrorOutline
}

/** The body of a screen that loads: a spinner, the content, or what went wrong with a way to try again. */
@Composable
fun <T> Loaded(load: Load<T>, retry: () -> Unit, content: @Composable (T) -> Unit) {
    when (load) {
        is Load.Loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(Modifier.size(28.dp), strokeWidth = 2.5.dp) }
        is Load.Loaded -> content(load.value)
        is Load.Failed -> Failed(load.error, retry)
    }
}

@Composable
fun Failed(error: PeerError, retry: (() -> Unit)?) {
    Empty(symbol(error.code), stringResource(title(error.code)), words(error)) {
        if (retry != null && error.code != PeerError.Code.UNPAIRED && error.code != PeerError.Code.APP_TOO_OLD) {
            OutlinedButton(onClick = retry) { Text(stringResource(R.string.try_again)) }
        }
    }
}

/** A screen with nothing to show: a symbol, a title, a sentence, and what can be done. */
@Composable
fun Empty(icon: ImageVector?, title: String, description: String?, actions: @Composable ColumnScope.() -> Unit = {}) {
    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 32.dp, vertical = 48.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center,
    ) {
        if (icon != null) Icon(icon, contentDescription = null, tint = wisp.muted, modifier = Modifier.size(40.dp))
        Spacer(Modifier.height(14.dp))
        Text(title, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center, modifier = Modifier.semantics { heading() })
        if (description != null) {
            Spacer(Modifier.height(6.dp))
            Text(description, style = MaterialTheme.typography.bodyMedium, color = wisp.muted, textAlign = TextAlign.Center, modifier = Modifier.widthIn(max = 420.dp))
        }
        Spacer(Modifier.height(16.dp))
        actions()
    }
}

/**
 * True for a screen whose back closes a pane of a large screen (the first of what a list opened, a PDF beside its
 * conversation) rather than going back to another screen in its place: its bar shows a cross, not an arrow.
 */
val LocalCloses = compositionLocalOf { false }

/**
 * What the bar of a pane right of the list does besides its screen's own: the button that puts the list away and
 * brings it back (the leftmost of those panes), and, for a PDF or figure beside what opened it, the drag that changes
 * the two over, with a grip to say so and the same as an action for a screen reader.
 */
class PaneBar(val listHidden: Boolean, val toggleList: (() -> Unit)?, val drag: Modifier, val swap: (() -> Unit)?)

val LocalPaneBar = compositionLocalOf<PaneBar?> { null }

/**
 * The bar on top of a screen: back on the left (one step, or a cross where it closes a pane: [LocalCloses]), the title, the screen's few actions as icons. It grows
 * with its text (at the largest type a title and its subtitle do not fit Material's fixed bar); a subtitle keeps to
 * one line, the title to two.
 */
@Composable
fun Bar(title: String, subtitle: String? = null, onBack: (() -> Unit)? = null, actions: @Composable () -> Unit = {}) {
    val pane = LocalPaneBar.current
    val swapLabel = stringResource(R.string.swap_panes)
    val reorder = pane?.swap?.let { swap -> Modifier.semantics { customActions = listOf(CustomAccessibilityAction(swapLabel) { swap(); true }) } } ?: Modifier
    Column(Modifier.background(wisp.ground).then(pane?.drag ?: Modifier).then(reorder)) {
        Box {
            if (pane?.swap != null) Box(Modifier.align(Alignment.TopCenter).padding(top = 3.dp).size(width = 28.dp, height = 3.dp).background(wisp.muted.copy(alpha = 0.45f), RoundedCornerShape(2.dp)))
            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(start = if (onBack == null) 16.dp else 4.dp, end = 4.dp, top = 4.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                if (onBack != null) IconButton(onClick = onBack, modifier = Modifier.testTag("back")) {
                    if (LocalCloses.current) Icon(Icons.Outlined.Close, contentDescription = stringResource(R.string.close))
                    else Icon(Icons.AutoMirrored.Outlined.ArrowBack, contentDescription = stringResource(R.string.back))
                }
                pane?.toggleList?.let { toggle ->
                    IconButton(onClick = toggle, modifier = Modifier.testTag("toggle-list")) {
                        Icon(Icons.Outlined.ViewSidebar, contentDescription = stringResource(if (pane.listHidden) R.string.show_list else R.string.hide_list))
                    }
                }
                Column(Modifier.weight(1f).padding(start = if (onBack == null) 0.dp else 4.dp, end = 4.dp).semantics(mergeDescendants = true) { heading() }) {
                    Text(title, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
                    if (!subtitle.isNullOrEmpty()) Text(subtitle, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = wisp.muted)
                }
                actions()
            }
        }
        HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
    }
}

/** A small heading over a group of rows. */
@Composable
fun SectionHead(text: String, modifier: Modifier = Modifier) {
    Text(
        text, style = MaterialTheme.typography.labelLarge, color = wisp.muted,
        modifier = modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 20.dp, bottom = 6.dp).semantics { heading() },
    )
}

/** A dot and a word for whether the computer is there. */
@Composable
fun PresenceBadge(presence: Presence, name: String, modifier: Modifier = Modifier) {
    val color = when (presence) {
        Presence.HERE -> wisp.here
        Presence.CONNECTING -> wisp.muted
        Presence.AWAY -> wisp.away
        Presence.OFFLINE, Presence.UNPAIRED -> wisp.gone
    }
    val word = stringResource(
        when (presence) {
            Presence.HERE -> R.string.presence_here
            Presence.CONNECTING -> R.string.presence_connecting
            Presence.AWAY -> R.string.presence_away
            Presence.OFFLINE -> R.string.presence_offline
            Presence.UNPAIRED -> R.string.presence_unpaired
        }
    )
    Row(modifier.semantics(mergeDescendants = true) {}, verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(8.dp).background(color, CircleShape))
        Spacer(Modifier.size(8.dp))
        if (name.isNotEmpty()) {
            Text(name, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            Spacer(Modifier.size(6.dp))
        }
        Text(word, style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
    }
}

/** The 演示 banner over every screen of the demo, with the way out. */
@Composable
fun DemoBanner(leave: () -> Unit) {
    Column(Modifier.background(wisp.sheet)) {
        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 4.dp, bottom = 4.dp).testTag("demo-banner"), verticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(R.string.demo), style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold, color = wisp.accent,
                modifier = Modifier.background(wisp.accent.copy(alpha = 0.14f), RoundedCornerShape(50)).padding(horizontal = 8.dp, vertical = 2.dp),
            )
            Spacer(Modifier.size(8.dp))
            Text(stringResource(R.string.demo_banner), style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.weight(1f))
            TextButton(onClick = leave, modifier = Modifier.testTag("leave-demo")) { Text(stringResource(R.string.leave)) }
        }
        HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
    }
}

/** A quiet card with a sentence, for notices. */
@Composable
fun Note(text: String, modifier: Modifier = Modifier, tint: Color = wisp.bubble, content: @Composable ColumnScope.() -> Unit = {}) {
    Column(modifier.fillMaxWidth().background(tint, RoundedCornerShape(12.dp)).padding(14.dp)) {
        Text(text, style = MaterialTheme.typography.bodyMedium)
        content()
    }
}

/** The labels of stored values, as the desktop shows them (model.rs). */
object Labels {
    @StringRes fun reading(key: String): Int? = when (key) { "unread" -> R.string.reading_unread; "skimmed" -> R.string.reading_skimmed; "read" -> R.string.reading_read; else -> null }
    @StringRes fun screening(key: String): Int? = when (key) { "pending" -> R.string.screening_pending; "included" -> R.string.screening_included; "uncertain", "excluded" -> R.string.screening_uncertain; "irrelevant" -> R.string.screening_irrelevant; else -> null }
    @StringRes fun publication(key: String): Int? = when (key) { "preprint" -> R.string.publication_preprint; "published" -> R.string.publication_published; "unpublished" -> R.string.publication_unpublished; else -> null }
    @StringRes fun mark(kind: String): Int = when (kind) { "highlight" -> R.string.mark_highlight; "underline" -> R.string.mark_underline; "box" -> R.string.mark_box; "note" -> R.string.mark_note; "text" -> R.string.mark_text; "cut" -> R.string.mark_cut; else -> R.string.mark_other }
}

/** A date of the tools (`2026-12-08T11:59:48.034Z`) as the phone shows it. */
fun shownDate(text: String): String = try {
    DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date.from(Instant.parse(text)))
} catch (_: Exception) { text }

/** A time as how long ago (「3 分钟前」). */
fun shownAgo(text: String): String = try {
    android.text.format.DateUtils.getRelativeTimeSpanString(Instant.parse(text).toEpochMilli(), System.currentTimeMillis(), android.text.format.DateUtils.SECOND_IN_MILLIS).toString()
} catch (_: Exception) { text }

fun shownBytes(bytes: Long): String = when {
    bytes >= 1024L * 1024 -> "%.1f MB".format(bytes / 1048576.0)
    bytes >= 1024 -> "%d KB".format(bytes / 1024)
    else -> "$bytes B"
}
