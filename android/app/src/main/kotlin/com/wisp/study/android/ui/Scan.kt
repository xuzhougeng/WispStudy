package com.wisp.study.android.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.NoPhotography
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.LuminanceSource
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import com.wisp.study.android.AppState
import com.wisp.study.android.R
import com.wisp.study.remote.PairingLink
import java.util.concurrent.Executors

/**
 * 扫码配对: the camera reads the QR code the computer shows, through CameraX and ZXing (both Apache-2.0, neither
 * needing Google's services); nothing it sees is kept or sent.
 */
@Composable
fun Scan(state: AppState, close: () -> Unit) {
    val context = LocalContext.current
    var granted by remember { mutableStateOf(ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) }
    var refused by remember { mutableStateOf(false) }
    val hasCamera = remember { context.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted = it; refused = !it }
    LaunchedEffect(Unit) { if (!granted && hasCamera) ask.launch(Manifest.permission.CAMERA) }
    var problem by remember { mutableStateOf<String?>(null) }
    val problems = problemWords()

    Dialog(onDismissRequest = close, properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Box(Modifier.fillMaxSize().background(if (granted && hasCamera) Color.Black else wisp.ground)) {
            when {
                granted && hasCamera -> {
                    Camera { text ->
                        when (val read = PairingLink.parse(text)) {
                            is PairingLink.Read.Ok -> { close(); state.pair(read.link) }
                            is PairingLink.Read.Bad -> problem = problems(read.problem)
                        }
                    }
                    Text(
                        problem ?: stringResource(R.string.scan_hint), style = MaterialTheme.typography.bodyMedium, color = wisp.ink,
                        modifier = Modifier.align(Alignment.BottomCenter).windowInsetsPadding(WindowInsets.safeDrawing).padding(24.dp)
                            .background(wisp.sheet.copy(alpha = 0.92f), RoundedCornerShape(12.dp)).padding(horizontal = 14.dp, vertical = 10.dp),
                    )
                }
                !hasCamera || refused -> Empty(Icons.Outlined.NoPhotography, stringResource(R.string.scan_unavailable), stringResource(R.string.scan_unavailable_why)) {
                    if (hasCamera) OutlinedButton(onClick = {
                        context.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)))
                    }) { Text(stringResource(R.string.open_app_settings)) }
                }
                else -> Box(Modifier.fillMaxSize())
            }
            // Over the camera's picture the bar keeps a dark ground of its own, so it reads on a bright scene.
            val scrim = if (granted && hasCamera) Modifier.background(Color.Black.copy(alpha = 0.45f)) else Modifier
            Row(Modifier.fillMaxWidth().then(scrim).windowInsetsPadding(WindowInsets.safeDrawing).padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = close) { Icon(Icons.Outlined.Close, contentDescription = stringResource(R.string.cancel), tint = if (granted && hasCamera) Color.White else wisp.ink) }
                Spacer(Modifier.size(4.dp))
                Text(stringResource(R.string.scan_to_pair), style = MaterialTheme.typography.titleMedium, color = if (granted && hasCamera) Color.White else wisp.ink)
            }
        }
    }
}

/** The camera's picture with every frame read for a QR code; the first text found is handed on, once a second at most. */
@Composable
private fun Camera(found: (String) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val executor = remember { Executors.newSingleThreadExecutor() }
    val view = remember { PreviewView(context).apply {
        scaleType = PreviewView.ScaleType.FILL_CENTER
        // A SurfaceView under a dialog's window draws nothing: the preview is a TextureView.
        implementationMode = PreviewView.ImplementationMode.COMPATIBLE
    } }
    DisposableEffect(owner) {
        val future = ProcessCameraProvider.getInstance(context)
        var provider: ProcessCameraProvider? = null
        future.addListener({
            val cameras = future.get().also { provider = it }
            val preview = Preview.Builder().build().also { it.surfaceProvider = view.surfaceProvider }
            var last = 0L
            val analysis = ImageAnalysis.Builder().setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST).build()
            analysis.setAnalyzer(executor) { image ->
                val text = image.use(::read)
                val now = System.currentTimeMillis()
                if (text != null && now - last > 1000) {
                    last = now
                    ContextCompat.getMainExecutor(context).execute { found(text) }
                }
            }
            try {
                cameras.unbindAll()
                cameras.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
            } catch (_: Exception) {
                try { cameras.bindToLifecycle(owner, CameraSelector.DEFAULT_FRONT_CAMERA, preview, analysis) } catch (_: Exception) {}
            }
        }, ContextCompat.getMainExecutor(context))
        onDispose {
            provider?.unbindAll()
            executor.shutdown()
        }
    }
    AndroidView({ view }, Modifier.fillMaxSize())
}

private val hints = mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE), DecodeHintType.TRY_HARDER to true)

/** The text of a QR code in the frame's brightness, dark on light or (the computer's dark theme) light on dark. */
private fun read(image: ImageProxy): String? {
    val plane = image.planes[0]
    val buffer = plane.buffer
    val data = ByteArray(buffer.remaining()).also(buffer::get)
    val width = minOf(image.width, plane.rowStride)
    val source: LuminanceSource = PlanarYUVLuminanceSource(data, plane.rowStride, image.height, 0, 0, width, image.height, false)
    for (candidate in listOf(source, source.invert())) {
        try {
            return QRCodeReader().decode(BinaryBitmap(HybridBinarizer(candidate)), hints).text
        } catch (_: Exception) {}
    }
    return null
}
