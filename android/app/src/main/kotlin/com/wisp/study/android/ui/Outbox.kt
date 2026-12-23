package com.wisp.study.android.ui

import android.text.format.DateUtils
import androidx.compose.foundation.background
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowForwardIos
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.Outbox
import androidx.compose.material.icons.outlined.PictureAsPdf
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SwipeToDismissBox
import androidx.compose.material3.SwipeToDismissBoxValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberSwipeToDismissBoxState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.AppState
import com.wisp.study.android.R
import com.wisp.study.android.Shared
import com.wisp.study.remote.Added
import com.wisp.study.remote.OutboxItem

/**
 * 待发箱: what was added on the phone, on its way to the computer's library, the newest first; each with its library
 * and how far it came. Swiped away when not sent yet; 再试一次 for what did not go through, 打开 for what is in the
 * library now. docs/dev/mobile.md, "待发箱 and what is shared in".
 */
@Composable
fun OutboxScreen(s: Screen) {
    val state = s.state
    val items = state.outboxItems.asReversed()
    // Articles that could not be opened on this visit: not tried again until the screen is opened again.
    val unreachable = s.keep("unreachable") { androidx.compose.runtime.mutableStateListOf<String>() }
    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(R.string.outbox), onBack = s.back)
        if (items.isEmpty()) {
            Empty(Icons.Outlined.Outbox, stringResource(R.string.outbox_empty), stringResource(R.string.outbox_empty_why))
            return@Column
        }
        // A 公众号 article queued unread is read here, in the app's web view, the person seeing it load; then it goes.
        val toRead = items.lastOrNull { it.due && it.needsReading && it.id !in unreachable && it.id != state.readingArticle }
        LazyColumn(Modifier.fillMaxSize().testTag("outbox"), contentPadding = PaddingValues(bottom = 24.dp)) {
            if (toRead != null) item(key = "read-" + toRead.id) {
                Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                    Text(toRead.shown, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Spacer(Modifier.size(6.dp))
                    ArticleReader(
                        com.wisp.study.remote.WeChat.address(toRead.text) ?: toRead.text,
                        read = { article -> state.outbox?.read(toRead.id, article); state.sendOutbox() },
                        failed = { unreachable += toRead.id },
                    )
                }
            }
            item(key = "note") { Text(stringResource(R.string.outbox_note), style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) }
            items(items, key = { it.id }) { item ->
                Swiped(item, remove = { state.outbox?.remove(item.id) ?: false }) {
                    OutboxRow(item, again = { again(state, item) }, open = opener(item)?.let { route -> { s.open(route) } })
                }
                HorizontalDivider(Modifier.padding(start = 52.dp), color = wisp.line, thickness = 0.5.dp)
            }
        }
    }
}

/** 再试一次: the item waits again and goes now if the computer is there. */
fun again(state: AppState, item: OutboxItem) {
    state.outbox?.retry(item.id)
    state.sendOutbox()
}

/** Where 打开 leads for an item the computer took: its paper, or its library for a file of references. */
fun opener(item: OutboxItem): Route? {
    if (item.state != OutboxItem.State.DONE) return null
    val answer = item.answer ?: return null
    return when {
        answer.paperId.isNotEmpty() -> Route.Paper(answer.library.ifEmpty { item.library }, answer.paperId, answer.title)
        else -> Route.Library(item.library, item.libraryName)
    }
}

/** A row that a swipe from the end takes away, for an item not yet sent; others stay as they are. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Swiped(item: OutboxItem, remove: () -> Boolean, content: @Composable () -> Unit) {
    val swipe = rememberSwipeToDismissBoxState(confirmValueChange = { it == SwipeToDismissBoxValue.EndToStart && remove() })
    val delete = stringResource(R.string.outbox_delete)
    SwipeToDismissBox(
        state = swipe, enableDismissFromStartToEnd = false, enableDismissFromEndToStart = item.deletable,
        modifier = Modifier.semantics { if (item.deletable) customActions = listOf(CustomAccessibilityAction(delete) { remove() }) },
        backgroundContent = {
            Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.error.copy(alpha = 0.85f)).padding(horizontal = 20.dp), contentAlignment = Alignment.CenterEnd) {
                Icon(Icons.Outlined.Delete, contentDescription = delete, tint = Color.White)
            }
        },
    ) { Box(Modifier.background(wisp.ground)) { content() } }
}

/** One item: what it is, its library and when, its state; 再试一次 or 打开 when they apply. */
@Composable
fun OutboxRow(item: OutboxItem, again: (() -> Unit)?, open: (() -> Unit)?, modifier: Modifier = Modifier) {
    val (said, tint) = said(item)
    Row(modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 10.dp, bottom = 10.dp).testTag("outbox-item"), verticalAlignment = Alignment.Top) {
        Icon(
            when { !item.isFile || item.page.isNotEmpty() -> Icons.Outlined.Link; item.name.lowercase().endsWith(".pdf") -> Icons.Outlined.PictureAsPdf; else -> Icons.Outlined.Description },
            contentDescription = null, tint = wisp.muted, modifier = Modifier.padding(top = 2.dp).size(22.dp),
        )
        Spacer(Modifier.size(14.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(item.shown.ifEmpty { stringResource(R.string.untitled) }, style = MaterialTheme.typography.bodyLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(item.libraryName + " · " + DateUtils.getRelativeTimeSpanString(item.atMs, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS), style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(said, style = MaterialTheme.typography.bodyMedium, color = tint, modifier = Modifier.testTag("outbox-state"))
            item.answer?.article?.takeIf { item.state == OutboxItem.State.DONE && item.answer?.kind != "article" && item.answer?.papers.isNullOrEmpty() && it.title.isNotEmpty() }?.let {
                Text(stringResource(R.string.outbox_from_article, it.title), style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (item.state == OutboxItem.State.SENDING && item.isFile && item.size > 0) {
                LinearProgressIndicator(progress = { (item.sent.toFloat() / item.size).coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth().padding(top = 4.dp, end = 8.dp))
            }
            if ((again != null && item.state == OutboxItem.State.FAILED) || (open != null && item.state == OutboxItem.State.DONE)) Row {
                if (again != null && item.state == OutboxItem.State.FAILED) TextButton(onClick = again, contentPadding = PaddingValues(horizontal = 0.dp)) { Text(stringResource(R.string.try_again)) }
                if (open != null && item.state == OutboxItem.State.DONE) TextButton(onClick = open, contentPadding = PaddingValues(horizontal = 0.dp), modifier = Modifier.testTag("outbox-open")) { Text(stringResource(R.string.open)) }
            }
        }
        if (item.state == OutboxItem.State.SENDING) CircularProgressIndicator(Modifier.padding(top = 4.dp, end = 8.dp).size(16.dp), strokeWidth = 2.dp)
    }
}

/** The state of an item in words, and its colour: waiting, on its way, what the computer made of it, or why not. */
@Composable
private fun said(item: OutboxItem): Pair<String, Color> {
    val answer = item.answer
    val reason = answer?.reason?.ifEmpty { null } ?: item.error?.let { words(it) }
    return when (item.state) {
        OutboxItem.State.WAITING -> stringResource(if (item.needsReading) R.string.outbox_to_read else R.string.outbox_waiting) to wisp.muted
        OutboxItem.State.SENDING ->
            (if (item.isFile && item.sent > 0) stringResource(R.string.outbox_sending_bytes, shownBytes(item.sent), shownBytes(item.size)) else stringResource(R.string.outbox_sending)) to wisp.accent
        OutboxItem.State.DONE -> done(answer) to wisp.accent
        OutboxItem.State.UNREAD -> {
            val head = stringResource(if (answer?.outcome == Added.Outcome.IN_TRASH) R.string.outbox_in_trash else R.string.outbox_unread)
            (if (reason != null && answer?.outcome != Added.Outcome.IN_TRASH) stringResource(R.string.outbox_with_reason, head, reason) else head) to wisp.warn
        }
        OutboxItem.State.FAILED -> {
            val head = stringResource(if (item.due) R.string.outbox_failed_again else R.string.outbox_failed)
            (if (reason != null) stringResource(R.string.outbox_with_reason, head, reason) else head) to wisp.warn
        }
    }
}

/** What the computer made of an item it took: 已加入 / 已在库里 / 存了这篇文章 / 认出 N 篇 / 已加入 N 篇. */
@Composable
private fun done(answer: Added?): String = when {
    answer == null -> stringResource(R.string.outbox_added)
    answer.whole && answer.papers.isNotEmpty() -> pluralStringResource(if (answer.outcome == Added.Outcome.ADDED) R.plurals.add_whole_kept else R.plurals.add_whole_held, answer.papers.size, answer.papers.size)
    answer.kind == "references" -> pluralStringResource(R.plurals.outbox_references, answer.count + answer.heldCount, answer.count + answer.heldCount) +
        (if (answer.heldCount > 0) stringResource(R.string.outbox_references_held, answer.heldCount) else "")
    answer.kind == "article" && answer.outcome == Added.Outcome.ADDED -> stringResource(R.string.outbox_article)
    answer.article != null && answer.papers.isNotEmpty() -> answer.papers.count { it.inLibrary }.let { n -> pluralStringResource(R.plurals.outbox_from_article_papers, n, n, answer.article!!.title) }
    answer.papers.size > 1 -> pluralStringResource(R.plurals.outbox_papers, answer.papers.count { it.inLibrary }, answer.papers.count { it.inLibrary })
    answer.outcome == Added.Outcome.HELD -> stringResource(R.string.outbox_held)
    else -> stringResource(R.string.outbox_added)
}

/** 「待发 N 项」 on the shelf while anything waits or is not done, opening the 待发箱. */
@Composable
fun OutboxShelfRow(state: AppState, open: () -> Unit) {
    val open_ = state.outboxItems.count { it.open }
    if (open_ == 0) return
    val sending = state.outboxItems.any { it.state == OutboxItem.State.SENDING }
    Row(
        Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 4.dp).fillMaxWidth().heightIn(min = 48.dp).background(wisp.bubble, RoundedCornerShape(12.dp))
            .clip(RoundedCornerShape(12.dp)).clickable(onClick = open).padding(horizontal = 12.dp, vertical = 10.dp).testTag("outbox-row"),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Outlined.Outbox, contentDescription = null, tint = wisp.accent, modifier = Modifier.size(22.dp))
        Spacer(Modifier.size(10.dp))
        Text(pluralStringResource(R.plurals.outbox_open, open_, open_), style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
        if (sending) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
        else Icon(Icons.AutoMirrored.Outlined.ArrowForwardIos, contentDescription = null, tint = wisp.muted, modifier = Modifier.size(14.dp))
    }
}

/** 「剪贴板里有一个链接」: one quiet row with the address and 添加, offered once for what was copied. */
@Composable
fun ClipRow(state: AppState) {
    val link = state.clipOffer ?: return
    Row(Modifier.padding(start = 16.dp, end = 4.dp, top = 6.dp, bottom = 2.dp).fillMaxWidth().testTag("clip-row"), verticalAlignment = Alignment.CenterVertically) {
        Icon(Icons.Outlined.ContentPaste, contentDescription = null, tint = wisp.muted, modifier = Modifier.size(20.dp))
        Spacer(Modifier.size(12.dp))
        Column(Modifier.weight(1f)) {
            Text(stringResource(R.string.clip_link), style = MaterialTheme.typography.bodyMedium)
            Text(link, style = MaterialTheme.typography.bodySmall, color = wisp.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        TextButton(onClick = { state.clipOffer = null; state.shared = Shared(link) }, modifier = Modifier.testTag("clip-add")) { Text(stringResource(R.string.add)) }
        IconButton(onClick = { state.clipOffer = null }) { Icon(Icons.Outlined.Close, contentDescription = stringResource(R.string.put_away), tint = wisp.muted, modifier = Modifier.size(18.dp)) }
    }
}
