package com.wisp.study.android.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.widget.Toast
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.CompareArrows
import androidx.compose.material.icons.automirrored.outlined.Notes
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.EditNote
import androidx.compose.material.icons.outlined.Forum
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.automirrored.outlined.MenuBook
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material.icons.outlined.Science
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.Summarize
import androidx.compose.material.icons.outlined.Topic
import androidx.compose.material.icons.outlined.Verified
import androidx.compose.material.icons.automirrored.outlined.HelpOutline
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import com.wisp.study.remote.Notebook
import com.wisp.study.remote.at
import com.wisp.study.remote.text
import kotlinx.serialization.json.JsonElement

/** A question a long press offers to ask at once: its label, and what is sent to the computer's assistant. */
class QuickQuestion(@StringRes val label: Int, @StringRes val question: Int, val icon: ImageVector) {
    companion object {
        /** About one paper: the assistant reads its full text. */
        val paper = listOf(
            QuickQuestion(R.string.q_summary_label, R.string.q_summary, Icons.Outlined.Summarize),
            QuickQuestion(R.string.q_methods_label, R.string.q_methods, Icons.Outlined.Science),
            QuickQuestion(R.string.q_conclusions_label, R.string.q_conclusions, Icons.Outlined.Verified),
            QuickQuestion(R.string.q_compare_label, R.string.q_compare, Icons.AutoMirrored.Outlined.CompareArrows),
        )

        /** About a library. */
        val library = listOf(
            QuickQuestion(R.string.q_topics_label, R.string.q_topics, Icons.Outlined.Topic),
            QuickQuestion(R.string.q_recent_label, R.string.q_recent, Icons.Outlined.Schedule),
            QuickQuestion(R.string.q_open_label, R.string.q_open, Icons.AutoMirrored.Outlined.HelpOutline),
        )

        /** A question about one note: what was marked and written, to be explained in its paper. */
        fun aboutNote(context: Context, note: Notebook.Note): String {
            val page = if (note.page > 0) context.getString(R.string.q_page, note.page) else ""
            if (note.quote.isNotEmpty()) {
                val mine = if (note.note.isEmpty()) "" else context.getString(R.string.q_note_mine, note.note)
                return context.getString(R.string.q_note_quote, page, note.quote, mine)
            }
            return context.getString(R.string.q_note_note, page, note.note)
        }
    }
}

fun copyText(context: Context, text: String) {
    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText("Wisp Study", text))
    // Android 13 and later say so themselves.
    if (android.os.Build.VERSION.SDK_INT < 33) Toast.makeText(context, R.string.copied, Toast.LENGTH_SHORT).show()
}

/** What a long press on a paper offers: quick questions, its PDF, notes and conversations, and copying what names it. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PaperActions(s: Screen, library: String, paper: JsonElement, close: () -> Unit) {
    val context = LocalContext.current
    val id = paper.at("id").text
    val title = paper.at("title").text
    val doi = paper.at("doi").text
    fun go(route: Route) { close(); s.open(route) }
    ActionSheet(title.ifEmpty { stringResource(R.string.untitled) }, close) {
        SheetHead(stringResource(R.string.quick_questions))
        for (quick in QuickQuestion.paper) {
            val question = stringResource(quick.question)
            SheetRow(quick.icon, stringResource(quick.label)) { go(Route.Assistant(library, id, null, title, ask = question)) }
        }
        SheetRow(Icons.Outlined.EditNote, stringResource(R.string.ask_own)) { go(Route.Assistant(library, id, null, title)) }
        HorizontalDivider(Modifier.padding(vertical = 6.dp), color = wisp.line, thickness = 0.5.dp)
        if (paper.at("fulltext").text != "missing") SheetRow(Icons.AutoMirrored.Outlined.MenuBook, stringResource(R.string.read_full)) { go(Route.Pdf(PdfTarget(library, id, "", title))) }
        SheetRow(Icons.AutoMirrored.Outlined.Notes, stringResource(R.string.notes)) { go(Route.Notes(library, id, title)) }
        SheetRow(Icons.Outlined.History, stringResource(R.string.history_conversations)) { go(Route.History(library, id, title)) }
        KeepOfflineRow(s, library, id, close) { icon, label, onClick -> SheetRow(icon, label, onClick) }
        HorizontalDivider(Modifier.padding(vertical = 6.dp), color = wisp.line, thickness = 0.5.dp)
        SheetRow(Icons.Outlined.ContentCopy, stringResource(R.string.copy_title)) { close(); copyText(context, title) }
        if (doi.isNotEmpty()) {
            SheetRow(Icons.Outlined.Link, stringResource(R.string.copy_doi)) { close(); copyText(context, doi) }
            val shareWord = stringResource(R.string.share)
            SheetRow(Icons.Outlined.Share, shareWord) {
                close()
                val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_SUBJECT, title).putExtra(Intent.EXTRA_TEXT, "$title\nhttps://doi.org/$doi")
                context.startActivity(Intent.createChooser(send, shareWord))
            }
        }
    }
}

/** What a long press on a library on the shelf offers: quick questions, its notes and conversations. */
@Composable
fun LibraryActions(s: Screen, library: JsonElement, close: () -> Unit) {
    val id = library.at("id").text
    val name = library.at("name").text
    fun go(route: Route) { close(); s.open(route) }
    ActionSheet(name, close) {
        SheetHead(stringResource(R.string.quick_questions))
        for (quick in QuickQuestion.library) {
            val question = stringResource(quick.question)
            SheetRow(quick.icon, stringResource(quick.label)) { go(Route.Assistant(id, null, null, name, ask = question)) }
        }
        SheetRow(Icons.Outlined.EditNote, stringResource(R.string.ask_own)) { go(Route.Assistant(id, null, null, name)) }
        HorizontalDivider(Modifier.padding(vertical = 6.dp), color = wisp.line, thickness = 0.5.dp)
        SheetRow(Icons.AutoMirrored.Outlined.Notes, stringResource(R.string.notes)) { go(Route.Notes(id, null, name)) }
        SheetRow(Icons.Outlined.History, stringResource(R.string.history_conversations)) { go(Route.History(id, null, name)) }
        KeepOfflineRow(s, id, null, close) { icon, label, onClick -> SheetRow(icon, label, onClick) }
    }
}

/** What a long press on a note offers. */
@Composable
fun NoteActions(s: Screen, note: Notebook.Note, close: () -> Unit) {
    val context = LocalContext.current
    fun go(route: Route) { close(); s.open(route) }
    ActionSheet(note.title, close) {
        if (note.copied.isNotEmpty()) SheetRow(Icons.Outlined.ContentCopy, stringResource(R.string.copy)) { close(); copyText(context, note.copied) }
        SheetRow(Icons.Outlined.Description, stringResource(R.string.open_paper)) { go(Route.Paper(note.library, note.paper, note.title)) }
        SheetRow(Icons.Outlined.Forum, stringResource(R.string.ask_about_note)) { go(Route.Assistant(note.library, note.paper, null, note.title, ask = QuickQuestion.aboutNote(context, note))) }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ActionSheet(title: String, close: () -> Unit, content: @Composable () -> Unit) {
    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = wisp.ground) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).navigationBarsPadding().padding(bottom = 8.dp).testTag("actions")) {
            if (title.isNotEmpty()) Text(title, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(start = 20.dp, end = 20.dp, bottom = 8.dp))
            content()
        }
    }
}

@Composable
private fun SheetHead(text: String) {
    Row(Modifier.padding(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(Icons.Outlined.AutoAwesome, contentDescription = null, tint = wisp.accent, modifier = Modifier.size(16.dp))
        Spacer(Modifier.size(6.dp))
        Text(text, style = MaterialTheme.typography.labelLarge, color = wisp.muted)
    }
}

@Composable
private fun SheetRow(icon: ImageVector, label: String, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(onClick = onClick).padding(horizontal = 20.dp, vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(icon, contentDescription = null, tint = wisp.accent, modifier = Modifier.size(22.dp))
        Spacer(Modifier.size(16.dp))
        Text(label, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.weight(1f))
    }
}
