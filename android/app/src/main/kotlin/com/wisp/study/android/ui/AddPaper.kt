package com.wisp.study.android.ui

import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import com.wisp.study.android.AppState
import com.wisp.study.android.Makings
import com.wisp.study.android.R
import com.wisp.study.remote.Added
import com.wisp.study.remote.Peer
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.at
import com.wisp.study.remote.list
import com.wisp.study.remote.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** One 添加文献 as the sheet follows it: what is typed, the library it goes to, and what came of it. */
private class Adding(text: String, library: String?) {
    sealed class Phase {
        data object Typing : Phase()
        data object Waiting : Phase()
        data class Came(val added: Added) : Phase()
        data class Failed(val error: PeerError) : Phase()
    }

    var text by mutableStateOf(text)
    var library by mutableStateOf(library)
    var phase by mutableStateOf<Phase>(Phase.Typing)
}

/**
 * 添加文献: a paper added to a library of the computer by what the person types, pastes or shares (a DOI, a PMID, an
 * arXiv number, the address of its page or PDF). The computer looks the record up, adds it, and looks for an open PDF
 * of it; that takes up to two minutes, and goes on when the sheet is closed (the library's list is read again when it
 * is done). [library] is the library it goes to; null offers the computer's libraries to choose from (text shared
 * from another app). [open] opens the paper added.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun AddPaperSheet(state: AppState, peer: Peer, library: String?, text: String = "", libraryName: String = "", open: (Route) -> Unit, close: () -> Unit) {
    val context = LocalContext.current
    val adding = remember { Adding(text, library) }
    val libraries = state.hello?.libraries.list
    // Shared from another app: the library last opened, else the first.
    LaunchedEffect(libraries) {
        if (adding.library == null && libraries.isNotEmpty()) {
            adding.library = libraries.firstOrNull { it.at("id").text == LastLibrary.get(context) }?.at("id")?.text ?: libraries.first().at("id").text
        }
    }
    LaunchedEffect(Unit) { if (library == null && state.hello == null) state.sayHello() }

    fun send() {
        val to = adding.library ?: return
        val typed = adding.text.trim()
        if (typed.isEmpty()) return
        adding.phase = Adding.Phase.Waiting
        // On the app's scope: the computer goes on when the sheet is closed, and the library is read again after.
        state.scope.launch {
            adding.phase = try {
                val added = peer.add(to, typed)
                if (added.inLibrary) state.addedTo(to)
                Adding.Phase.Came(added)
            } catch (e: PeerError) {
                Adding.Phase.Failed(e)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Adding.Phase.Failed(PeerError(PeerError.Code.FAILED, e.message))
            }
        }
    }

    ModalBottomSheet(onDismissRequest = close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = wisp.ground) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).imePadding().navigationBarsPadding().padding(start = 20.dp, end = 20.dp, bottom = 16.dp).testTag("add-paper"),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Column {
                Text(stringResource(R.string.add_paper), style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
                if (library != null && libraryName.isNotEmpty()) Text(stringResource(R.string.add_to, libraryName), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
            }
            when (val phase = adding.phase) {
                Adding.Phase.Typing -> {
                    if (library == null) Chooser(state, libraries, adding.library) { adding.library = it }
                    OutlinedTextField(
                        value = adding.text, onValueChange = { adding.text = it },
                        placeholder = { Text(stringResource(R.string.add_hint)) },
                        minLines = 3, maxLines = 8, shape = RoundedCornerShape(12.dp),
                        colors = OutlinedTextFieldDefaults.colors(unfocusedBorderColor = wisp.line),
                        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
                        modifier = Modifier.fillMaxWidth().testTag("add-text"),
                    )
                    Text(stringResource(R.string.add_note), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        TextButton(onClick = { paste(context)?.let { adding.text = it } }) {
                            Icon(Icons.Outlined.ContentPaste, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.size(6.dp))
                            Text(stringResource(R.string.paste))
                        }
                        Spacer(Modifier.weight(1f))
                        Button(onClick = ::send, enabled = adding.text.isNotBlank() && adding.library != null, shape = RoundedCornerShape(14.dp), modifier = Modifier.testTag("add")) {
                            Text(stringResource(R.string.add))
                        }
                    }
                }
                Adding.Phase.Waiting -> Row(Modifier.fillMaxWidth().heightIn(min = 96.dp), verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.5.dp)
                    Spacer(Modifier.size(14.dp))
                    Text(stringResource(R.string.add_waiting), style = MaterialTheme.typography.bodyLarge, color = wisp.muted)
                }
                is Adding.Phase.Came -> {
                    val added = phase.added
                    Outcome(added)
                    Buttons(
                        open = if (added.inLibrary) ({ close(); open(Route.Paper(added.library.ifEmpty { adding.library ?: "" }, added.paperId, added.title)) }) else null,
                        again = if (added.mayPass) ::send else null,
                        another = { if (added.inLibrary) adding.text = ""; adding.phase = Adding.Phase.Typing },
                        done = close,
                    )
                }
                is Adding.Phase.Failed -> {
                    Said(Icons.Outlined.ErrorOutline, wisp.warn, if (phase.error.code == PeerError.Code.NOT_IN_DEMO) stringResource(R.string.add_demo) else words(phase.error), null)
                    Buttons(open = null, again = if (Makings.mayPass(phase.error)) ::send else null, another = { adding.phase = Adding.Phase.Typing }, done = close)
                }
            }
        }
    }
}

/** The libraries of the computer to add to, as chips; the one chosen marked. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Chooser(state: AppState, libraries: List<kotlinx.serialization.json.JsonElement>, chosen: String?, choose: (String) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(stringResource(R.string.add_to_library), style = MaterialTheme.typography.labelLarge, color = wisp.muted)
        if (libraries.isEmpty()) {
            if (state.hello == null) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
            else Text(stringResource(R.string.add_no_library), style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.testTag("add-libraries")) {
            for (library in libraries) {
                val id = library.at("id").text
                FilterChip(
                    selected = id == chosen, onClick = { choose(id) }, label = { Text(library.at("name").text) },
                    colors = FilterChipDefaults.filterChipColors(selectedContainerColor = wisp.accent.copy(alpha = 0.16f), selectedLabelColor = wisp.ink),
                )
            }
        }
    }
}

/** What came of it, plainly: the paper added or already there with its PDF, or why not. */
@Composable
private fun Outcome(added: Added) {
    val title = added.title.ifEmpty { stringResource(R.string.untitled) }
    when (added.outcome) {
        Added.Outcome.ADDED, Added.Outcome.HELD -> {
            val said = if (added.outcome == Added.Outcome.ADDED) stringResource(R.string.add_added, title) else stringResource(R.string.add_held, title)
            val pdf = when (added.pdf) {
                Added.Pdf.SAVED -> stringResource(R.string.add_pdf_saved)
                Added.Pdf.HAD -> stringResource(R.string.add_pdf_had)
                Added.Pdf.NONE -> if (added.pdfReason.isEmpty()) stringResource(R.string.add_pdf_none_plain) else stringResource(R.string.add_pdf_none, added.pdfReason)
                null -> null
            }
            Said(if (added.outcome == Added.Outcome.ADDED) Icons.Outlined.CheckCircle else Icons.Outlined.Info, wisp.accent, said, pdf)
        }
        else -> Said(Icons.Outlined.ErrorOutline, wisp.warn, added.reason.ifEmpty { stringResource(if (added.outcome == Added.Outcome.NOT_FOUND) R.string.add_not_found else R.string.add_failed) }, null)
    }
}

@Composable
private fun Said(icon: ImageVector, tint: androidx.compose.ui.graphics.Color, said: String, under: String?) {
    Row(Modifier.fillMaxWidth().padding(vertical = 8.dp).testTag("add-outcome"), verticalAlignment = Alignment.Top) {
        Icon(icon, contentDescription = null, tint = tint, modifier = Modifier.size(24.dp))
        Spacer(Modifier.size(12.dp))
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(said, style = MaterialTheme.typography.bodyLarge)
            if (under != null) Text(under, style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
        }
    }
}

/** 打开 (the paper, when there is one), 再试一次 (when it may pass), 再添加一篇 and 完成. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Buttons(open: (() -> Unit)?, again: (() -> Unit)?, another: () -> Unit, done: () -> Unit) {
    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.End)) {
        TextButton(onClick = another, modifier = Modifier.testTag("add-another")) { Text(stringResource(R.string.add_another)) }
        if (again != null) TextButton(onClick = again) { Text(stringResource(R.string.try_again)) }
        if (open != null) TextButton(onClick = open, modifier = Modifier.testTag("add-open")) { Text(stringResource(R.string.open)) }
        Button(onClick = done, shape = RoundedCornerShape(14.dp), modifier = Modifier.testTag("add-done")) { Text(stringResource(R.string.done)) }
    }
}

/** The clipboard's text, if any. */
private fun paste(context: Context): String? =
    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()?.takeIf { it.isNotBlank() }
