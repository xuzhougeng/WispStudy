package com.wisp.study.android.ui

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.AppState
import com.wisp.study.android.R
import com.wisp.study.android.Updates
import com.wisp.study.remote.Update

/**
 * A newer release, offered on the welcome screen, the shelf and 设置: its version and notes with 更新 and 以后再说,
 * then the download's progress, the check, the system's permission explained before it is asked for, and what
 * failed, each in the same card.
 */
@Composable
fun UpdateNote(state: AppState, modifier: Modifier = Modifier) {
    val updates = state.updates
    val release = updates.offered ?: return
    val context = LocalContext.current
    val step = updates.step
    val head = when (step) {
        is Updates.Step.Downloading -> stringResource(R.string.update_downloading, release.version, shownBytes(step.got), shownBytes(step.whole))
        Updates.Step.Verifying -> stringResource(R.string.update_verifying)
        Updates.Step.Permission -> stringResource(R.string.update_permission)
        Updates.Step.Handed -> stringResource(R.string.update_handed)
        else -> stringResource(R.string.update_offer, release.version)
    }
    Note(head, modifier.testTag("update")) {
        when (step) {
            Updates.Step.Idle -> Notes(release)
            is Updates.Step.Downloading -> {
                Spacer(Modifier.height(10.dp))
                val part = if (step.whole > 0) (step.got.toFloat() / step.whole).coerceIn(0f, 1f) else 0f
                LinearProgressIndicator(progress = { part }, modifier = Modifier.fillMaxWidth().testTag("update-progress"))
            }
            Updates.Step.Verifying -> {
                Spacer(Modifier.height(10.dp))
                LinearProgressIndicator(Modifier.fillMaxWidth())
            }
            is Updates.Step.Failed -> {
                Spacer(Modifier.height(8.dp))
                Text(stringResource(failure(step.why)), style = MaterialTheme.typography.bodyMedium, color = wisp.gone, modifier = Modifier.testTag("update-failed"))
            }
            else -> {}
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            when (step) {
                is Updates.Step.Downloading, Updates.Step.Verifying ->
                    TextButton(onClick = { updates.stop() }) { Text(stringResource(R.string.cancel)) }
                Updates.Step.Permission -> {
                    TextButton(onClick = { updates.setAside() }) { Text(stringResource(R.string.update_later)) }
                    TextButton(onClick = { updates.allow(context) }, modifier = Modifier.testTag("update-allow")) { Text(stringResource(R.string.update_allow)) }
                }
                Updates.Step.Handed -> {
                    TextButton(onClick = { updates.setAside() }) { Text(stringResource(R.string.update_later)) }
                    TextButton(onClick = { updates.update(context) }) { Text(stringResource(R.string.update_again)) }
                }
                is Updates.Step.Failed -> {
                    TextButton(onClick = { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(release.page))) }) { Text(stringResource(R.string.update_page)) }
                    TextButton(onClick = { updates.update(context) }, modifier = Modifier.testTag("update-retry")) { Text(stringResource(R.string.try_again)) }
                }
                Updates.Step.Idle -> {
                    TextButton(onClick = { updates.setAside() }, modifier = Modifier.testTag("update-later")) { Text(stringResource(R.string.update_later)) }
                    TextButton(onClick = { updates.update(context) }, modifier = Modifier.testTag("update-now")) { Text(stringResource(R.string.update_now)) }
                }
            }
        }
    }
}

/** The release's notes, made plain: a few lines, all of them on a tap. */
@Composable
private fun Notes(release: Update.Release) {
    val notes = remember(release.notes) { Update.plainNotes(release.notes) }
    if (notes.isEmpty()) return
    var whole by remember(release.version) { mutableStateOf(false) }
    Spacer(Modifier.height(8.dp))
    Text(
        notes, style = MaterialTheme.typography.bodySmall, color = wisp.muted,
        maxLines = if (whole) Int.MAX_VALUE else 6, overflow = TextOverflow.Ellipsis,
        modifier = Modifier.fillMaxWidth().clickable { whole = !whole }.padding(vertical = 2.dp).testTag("update-notes"),
    )
}

/** What a check or an update that failed says. */
fun failure(why: Update.Why): Int = when (why) {
    Update.Why.OFFLINE -> R.string.update_fail_offline
    Update.Why.RATE_LIMITED -> R.string.update_fail_rate
    Update.Why.SERVER -> R.string.update_fail_server
    Update.Why.NO_APK -> R.string.update_fail_no_apk
    Update.Why.CHECKSUM -> R.string.update_fail_checksum
    Update.Why.BROKEN -> R.string.update_fail_broken
    Update.Why.OTHER_APP -> R.string.update_fail_other_app
    Update.Why.SIGNER -> R.string.update_fail_signer
    Update.Why.NOT_NEWER -> R.string.update_fail_not_newer
}
