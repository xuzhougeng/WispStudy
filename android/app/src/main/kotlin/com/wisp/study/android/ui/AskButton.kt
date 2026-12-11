package com.wisp.study.android.ui

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Chat
import androidx.compose.material.icons.outlined.GraphicEq
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.scale
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.wisp.study.android.R
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Whom the floating button asks: a library, or a paper of it. */
data class AskTarget(val library: String, val paper: String?, val title: String)

/** The library the person was last in, which the shelf's button asks. */
object LastLibrary {
    private fun prefs(context: Context) = context.getSharedPreferences("ui", Context.MODE_PRIVATE)
    fun get(context: Context): String? = prefs(context).getString("lastLibrary", null)
    fun set(context: Context, id: String) { if (get(context) != id) prefs(context).edit().putString("lastLibrary", id).apply() }
}

/** 整篇收进来 as last left in the add sheet; off at first. */
object LastWhole {
    private fun prefs(context: Context) = context.getSharedPreferences("ui", Context.MODE_PRIVATE)
    fun get(context: Context): Boolean = prefs(context).getBoolean("lastWhole", false)
    fun set(context: Context, whole: Boolean) { if (get(context) != whole) prefs(context).edit().putBoolean("lastWhole", whole).apply() }
}

/** The room a list leaves under its last row so the button does not cover it. */
val ASK_ROOM = 88.dp

/** How long a press is held before it talks rather than taps. */
private const val HOLD_MS = 350L
/** How far up (dp) the finger goes to let what was said go. */
private const val AWAY_DP = 70

/**
 * The floating button at the bottom right: a tap opens a conversation, a press held talks. What was said is the
 * question, sent when the finger lifts; slid up and away, it is let go of. Without a speech service, or before the
 * microphone is allowed, a hold says why and sends nothing.
 */
@Composable
fun AskButton(s: Screen, target: AskTarget, modifier: Modifier = Modifier) {
    // On a large screen the list's button gives way while something is open beside it, which has its own.
    if (s.inList && s.nav.opened != null) return
    val context = LocalContext.current
    val haptics = LocalHapticFeedback.current
    val scope = rememberCoroutineScope()
    val listener = remember { Listener(context.applicationContext) }
    DisposableEffect(Unit) { onDispose { listener.cancel() } }
    var pressing by remember { mutableStateOf(false) }
    var cancelling by remember { mutableStateOf(false) }
    var refusal by remember { mutableStateOf<Refusal?>(null) }
    val now by rememberUpdatedState(target)
    fun open(question: String?) = s.open(Route.Assistant(now.library, now.paper, null, now.title, ask = question))
    val allow = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (!granted) refusal = Refusal(R.string.voice_needs_mic, settings = true)
    }
    val away = with(LocalDensity.current) { AWAY_DP.dp.toPx() }
    val grow by animateFloatAsState(if (listener.listening) 1.12f else if (pressing) 0.94f else 1f, label = "ask")

    Column(modifier.padding(end = 20.dp, bottom = 16.dp), horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        AnimatedVisibility(listener.listening, enter = fadeIn() + slideInVertically { it / 3 }, exit = fadeOut() + slideOutVertically { it / 3 }) {
            Hearing(target, listener.words, cancelling)
        }
        val label = stringResource(if (target.paper == null) R.string.ask_assistant else R.string.ask_paper)
        Box(
            Modifier.size(56.dp).scale(grow).shadow(6.dp, CircleShape).background(if (cancelling) wisp.gone else wisp.accent, CircleShape)
                .testTag("ask")
                .semantics { role = Role.Button; contentDescription = label; onClick { open(null); true } }
                .pointerInput(Unit) {
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        pressing = true
                        var held = false
                        val hold: Job = scope.launch {
                            delay(HOLD_MS)
                            held = true
                            haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                            when {
                                context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED -> allow.launch(Manifest.permission.RECORD_AUDIO)
                                else -> listener.start()?.let { refusal = it }
                            }
                        }
                        while (true) {
                            val event = awaitPointerEvent()
                            val change = event.changes.firstOrNull { it.id == down.id } ?: break
                            cancelling = listener.listening && down.position.y - change.position.y > away
                            if (!change.pressed) break
                        }
                        val wasCancelling = cancelling
                        pressing = false
                        cancelling = false
                        if (!held) { hold.cancel(); open(null); return@awaitEachGesture }
                        if (!listener.listening) return@awaitEachGesture
                        if (wasCancelling) { listener.cancel(); return@awaitEachGesture }
                        scope.launch {
                            val said = listener.stop()
                            if (said.isNotEmpty()) { haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove); open(said) }
                        }
                    }
                },
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                if (listener.listening) Icons.Outlined.GraphicEq else Icons.AutoMirrored.Outlined.Chat,
                contentDescription = null, tint = MaterialTheme.colorScheme.onPrimary, modifier = Modifier.size(26.dp),
            )
        }
    }

    refusal?.let { why ->
        val toSettings: (@Composable () -> Unit)? = if (!why.settings) null else {
            {
                TextButton(onClick = {
                    refusal = null
                    context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)))
                }) { Text(stringResource(R.string.open_settings)) }
            }
        }
        AlertDialog(
            onDismissRequest = { refusal = null },
            title = { Text(stringResource(R.string.voice_unavailable)) },
            text = { Text(stringResource(why.reason)) },
            confirmButton = { TextButton(onClick = { refusal = null }) { Text(stringResource(R.string.ok)) } },
            dismissButton = toSettings,
        )
    }
}

/** The card over the button while it listens: whom it asks, what was heard so far, and how to send or let go. */
@Composable
private fun Hearing(target: AskTarget, words: String, cancelling: Boolean) {
    Column(
        Modifier.widthIn(max = 320.dp).shadow(8.dp, RoundedCornerShape(18.dp)).background(wisp.sheet, RoundedCornerShape(18.dp))
            .border(0.5.dp, wisp.line, RoundedCornerShape(18.dp)).padding(14.dp).testTag("hearing"),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(
            if (target.paper == null) stringResource(R.string.ask_whom, target.title) else stringResource(R.string.ask_paper),
            style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.SemiBold, color = wisp.muted, maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
        Text(words.ifEmpty { stringResource(R.string.listening) }, style = MaterialTheme.typography.bodyLarge, color = if (words.isEmpty()) wisp.muted else wisp.ink)
        Text(
            stringResource(if (cancelling) R.string.release_to_discard else R.string.release_to_send),
            style = MaterialTheme.typography.bodySmall, color = if (cancelling) wisp.gone else wisp.muted,
        )
    }
}

/** Why it cannot listen, and whether the app's settings are where that is changed (a permission refused). */
class Refusal(val reason: Int, val settings: Boolean = false)

/**
 * The system's speech recognition, on the phone itself where it can be (Android 12 and later, when an on-device
 * recognizer is there), in the language the phone is set to. It hears while the button is held; nothing of it is kept.
 * The recognizer may end on its own after a silence while the finger is still down; what it heard by then is kept.
 */
class Listener(private val context: Context) {
    var listening by mutableStateOf(false)
        private set
    var words by mutableStateOf("")
        private set
    private var recognizer: SpeechRecognizer? = null
    private var settled = false

    /** Starts listening; why it cannot when it cannot. Called on the main thread, as `SpeechRecognizer` must be. */
    fun start(): Refusal? {
        if (listening) return null
        val onDevice = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && SpeechRecognizer.isOnDeviceRecognitionAvailable(context)
        if (!onDevice && !SpeechRecognizer.isRecognitionAvailable(context)) return Refusal(R.string.voice_no_service)
        val recognizer = if (onDevice && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) SpeechRecognizer.createOnDeviceSpeechRecognizer(context) else SpeechRecognizer.createSpeechRecognizer(context)
        recognizer.setRecognitionListener(object : RecognitionListener {
            override fun onPartialResults(partial: Bundle?) { heard(partial)?.let { words = it } }
            override fun onResults(results: Bundle?) { heard(results)?.let { words = it }; settled = true }
            override fun onError(error: Int) { settled = true }
            override fun onReadyForSpeech(params: Bundle?) {}
            override fun onBeginningOfSpeech() {}
            override fun onRmsChanged(rmsdB: Float) {}
            override fun onBufferReceived(buffer: ByteArray?) {}
            override fun onEndOfSpeech() {}
            override fun onEvent(eventType: Int, params: Bundle?) {}
        })
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
            .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
        words = ""
        settled = false
        this.recognizer = recognizer
        recognizer.startListening(intent)
        listening = true
        return null
    }

    /** Stops listening and gives what was heard, once the recognizer has settled its last words (or a moment passed). */
    suspend fun stop(): String {
        if (!listening) return ""
        listening = false
        recognizer?.stopListening()
        repeat(25) { if (!settled) delay(60) }
        val said = words.trim()
        finish()
        return said
    }

    fun cancel() { recognizer?.cancel(); finish() }

    private fun finish() {
        recognizer?.destroy()
        recognizer = null
        listening = false
        words = ""
    }

    private fun heard(bundle: Bundle?): String? = bundle?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()?.takeIf { it.isNotBlank() }
}
