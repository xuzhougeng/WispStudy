package com.wisp.study.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.wisp.study.android.AppState
import com.wisp.study.android.BuildConfig
import com.wisp.study.android.R
import com.wisp.study.remote.OfflineShelf
import com.wisp.study.remote.Relays
import com.wisp.study.android.Updates
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.net.URI
import java.text.DateFormat
import java.util.Date

/** 设置: the computer paired and 取消配对, the PDFs' and podcasts' cache and clearing it, the update check, privacy and 关于. */
@Composable
fun SettingsScreen(s: Screen) {
    val state = s.state
    val scope = rememberCoroutineScope()
    // What 检查更新 said is for this visit to 设置.
    DisposableEffect(Unit) { onDispose { state.updates.forgetAsked() } }
    var cache by remember { mutableStateOf<Long?>(null) }
    var sounds by remember { mutableStateOf<Long?>(null) }
    var kept by remember { mutableStateOf<Long?>(null) }
    var unpairing by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { withContext(Dispatchers.IO) { cache = state.cache.size(); sounds = state.listening.cache.size(); kept = OfflineShelf.size(state.offline) } }

    Column(Modifier.fillMaxSize()) {
        Bar(stringResource(R.string.settings), onBack = s.back)
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            val pairing = state.pairing
            if (state.mode == AppState.Mode.DEMO) {
                SectionHead(stringResource(R.string.demo))
                Paragraph(stringResource(R.string.settings_demo))
                Button(stringResource(R.string.leave_demo), "leave") { state.leaveDemo() }
            } else if (pairing != null) {
                SectionHead(stringResource(R.string.paired_computer))
                Labeled(stringResource(R.string.computer), state.hello?.name?.ifEmpty { null } ?: pairing.name)
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(R.string.status), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                    PresenceBadge(state.presence, "")
                }
                // Which way the computer is reached now: its own relay on this network, or the far one (step 5); a pairing
                // whose only relay is the computer's own (no relay elsewhere learnt) reaches it on this network alone.
                val route = state.route
                val host = { url: String -> runCatching { URI(url).host }.getOrNull() ?: url }
                val localOnly = Relays.isLocal(host(pairing.relay))
                if (route == null) Labeled(stringResource(R.string.relay), if (localOnly) stringResource(R.string.relay_none) else host(pairing.relay))
                else Labeled(stringResource(R.string.reached_by), stringResource(if (localOnly) R.string.route_local_only else if (route.near) R.string.route_near else R.string.route_far, host(route.url)))
                Labeled(stringResource(R.string.paired_on), DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(pairing.pairedAtMs)))
                state.hello?.app?.takeIf { it.isNotEmpty() }?.let { Labeled(stringResource(R.string.computer_version), it) }
                Button(stringResource(R.string.unpair), "unpair", danger = true) { unpairing = true }
                Small(stringResource(R.string.unpair_note))
            }

            SectionHead(stringResource(R.string.outbox))
            Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { s.open(Route.Outbox) }.padding(horizontal = 16.dp, vertical = 10.dp).testTag("settings-outbox"), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.outbox), style = MaterialTheme.typography.bodyLarge, color = wisp.accent, modifier = Modifier.weight(1f))
                val open = state.outboxItems.count { it.open }
                if (open > 0) Text(pluralStringResource(R.plurals.outbox_open, open, open), style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
            }
            Small(stringResource(R.string.outbox_settings_note))

            SectionHead(stringResource(R.string.cache))
            Labeled(stringResource(R.string.pdf_cache), cache?.let(::shownBytes) ?: "…")
            Labeled(stringResource(R.string.podcast_cache), sounds?.let(::shownBytes) ?: "…")
            Labeled(stringResource(R.string.offline_cache), kept?.let(::shownBytes) ?: "…")
            Button(stringResource(R.string.clear_cache), "clear-cache", enabled = (cache ?: 0L) + (sounds ?: 0L) + (kept ?: 0L) > 0L) {
                // The sound playing now stays: what is cleared is what is not in use.
                val playing = state.listening.inUse()
                scope.launch {
                    withContext(Dispatchers.IO) {
                        state.cache.clear(); state.listening.cache.clear(keep = playing); OfflineShelf.clear(state.offline)
                        cache = state.cache.size(); sounds = state.listening.cache.size(); kept = OfflineShelf.size(state.offline)
                    }
                }
            }
            Small(stringResource(R.string.cache_note))

            SectionHead(stringResource(R.string.updates))
            Row(Modifier.fillMaxWidth().clickable { state.updates.turn(!state.updates.enabled) }.padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(stringResource(R.string.check_updates), style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
                Spacer(Modifier.size(12.dp))
                Switch(checked = state.updates.enabled, onCheckedChange = { state.updates.turn(it) })
            }
            Button(stringResource(R.string.check_now), "check-updates", enabled = state.updates.asked != Updates.Asked.Checking) { state.updates.checkNow() }
            when (val asked = state.updates.asked) {
                Updates.Asked.Checking -> Small(stringResource(R.string.update_checking))
                Updates.Asked.Current -> Small(stringResource(R.string.update_current, BuildConfig.VERSION_NAME))
                Updates.Asked.DebugBuild -> Small(stringResource(R.string.update_debug))
                is Updates.Asked.Failed -> Text(stringResource(failure(asked.why)), style = MaterialTheme.typography.bodySmall, color = wisp.gone, modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp).testTag("check-failed"))
                null -> {}
            }
            UpdateNote(state, Modifier.padding(horizontal = 16.dp, vertical = 6.dp))
            Small(stringResource(R.string.updates_note))

            SectionHead(stringResource(R.string.privacy))
            Paragraph(stringResource(R.string.privacy_body))
            Paragraph(stringResource(R.string.privacy_camera))

            SectionHead(stringResource(R.string.about))
            Labeled(stringResource(R.string.version), BuildConfig.VERSION_NAME)
            Paragraph(stringResource(R.string.about_body))
            Small(stringResource(R.string.licences))
        }
    }
    if (unpairing) AlertDialog(
        onDismissRequest = { unpairing = false },
        title = { Text(stringResource(R.string.unpair_title)) },
        text = { Text(stringResource(R.string.unpair_note)) },
        confirmButton = { TextButton(onClick = { unpairing = false; state.unpair() }, modifier = Modifier.testTag("confirm-unpair")) { Text(stringResource(R.string.unpair), color = wisp.gone) } },
        dismissButton = { TextButton(onClick = { unpairing = false }) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun Paragraph(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp))
}

@Composable
private fun Small(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp))
}

@Composable
private fun Button(label: String, tag: String, danger: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable(enabled = enabled, onClick = onClick).padding(horizontal = 16.dp, vertical = 10.dp).testTag(tag), verticalAlignment = Alignment.CenterVertically) {
        Text(label, style = MaterialTheme.typography.bodyLarge, color = when { !enabled -> wisp.muted; danger -> wisp.gone; else -> wisp.accent })
    }
}
