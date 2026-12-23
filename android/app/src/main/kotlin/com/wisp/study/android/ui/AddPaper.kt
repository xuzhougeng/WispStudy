package com.wisp.study.android.ui

import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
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
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.AttachFile
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.PictureAsPdf
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material3.IconButton
import androidx.compose.foundation.background
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import android.widget.Toast
import com.wisp.study.android.Incoming
import com.wisp.study.android.Shared
import com.wisp.study.android.SharedFile
import com.wisp.study.android.Sharing
import com.wisp.study.remote.Keeping
import com.wisp.study.remote.OutboxItem
import com.wisp.study.remote.jsonOf
import androidx.compose.material3.Switch
import androidx.compose.foundation.clickable
import com.wisp.study.remote.Presence
import com.wisp.study.remote.WeChat
import androidx.compose.ui.res.pluralStringResource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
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
import androidx.compose.runtime.DisposableEffect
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
import com.wisp.study.android.R
import com.wisp.study.remote.Added
import com.wisp.study.remote.Peer
import com.wisp.study.remote.PeerError
import com.wisp.study.remote.at
import com.wisp.study.remote.list
import com.wisp.study.remote.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** One 添加文献 as the sheet follows it: what is typed or shared, the library it goes to, and what came of it. */
private class Adding(text: String, files: List<SharedFile>, notes: List<String>, library: String?) {
    sealed class Phase {
        data object Typing : Phase()
        /** The demo: the add asked of the demo's peer, which adds nothing. */
        data object Waiting : Phase()
        /** A 公众号 article of the items read in the app's web view before they go. */
        data class Reading(val ids: List<String>, val item: String, val url: String) : Phase()
        /** The items made of it in the 待发箱, followed there until the computer answered each. */
        data class Sent(val ids: List<String>) : Phase()
        data class Failed(val error: PeerError) : Phase()
    }

    var text by mutableStateOf(text)
    val files = mutableStateListOf<SharedFile>().apply { addAll(files) }
    /** Why some files were left out. */
    var notes by mutableStateOf(notes)
    var library by mutableStateOf(library)
    /** 整篇收进来 and the tag (`Keeping`). */
    var whole by mutableStateOf(false)
    var tag by mutableStateOf("")
    /** The chosen library's tags, as the computer said them. */
    var tags by mutableStateOf(emptyList<String>())
    var phase by mutableStateOf<Phase>(Phase.Typing)
    /** The page open in the app over the sheet (收这一页), and the last item kept there. */
    var page by mutableStateOf<String?>(null)
    var kept by mutableStateOf<String?>(null)
    /** The items seen on their way: one of them waiting again means the computer went away meanwhile. */
    val seen = mutableStateListOf<String>()
}

/**
 * 添加文献: a paper added to a library of the computer by what the person types, pastes or shares (a DOI, a PMID, an
 * arXiv number, the address of its page, its PDF or an article that names it), or by files (PDFs, a file of
 * references). It goes by the 待发箱: with the computer there the sheet waits for its answer as the computer looks the
 * record up and a PDF (up to two minutes, going on when the sheet is closed); with it away the sheet says the item
 * waits on the phone and closes. [library] is the library it goes to; null offers the libraries to choose from (shared
 * from another app: the last used is chosen; offline, the libraries the shelf kept). [open] opens the paper added.
 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun AddPaperSheet(state: AppState, peer: Peer, library: String?, shared: Shared? = null, libraryName: String = "", open: (Route) -> Unit, close: () -> Unit) {
    val context = LocalContext.current
    val adding = remember { Adding(shared?.text ?: "", shared?.files.orEmpty(), shared?.notes.orEmpty(), library) }
    val libraries = state.hello?.libraries.list
    // Shared from another app: the library last used, else the first.
    LaunchedEffect(libraries) {
        if (adding.library == null && libraries.isNotEmpty()) {
            adding.library = libraries.firstOrNull { it.at("id").text == LastLibrary.get(context) }?.at("id")?.text ?: libraries.first().at("id").text
        }
    }
    LaunchedEffect(Unit) {
        adding.whole = LastWhole.get(context)
        if (library == null && state.hello == null) state.sayHello()
    }
    // The chosen library's tags, offered beside the tag's field.
    LaunchedEffect(adding.library) {
        val chosen = adding.library ?: return@LaunchedEffect
        adding.tags = emptyList()
        if (peer.isDemo) return@LaunchedEffect
        adding.tags = try { peer.call("library_status", jsonOf("library" to chosen)).json.at("tags").list.map { it.at("tag").text }.filter { it.isNotEmpty() } } catch (e: CancellationException) { throw e } catch (e: Exception) { emptyList() }
    }
    val scope = rememberCoroutineScope()
    // Files chosen here are copied at once, as shared ones are.
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        scope.launch {
            val copied = withContext(Dispatchers.IO) { uris.map { Incoming.copy(context, it) } }
            adding.files.addAll(copied.mapNotNull { it.first })
            adding.notes = adding.notes + copied.mapNotNull { it.second }
        }
    }
    val leave = {
        // What was shared and not added is let go; what went into the 待发箱 is the 待发箱's.
        if (adding.phase == Adding.Phase.Typing) Incoming.letGo(adding.files)
        close()
    }

    /** The items made go: the sheet waits for their answers with the computer there, else says they wait and closes. */
    fun go(ids: List<String>) {
        if (state.presence == Presence.HERE || state.presence == Presence.CONNECTING) {
            adding.seen.clear()
            adding.phase = Adding.Phase.Sent(ids)
            state.sendOutbox()
        } else {
            Toast.makeText(context, R.string.outbox_away, Toast.LENGTH_LONG).show()
            close()
        }
    }

    /** The library's name as the shelf knows it. */
    fun nameOf(id: String) = libraries.firstOrNull { it.at("id").text == id }?.at("name")?.text ?: libraryName.ifEmpty { id }

    fun send() {
        val to = adding.library ?: return
        val typed = adding.text.trim()
        if (typed.isEmpty() && adding.files.isEmpty()) return
        LastLibrary.set(context, to)
        if (peer.isDemo) {
            adding.phase = Adding.Phase.Waiting
            state.scope.launch {
                adding.phase = try { peer.add(to, typed); Adding.Phase.Typing } catch (e: PeerError) { Adding.Phase.Failed(e) } catch (e: CancellationException) { throw e } catch (e: Exception) { Adding.Phase.Failed(PeerError(PeerError.Code.FAILED, e.message)) }
            }
            return
        }
        val keeping = Keeping(adding.whole && Keeping.holdsPage(typed), adding.tag)
        val (made, notes) = state.addToOutbox(to, nameOf(to), typed, adding.files.toList(), keeping)
        adding.files.clear()
        adding.notes = notes
        if (made.isEmpty()) return
        adding.text = ""
        // A 公众号 article is read here first, where a browser is: 微信 shows it to nothing else.
        val unread = made.firstOrNull { it.needsReading }
        if (unread != null) adding.phase = Adding.Phase.Reading(made.map { it.id }, unread.id, WeChat.address(unread.text) ?: unread.text)
        else go(made.map { it.id })
    }

    adding.page?.let { url ->
        PageKeeper(
            url,
            keep = { page ->
                val to = adding.library
                if (to == null) context.getString(R.string.add_no_library)
                else {
                    val (item, problem) = state.keepPage(to, nameOf(to), page, adding.tag)
                    if (item != null) { LastLibrary.set(context, to); adding.kept = item.id; state.sendOutbox() }
                    problem
                }
            },
            // The sheet follows the last page kept, as it follows any other item.
            close = { adding.page = null; adding.kept?.let { adding.text = ""; go(listOf(it)) } },
        )
    }

    ModalBottomSheet(onDismissRequest = leave, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = wisp.ground) {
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
                    for (file in adding.files) FileChip(file) { adding.files.remove(file); Incoming.letGo(listOf(file)) }
                    if (adding.files.isNotEmpty() && adding.files.all { it.name.endsWith(".pdf", true) }) {
                        TextButton(onClick = {
                            scope.launch {
                                if (state.reading.take(adding.files.toList())) { leave(); state.reading.show = true }
                                else state.reading.problem?.let { adding.notes = adding.notes + it }
                            }
                        }) { Text(stringResource(R.string.keep_on_phone)) }
                    }
                    for (note in adding.notes) Text(note, style = MaterialTheme.typography.bodyMedium, color = wisp.warn, modifier = Modifier.testTag("add-file-note"))
                    OutlinedTextField(
                        value = adding.text, onValueChange = { adding.text = it },
                        placeholder = { Text(stringResource(R.string.add_hint)) },
                        minLines = if (adding.files.isEmpty()) 3 else 1, maxLines = 8, shape = RoundedCornerShape(12.dp),
                        colors = OutlinedTextFieldDefaults.colors(unfocusedBorderColor = wisp.line),
                        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
                        modifier = Modifier.fillMaxWidth().testTag("add-text"),
                    )
                    Text(stringResource(if (adding.files.isEmpty()) R.string.add_note else R.string.add_files_note), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
                    if (!peer.isDemo) Keeping.pageToOpen(adding.text)?.let { url ->
                        Column {
                            TextButton(onClick = { adding.kept = null; adding.page = url }, enabled = adding.library != null, contentPadding = PaddingValues(horizontal = 0.dp), modifier = Modifier.testTag("open-page")) {
                                Icon(Icons.Outlined.Language, contentDescription = null, modifier = Modifier.size(18.dp))
                                Spacer(Modifier.size(6.dp))
                                Text(stringResource(R.string.page_open))
                            }
                            Text(stringResource(R.string.page_open_note), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
                        }
                    }
                    if (adding.text.isNotBlank()) KeepingFields(adding, page = Keeping.holdsPage(adding.text)) { LastWhole.set(context, it) }
                    FlowRow(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.Center) {
                        TextButton(onClick = { paste(context)?.let { adding.text = it } }) {
                            Icon(Icons.Outlined.ContentPaste, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.size(6.dp))
                            Text(stringResource(R.string.paste))
                        }
                        TextButton(onClick = { pick.launch(Sharing.PICKED) }, modifier = Modifier.testTag("add-attach")) {
                            Icon(Icons.Outlined.AttachFile, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.size(6.dp))
                            Text(stringResource(R.string.add_attach))
                        }
                        Spacer(Modifier.weight(1f))
                        Button(onClick = ::send, enabled = (adding.text.isNotBlank() || adding.files.isNotEmpty()) && adding.library != null, shape = RoundedCornerShape(14.dp), modifier = Modifier.testTag("add")) {
                            Text(stringResource(R.string.add))
                        }
                    }
                }
                Adding.Phase.Waiting -> Waiting(stringResource(R.string.add_waiting))
                is Adding.Phase.Reading -> {
                    DisposableEffect(phase.item) {
                        state.readingArticle = phase.item
                        onDispose { if (state.readingArticle == phase.item) state.readingArticle = null }
                    }
                    ArticleReader(
                        phase.url,
                        read = { article -> state.outbox?.read(phase.item, article); go(phase.ids) },
                        // No network: the item waits unread; the 待发箱 opens it once the phone is online.
                        failed = { Toast.makeText(context, R.string.outbox_read_later, Toast.LENGTH_LONG).show(); close() },
                    )
                    Buttons(open = null, again = null, another = null, done = close)
                }
                is Adding.Phase.Sent -> Sent(state, adding, phase, open = { route -> close(); open(route) }, done = close)
                is Adding.Phase.Failed -> {
                    Said(Icons.Outlined.ErrorOutline, wisp.warn, if (phase.error.code == PeerError.Code.NOT_IN_DEMO) stringResource(R.string.add_demo) else words(phase.error), null)
                    Buttons(open = null, again = null, another = { adding.phase = Adding.Phase.Typing }, done = close)
                }
            }
        }
    }
}

@Composable
private fun Waiting(said: String) {
    Row(Modifier.fillMaxWidth().heightIn(min = 96.dp), verticalAlignment = Alignment.CenterVertically) {
        CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.5.dp)
        Spacer(Modifier.size(14.dp))
        Text(said, style = MaterialTheme.typography.bodyLarge, color = wisp.muted)
    }
}

/** A file shared in or chosen, with its size, and the way to leave it out. */
@Composable
private fun FileChip(file: SharedFile, remove: () -> Unit) {
    Row(Modifier.fillMaxWidth().background(wisp.bubble, RoundedCornerShape(10.dp)).padding(start = 12.dp, top = 4.dp, bottom = 4.dp).testTag("add-file"), verticalAlignment = Alignment.CenterVertically) {
        Icon(if (file.name.lowercase().endsWith(".pdf")) Icons.Outlined.PictureAsPdf else Icons.Outlined.Description, contentDescription = null, tint = wisp.muted, modifier = Modifier.size(20.dp))
        Spacer(Modifier.size(10.dp))
        Column(Modifier.weight(1f)) {
            Text(file.name, style = MaterialTheme.typography.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(shownBytes(file.size), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
        }
        IconButton(onClick = remove) { Icon(Icons.Outlined.Close, contentDescription = stringResource(R.string.add_remove_file), tint = wisp.muted, modifier = Modifier.size(18.dp)) }
    }
}

/**
 * The items of this add as the 待发箱 follows them: a spinner while the computer works, then what it made of them. One
 * text is said as before (已加入 with what became of the PDF, or why not); files and several items as the 待发箱's rows.
 * The computer gone away meanwhile: the items wait on the phone, and the sheet says so.
 */
@Composable
private fun Sent(state: AppState, adding: Adding, phase: Adding.Phase.Sent, open: (Route) -> Unit, done: () -> Unit) {
    val items = phase.ids.mapNotNull { id -> state.outboxItems.firstOrNull { it.id == id } }
    LaunchedEffect(items) { items.filter { it.state == OutboxItem.State.SENDING && it.id !in adding.seen }.forEach { adding.seen += it.id } }
    val away = items.any { it.state == OutboxItem.State.WAITING && it.id in adding.seen } ||
        (items.any { !it.ended && it.state != OutboxItem.State.FAILED } && state.presence in setOf(Presence.AWAY, Presence.OFFLINE, Presence.UNPAIRED))
    val settled = items.all { it.ended || it.state == OutboxItem.State.FAILED }
    val another = { adding.phase = Adding.Phase.Typing }
    when {
        items.isEmpty() -> Buttons(open = null, again = null, another = another, done = done)
        away -> {
            Said(Icons.Outlined.Schedule, wisp.muted, stringResource(R.string.outbox_away), null)
            Buttons(open = null, again = null, another = another, done = done)
        }
        !settled -> {
            Waiting(stringResource(if (items.any { it.isFile }) R.string.add_sending else R.string.add_waiting))
            if (items.size > 1 || items.any { it.isFile }) for (item in items) OutboxRow(item, again = null, open = null)
        }
        items.size == 1 && (!items[0].isFile || items[0].page.isNotEmpty()) -> {
            val item = items[0]
            val added = item.answer
            if (added != null) Outcome(added) else Said(Icons.Outlined.ErrorOutline, wisp.warn, item.error?.let { words(it) } ?: stringResource(R.string.add_failed), null)
            Buttons(
                open = opener(item)?.let { route -> { open(route) } },
                again = if (item.state == OutboxItem.State.FAILED) ({ adding.seen.remove(item.id); again(state, item) }) else null,
                another = another, done = done,
            )
        }
        else -> {
            for (item in items) OutboxRow(item, again = { adding.seen.remove(item.id); again(state, item) }, open = opener(item)?.let { route -> { open(route) } })
            Buttons(open = null, again = null, another = another, done = done)
        }
    }
}

/**
 * 整篇收进来 and a tag, under a text to add: the switch for a web page only, the tag for any text, with the library's
 * tags as chips to take one. docs/dev/mobile.md, "整篇收进来 and a tag".
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun KeepingFields(adding: Adding, page: Boolean, turned: (Boolean) -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (page) {
            Row(Modifier.fillMaxWidth().clickable { adding.whole = !adding.whole; turned(adding.whole) }.testTag("add-whole"), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.add_whole), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                Spacer(Modifier.size(12.dp))
                Switch(checked = adding.whole, onCheckedChange = { adding.whole = it; turned(it) })
            }
            Text(stringResource(R.string.add_whole_note), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
        }
        OutlinedTextField(
            value = adding.tag, onValueChange = { adding.tag = it }, singleLine = true,
            placeholder = { Text(stringResource(R.string.add_tag_hint)) }, shape = RoundedCornerShape(12.dp),
            colors = OutlinedTextFieldDefaults.colors(unfocusedBorderColor = wisp.line),
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false),
            modifier = Modifier.fillMaxWidth().testTag("add-tag"),
        )
        if (adding.tags.isNotEmpty()) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.testTag("add-tags")) {
                for (known in adding.tags.take(12)) {
                    FilterChip(
                        selected = known == adding.tag.trim(), onClick = { adding.tag = if (known == adding.tag.trim()) "" else known }, label = { Text(known) },
                        colors = FilterChipDefaults.filterChipColors(selectedContainerColor = wisp.accent.copy(alpha = 0.16f), selectedLabelColor = wisp.ink),
                    )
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
            // An article kept as it is, or one whose papers were added: said as such, with where the papers came from.
            val fromArticle = added.article?.takeIf { added.kind != "article" && added.papers.isNotEmpty() }
            val shown = when {
                added.whole && added.papers.isNotEmpty() -> pluralStringResource(if (added.outcome == Added.Outcome.ADDED) R.plurals.add_whole_kept else R.plurals.add_whole_held, added.papers.size, added.papers.size)
                added.kind == "article" && added.outcome == Added.Outcome.ADDED -> stringResource(R.string.outbox_with_reason, stringResource(R.string.outbox_article), title)
                fromArticle != null -> added.papers.count { it.inLibrary }.let { n -> pluralStringResource(R.plurals.outbox_from_article_papers, n, n, fromArticle.title) }
                else -> said
            }
            val under = listOfNotNull(
                if (fromArticle != null || added.whole) added.papers.joinToString("\n") { "· " + it.title.ifEmpty { it.reason } }.ifEmpty { null } else pdf.takeIf { added.kind != "article" },
                added.tag.takeIf { it.isNotEmpty() }?.let { stringResource(R.string.add_tagged, it) },
            ).joinToString("\n").ifEmpty { null }
            Said(if (added.outcome == Added.Outcome.ADDED) Icons.Outlined.CheckCircle else Icons.Outlined.Info, wisp.accent, shown, under)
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
private fun Buttons(open: (() -> Unit)?, again: (() -> Unit)?, another: (() -> Unit)?, done: () -> Unit) {
    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(4.dp, Alignment.End)) {
        if (another != null) TextButton(onClick = another, modifier = Modifier.testTag("add-another")) { Text(stringResource(R.string.add_another)) }
        if (again != null) TextButton(onClick = again) { Text(stringResource(R.string.try_again)) }
        if (open != null) TextButton(onClick = open, modifier = Modifier.testTag("add-open")) { Text(stringResource(R.string.open)) }
        Button(onClick = done, shape = RoundedCornerShape(14.dp), modifier = Modifier.testTag("add-done")) { Text(stringResource(R.string.done)) }
    }
}

/** The clipboard's text, if any. */
private fun paste(context: Context): String? =
    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()?.takeIf { it.isNotBlank() }
