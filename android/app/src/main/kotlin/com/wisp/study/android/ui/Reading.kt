package com.wisp.study.android.ui

import android.Manifest
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.pdf.PdfRenderer
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import com.wisp.study.android.AppState
import com.wisp.study.android.Incoming
import com.wisp.study.android.R
import com.wisp.study.android.ReadingList
import com.wisp.study.android.bitmap
import com.wisp.study.android.pdfStem
import com.wisp.study.remote.Ink
import com.wisp.study.remote.RelayPeer
import com.wisp.study.remote.randomHex
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import kotlin.math.roundToInt

private fun uri(context: Context, file: File): Uri =
    FileProvider.getUriForFile(context, context.packageName + ".updates", file)

/** Only a disposable copy of the selected PDF is lent, with a temporary read grant. */
fun sharePdf(state: AppState, context: Context, file: File, title: String) = share(state, context, file, title, "pdf", "application/pdf")

/** An EPUB lent the same way: the cache keeps it under a PDF's name. */
fun shareEpub(state: AppState, context: Context, file: File, title: String) = share(state, context, file, title, "epub", "application/epub+zip")

private fun share(state: AppState, context: Context, file: File, title: String, ending: String, kind: String) {
    state.scope.launch {
        try {
            val copy = withContext(Dispatchers.IO) {
                val folder = File(context.cacheDir, "exports").also { it.mkdirs() }
                folder.listFiles()?.filter { it.lastModified() < System.currentTimeMillis() - 86400000 }?.forEach { it.deleteRecursively() }
                val stem = title.pdfStem().filter { it.isLetterOrDigit() || it in " -_" }.take(48).ifBlank { "Paper" }
                file.copyTo(File(File(folder, randomHex()), "$stem.$ending"))
            }
            val address = uri(context, copy)
            val share = Intent(Intent.ACTION_SEND).apply {
                type = kind
                putExtra(Intent.EXTRA_STREAM, address)
                clipData = ClipData.newUri(context.contentResolver, title, address)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            context.startActivity(Intent.createChooser(share, null))
        } catch (e: CancellationException) { throw e }
        catch (_: Exception) { Toast.makeText(context, R.string.reading_error, Toast.LENGTH_LONG).show() }
    }
}

@Composable
private fun Sheet(close: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(Modifier.fillMaxSize().background(wisp.ground).safeDrawingPadding().padding(horizontal = 12.dp), content = content)
    }
}

@Composable
fun ReadingDialog(state: AppState) {
    val list = state.reading
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var removing by remember { mutableStateOf<ReadingList.Item?>(null) }
    var opened by remember { mutableStateOf<ReadingList.Item?>(null) }
    var manage by remember { mutableStateOf(false) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { address ->
        if (address != null) scope.launch {
            val (file, reason) = withContext(Dispatchers.IO) { Incoming.copy(context, address) }
            if (file != null) {
                try { list.take(listOf(file)) } finally { Incoming.letGo(listOf(file)) }
            } else list.problem = reason
        }
    }
    val close = { list.show = false }
    Sheet(close) {
        Bar(stringResource(R.string.reading_list), onBack = close) {
            if (state.hello?.reading == true) IconButton(onClick = { (state.peer as? RelayPeer)?.checkReading() }, enabled = !list.receiving) {
                Icon(Icons.Outlined.Refresh, stringResource(R.string.receive_pdf))
            }
        }
        LazyColumn(Modifier.fillMaxSize(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            item {
                TextButton(onClick = { picker.launch(arrayOf("application/pdf")) }) { Text(stringResource(R.string.read_local)) }
                TextButton(onClick = { manage = true }) { Text(stringResource(R.string.ink)) }
                HorizontalDivider()
            }
            item { Text(stringResource(R.string.reading_title), style = MaterialTheme.typography.titleMedium) }
            if (list.receiving) item { Text(stringResource(R.string.reading_wait)) }
            list.problem?.let { item { Text(it, color = wisp.warn) } }
            if (list.items.isEmpty()) item { Text(stringResource(R.string.reading_empty), color = wisp.muted) }
            items(list.items, key = { it.file.name }) { item ->
                Row(Modifier.fillMaxWidth().clickable { opened = item }, verticalAlignment = Alignment.CenterVertically) {
                    Text(item.title, Modifier.weight(1f), maxLines = 3)
                    IconButton(onClick = { sharePdf(state, context, item.file, item.title) }) { Icon(Icons.Outlined.Share, stringResource(R.string.share_pdf)) }
                    IconButton(onClick = { removing = item }) { Icon(Icons.Outlined.Done, stringResource(R.string.read_done)) }
                }
            }
            item { Text(stringResource(R.string.reading_local), color = wisp.muted, style = MaterialTheme.typography.bodySmall) }
        }
    }
    removing?.let { item ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text(stringResource(R.string.read_remove)) },
            text = { Text(item.title) },
            confirmButton = { TextButton(onClick = { list.remove(item); removing = null }) { Text(stringResource(R.string.remove)) } },
            dismissButton = { TextButton(onClick = { removing = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
    opened?.let { LocalPdf(state, it.file, it.title, 1, false) { opened = null } }
    if (manage) InkManager(state) { manage = false }
}

@Composable
private fun InkManager(state: AppState, placing: Boolean = false, close: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val list = state.reading
    var draft by remember { mutableStateOf<Ink?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    var removing by remember { mutableStateOf(false) }
    var confirm by remember { mutableStateOf(false) }
    var sending by remember { mutableStateOf(false) }
    val capture = remember { File(File(context.cacheDir, "capture").also { it.mkdirs() }, "scan.jpg") }
    fun scan(address: Uri, temporary: Boolean) {
        scope.launch {
            try {
                draft = list.extract(address)
                message = if (draft == null) context.getString(R.string.ink_missing) else null
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { message = context.getString(R.string.ink_missing) }
            finally { if (temporary) capture.delete() }
        }
    }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { it?.let { address -> scan(address, false) } }
    val camera = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        if (ok) scan(uri(context, capture), true) else capture.delete()
    }
    fun photo() {
        try { camera.launch(uri(context, capture)) }
        catch (_: Exception) { message = context.getString(R.string.ink_camera) }
    }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        if (it) photo() else message = context.getString(R.string.ink_camera)
    }
    fun save(ink: Ink?) {
        try {
            list.save(ink)
            draft = null
            message = null
            if (placing && ink != null) close()
        } catch (_: Exception) { message = context.getString(R.string.reading_error) }
    }
    Sheet(close) {
        Bar(stringResource(R.string.ink), onBack = close)
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(stringResource(R.string.ink_hint), color = wisp.muted)
            Button(onClick = {
                if (ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) photo()
                else permission.launch(Manifest.permission.CAMERA)
            }) { Text(stringResource(R.string.ink_scan)) }
            OutlinedButton(onClick = { pick.launch("image/*") }) { Text(stringResource(R.string.ink_photo)) }
            if (state.hello?.signature == true && state.peer is RelayPeer) OutlinedButton(onClick = {
                val peer = state.peer as? RelayPeer ?: return@OutlinedButton
                sending = true
                scope.launch {
                    try { draft = peer.takeSignature(); message = null }
                    catch (e: CancellationException) { throw e }
                    catch (e: Exception) { message = e.message ?: context.getString(R.string.reading_error) }
                    finally { sending = false }
                }
            }, enabled = !sending) { Text(stringResource(R.string.ink_take)) }
            (draft ?: list.ink)?.let { ink ->
                Image(remember(ink) { ink.bitmap().asImageBitmap() }, null, Modifier.fillMaxWidth().height(150.dp).background(Color.White).padding(10.dp))
                if (draft != null) {
                    Button(onClick = { save(ink) }) { Text(stringResource(R.string.ink_keep)) }
                    TextButton(onClick = { draft = null }) { Text(stringResource(R.string.ink_discard)) }
                } else {
                    if (state.peer is RelayPeer) Button(onClick = { confirm = true }, enabled = !sending) { Text(stringResource(R.string.ink_send)) }
                    TextButton(onClick = { removing = true }, enabled = !sending) { Text(stringResource(R.string.ink_remove)) }
                }
            }
            message?.let { Text(it) }
        }
    }
    if (removing) AlertDialog(
        onDismissRequest = { removing = false },
        title = { Text(stringResource(R.string.ink_remove)) },
        confirmButton = { TextButton(onClick = { save(null); removing = false }) { Text(stringResource(R.string.remove)) } },
        dismissButton = { TextButton(onClick = { removing = false }) { Text(stringResource(R.string.cancel)) } },
    )
    if (confirm) AlertDialog(
        onDismissRequest = { confirm = false },
        title = { Text(stringResource(R.string.ink_replace)) },
        text = { Text(state.pairing?.name.orEmpty()) },
        confirmButton = { TextButton(onClick = {
            confirm = false
            val peer = state.peer as? RelayPeer ?: return@TextButton
            val ink = list.ink ?: return@TextButton
            sending = true
            scope.launch {
                try { peer.sendSignature(ink); message = context.getString(R.string.ink_sent) }
                catch (e: CancellationException) { throw e }
                catch (e: Exception) { message = e.message ?: context.getString(R.string.reading_error) }
                finally { sending = false }
            }
        }) { Text(stringResource(R.string.ink_send)) } },
        dismissButton = { TextButton(onClick = { confirm = false }) { Text(stringResource(R.string.cancel)) } },
    )
}

private class PagePreview(val bitmap: Bitmap, val count: Int)

private fun drawPage(file: File, index: Int): PagePreview {
    PdfRenderer(ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)).use { renderer ->
        renderer.openPage(index).use { page ->
            val scale = 1900f / maxOf(page.width, page.height)
            val bitmap = Bitmap.createBitmap((page.width*scale).roundToInt(), (page.height*scale).roundToInt(), Bitmap.Config.ARGB_8888)
            bitmap.eraseColor(android.graphics.Color.WHITE)
            page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
            return PagePreview(bitmap, renderer.pageCount)
        }
    }
}

@Composable
fun LocalPdf(state: AppState, file: File, title: String, start: Int, sign: Boolean, close: () -> Unit) {
    val list = state.reading
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var index by remember { mutableIntStateOf((start-1).coerceAtLeast(0)) }
    var signing by remember { mutableStateOf(sign) }
    var manage by remember { mutableStateOf(sign && list.ink == null) }
    var centre by remember { mutableStateOf(Offset(.7f,.8f)) }
    var fraction by remember { mutableFloatStateOf(.24f) }
    var saving by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf(false) }
    var preview by remember { mutableStateOf<PagePreview?>(null) }
    LaunchedEffect(index) {
        preview = null
        error = false
        try { preview = withContext(Dispatchers.IO) { drawPage(file, index) } }
        catch (e: CancellationException) { throw e }
        catch (_: Exception) { error = true }
    }
    val ink = list.ink
    Sheet(close) {
        Bar(if (signing) stringResource(R.string.sign_pdf) else title, onBack = close) {
            if (!signing) IconButton(onClick = { sharePdf(state, context, file, title) }) { Icon(Icons.Outlined.Share, stringResource(R.string.share_pdf)) }
            TextButton(onClick = { if (signing || ink == null) manage = true; signing = true }) { Text(stringResource(R.string.ink)) }
        }
        if (error) Text(stringResource(R.string.ink_error), color = wisp.warn)
        BoxWithConstraints(Modifier.fillMaxWidth().weight(1f).clipToBounds(), contentAlignment = Alignment.Center) {
            preview?.let { page ->
                val bitmap = page.bitmap
                val ratio = bitmap.width.toFloat() / bitmap.height
                val w = minOf(maxWidth, maxHeight*ratio)
                val h = w / ratio
                var zoom by remember(index, signing) { mutableFloatStateOf(1f) }
                var pan by remember(index, signing) { mutableStateOf(Offset.Zero) }
                val gesture = if (signing) Modifier.pointerInput(Unit) {
                    awaitPointerEventScope {
                        while (true) {
                            val change = awaitPointerEvent().changes.first()
                            if (change.pressed) {
                                centre = Offset(change.position.x / size.width, change.position.y / size.height)
                                change.consume()
                            }
                        }
                    }
                } else Modifier.pointerInput(Unit) {
                    detectTransformGestures { _, move, factor, _ ->
                        zoom = (zoom*factor).coerceIn(1f, 5f)
                        val extra = (zoom-1f)/2
                        pan = Offset((pan.x+move.x).coerceIn(-extra*size.width,extra*size.width), (pan.y+move.y).coerceIn(-extra*size.height,extra*size.height))
                    }
                }
                Box(Modifier.size(w,h).then(gesture)) {
                    Image(bitmap.asImageBitmap(), null, Modifier.fillMaxSize().graphicsLayer { scaleX = zoom; scaleY = zoom; translationX = pan.x; translationY = pan.y })
                    if (signing && ink != null) {
                        val stamp = ink.rect(w.value,h.value,centre.x,centre.y,fraction)
                        Image(remember(ink) { ink.bitmap().asImageBitmap() }, null, Modifier.offset(stamp.x.dp,stamp.y.dp).size(stamp.w.dp,stamp.h.dp))
                    }
                }
            }
        }
        if (signing) Text(stringResource(R.string.ink_place), style = MaterialTheme.typography.bodySmall, color = wisp.muted)
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.Center) {
            IconButton(onClick = { index-- }, enabled = index > 0 && !saving) { Text("‹") }
            Text("${index+1} / ${preview?.count ?: "…"}")
            IconButton(onClick = { index++ }, enabled = index+1 < (preview?.count ?: 0) && !saving) { Text("›") }
            if (signing) {
                Slider(fraction, { fraction = it }, Modifier.weight(1f), valueRange = .05f.. .85f)
                Button(enabled = !saving && ink != null && preview != null, onClick = {
                    if (ink == null) return@Button
                    saving = true
                    scope.launch {
                        try {
                            list.sign(file,title,index,centre.x,centre.y,fraction,ink)
                            Toast.makeText(context,R.string.ink_saved,Toast.LENGTH_LONG).show()
                            close()
                        } catch (e: CancellationException) { throw e }
                        catch (_: Exception) { error = true }
                        finally { saving = false }
                    }
                }) { Text(stringResource(R.string.ink_export)) }
            }
        }
    }
    if (manage) InkManager(state, placing = true) { manage = false }
}
