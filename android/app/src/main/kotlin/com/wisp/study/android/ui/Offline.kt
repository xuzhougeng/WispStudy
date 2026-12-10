package com.wisp.study.android.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.WifiOff
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.wisp.study.android.AppState
import com.wisp.study.android.Keeping
import com.wisp.study.android.R
import com.wisp.study.remote.Peer
import com.wisp.study.remote.Presence
import com.wisp.study.remote.offlineShelf

/**
 * The line over every screen while the computer cannot be reached and what is shown is what the phone saw last; and,
 * while 留着离线看 runs, how far it is. Nothing while the computer is there and nothing is being kept. When the
 * computer comes back, the shelf is asked again, so that the fresh libraries take the kept ones' place.
 */
@Composable
fun OfflineBanner(state: AppState, peer: Peer) {
    var keptShown by remember(peer) { mutableStateOf(false) }
    LaunchedEffect(peer) { peer.offlineShelf?.served?.collect { keptShown = true } }
    LaunchedEffect(state.presence) {
        if (state.presence == Presence.HERE && keptShown) {
            keptShown = false
            state.sayHello()
        }
    }
    val away = !peer.isDemo && (state.presence == Presence.AWAY || state.presence == Presence.OFFLINE)
    Column {
        AnimatedVisibility(away && (keptShown || state.hello != null)) {
            Line(Icons.Outlined.History, stringResource(R.string.offline_banner), Modifier.testTag("offline-banner"))
        }
        when (val now = state.keeping.state) {
            Keeping.State.Idle -> {}
            is Keeping.State.Going -> Line(Icons.Outlined.Download, if (now.of > 0) stringResource(R.string.keeping_progress, now.done, now.of) else stringResource(R.string.keeping_start), Modifier.testTag("keeping")) {
                TextButton(onClick = { state.keeping.stop() }) { Text(stringResource(R.string.stop)) }
            }
            is Keeping.State.Finished -> Line(Icons.Outlined.CheckCircle, stringResource(R.string.kept_done, now.count))
            Keeping.State.NeedsWifi -> Line(Icons.Outlined.WifiOff, stringResource(R.string.keeping_wifi))
            is Keeping.State.Stopped -> Line(Icons.Outlined.ErrorOutline, stringResource(R.string.keeping_stopped, now.error?.let { words(it) } ?: stringResource(R.string.keeping_wifi_lost)))
        }
    }
}

@Composable
private fun Line(icon: ImageVector, text: String, modifier: Modifier = Modifier, trailing: @Composable () -> Unit = {}) {
    Column(Modifier.background(wisp.sheet)) {
        Row(modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(icon, contentDescription = null, tint = wisp.muted, modifier = Modifier.size(16.dp))
            Spacer(Modifier.size(8.dp))
            Text(text, style = MaterialTheme.typography.bodySmall, color = wisp.muted, modifier = Modifier.weight(1f))
            trailing()
        }
        HorizontalDivider(color = wisp.line, thickness = 0.5.dp)
    }
}

/**
 * The rows of a long press that keep a paper or a library for reading offline, and let it go once kept: a paper offers
 * one or the other; a library kept offers both, since keeping it again fetches what came since. Not in the demo.
 */
@Composable
fun KeepOfflineRow(s: Screen, library: String, paper: String?, close: () -> Unit, row: @Composable (ImageVector, String, () -> Unit) -> Unit) {
    if (s.peer.isDemo) return
    val keeping = s.state.keeping
    val kept = keeping.isKept(s.peer, library, paper)
    if (!kept || paper == null) row(Icons.Outlined.Download, stringResource(R.string.keep_offline)) { close(); keeping.keep(s.peer, library, paper) }
    if (kept) row(Icons.Outlined.CloudOff, stringResource(R.string.keep_offline_stop)) { close(); keeping.letGo(s.peer, library, paper) }
}
