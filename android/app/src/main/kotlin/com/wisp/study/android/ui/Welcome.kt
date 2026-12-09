package com.wisp.study.android.ui

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.PlayCircleOutline
import androidx.compose.material.icons.outlined.QrCodeScanner
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.wisp.study.android.AppState
import com.wisp.study.android.R
import com.wisp.study.remote.PairingLink

/** 欢迎: what the app is, and the three ways in: 扫码配对, 粘贴配对链接, 看看演示. */
@Composable
fun Welcome(state: AppState) {
    var scanning by remember { mutableStateOf(false) }
    var pasting by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.TopCenter) {
        Column(
            Modifier.widthIn(max = 520.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 32.dp),
            verticalArrangement = Arrangement.spacedBy(24.dp),
        ) {
            Spacer(Modifier.height(16.dp))
            Image(painterResource(R.drawable.wisp_mark), contentDescription = null, modifier = Modifier.size(76.dp).clip(RoundedCornerShape(16.dp)))
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Wisp Study", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.SemiBold)
                Text(stringResource(R.string.welcome_what), style = MaterialTheme.typography.bodyLarge, color = wisp.muted)
                Text(stringResource(R.string.welcome_where), style = MaterialTheme.typography.bodyMedium, color = wisp.muted)
            }
            state.notice?.let { Note(it, Modifier.testTag("notice")) }
            UpdateNote(state)
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Way(Icons.Outlined.QrCodeScanner, stringResource(R.string.scan_to_pair), primary = true, tag = "scan") { scanning = true }
                Way(Icons.Outlined.Link, stringResource(R.string.paste_link), tag = "paste") { pasting = true }
                Way(Icons.Outlined.PlayCircleOutline, stringResource(R.string.try_demo), tag = "demo") { state.startDemo() }
            }
            Text(stringResource(R.string.welcome_demo), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
        }
    }
    if (pasting) PasteLink(state) { pasting = false }
    if (scanning) Scan(state) { scanning = false }
}

@Composable
private fun Way(icon: ImageVector, label: String, primary: Boolean = false, tag: String, onClick: () -> Unit) {
    val modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).testTag(tag)
    val content: @Composable () -> Unit = {
        Icon(icon, contentDescription = null, modifier = Modifier.size(20.dp))
        Spacer(Modifier.size(10.dp))
        Text(label, style = MaterialTheme.typography.titleSmall)
    }
    if (primary) Button(onClick, modifier, shape = RoundedCornerShape(14.dp)) { content() }
    else OutlinedButton(onClick, modifier, shape = RoundedCornerShape(14.dp), colors = ButtonDefaults.outlinedButtonColors(contentColor = wisp.ink)) { content() }
}

/** A newer release, offered on the welcome screen and the shelf: its APK, which the browser downloads, or set aside. */
@Composable
fun UpdateNote(state: AppState, modifier: Modifier = Modifier) {
    val release = state.updates.offered ?: return
    val context = LocalContext.current
    Note(stringResource(R.string.update_offer, release.version), modifier.testTag("update")) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(onClick = { state.updates.setAside() }) { Text(stringResource(R.string.update_later)) }
            TextButton(onClick = { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(release.apk))) }) { Text(stringResource(R.string.update_open)) }
        }
    }
}

/** 粘贴配对链接: the link the computer offers as text, which is how an emulator without a camera pairs. */
@Composable
fun PasteLink(state: AppState, close: () -> Unit) {
    val context = LocalContext.current
    var text by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    val problems = problemWords()
    AlertDialog(
        onDismissRequest = close,
        title = { Text(stringResource(R.string.paste_link)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(
                    value = text, onValueChange = { text = it; problem = null },
                    placeholder = { Text("wisp-study://pair?…") },
                    textStyle = TextStyle(fontFamily = FontFamily.Monospace, fontSize = MaterialTheme.typography.bodySmall.fontSize),
                    minLines = 3, maxLines = 6, isError = problem != null,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
                    modifier = Modifier.fillMaxWidth().testTag("pair-link"),
                )
                TextButton(onClick = {
                    val clip = (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).primaryClip
                    clip?.getItemAt(0)?.coerceToText(context)?.toString()?.let { text = it; problem = null }
                }) {
                    Icon(Icons.Outlined.ContentPaste, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.size(6.dp))
                    Text(stringResource(R.string.paste))
                }
                Text(problem ?: stringResource(R.string.paste_link_note), style = MaterialTheme.typography.bodySmall, color = if (problem != null) wisp.gone else wisp.muted)
            }
        },
        confirmButton = {
            TextButton(enabled = text.isNotBlank(), modifier = Modifier.testTag("pair"), onClick = {
                when (val read = PairingLink.parse(text)) {
                    is PairingLink.Read.Ok -> { close(); state.pair(read.link) }
                    is PairingLink.Read.Bad -> problem = problems(read.problem)
                }
            }) { Text(stringResource(R.string.pair)) }
        },
        dismissButton = { TextButton(onClick = close) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
fun problemWords(): (PairingLink.Problem) -> String {
    val notALink = stringResource(R.string.link_not_a_link)
    val badSecret = stringResource(R.string.link_bad_secret)
    val badRelay = stringResource(R.string.link_bad_relay)
    return { problem ->
        when (problem) {
            PairingLink.Problem.NOT_A_LINK -> notALink
            PairingLink.Problem.BAD_SECRET -> badSecret
            PairingLink.Problem.BAD_RELAY -> badRelay
        }
    }
}
