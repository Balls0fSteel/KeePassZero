package app.keepasszero.fill.scan

import android.util.Size
import android.view.View
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.TorchState
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.view.CameraController
import androidx.camera.view.LifecycleCameraController
import androidx.camera.view.PreviewView
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.FilledTonalIconToggleButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import app.keepasszero.fill.R
import kotlinx.coroutines.delay
import java.util.concurrent.Executors

/** The camera picture. [onCode] gets the first code we know, once; others leave a message. */
@Composable
internal fun CameraPage(modifier: Modifier, onCode: (ScannedCode) -> Unit) {
    val context = LocalContext.current
    val lifecycle = LocalLifecycleOwner.current
    val report by rememberUpdatedState(onCode)
    var torch by remember { mutableStateOf(false) }
    var hasTorch by remember { mutableStateOf(false) }
    var failed by remember { mutableStateOf(false) }
    // Counts unknown codes, so the message stays while one is in the picture.
    var unknown by remember { mutableIntStateOf(0) }
    var showUnknown by remember { mutableStateOf(false) }
    val controller = remember { LifecycleCameraController(context) }

    DisposableEffect(controller) {
        val thread = Executors.newSingleThreadExecutor()
        val main = ContextCompat.getMainExecutor(context)
        var found = false
        var gone = false
        controller.cameraSelector = CameraSelector.DEFAULT_BACK_CAMERA
        controller.setEnabledUseCases(CameraController.IMAGE_ANALYSIS)
        // A passkey code has many small squares: the default 640 x 480 blurs them.
        controller.imageAnalysisResolutionSelector = ResolutionSelector.Builder()
            .setResolutionStrategy(
                ResolutionStrategy(Size(1280, 960), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER),
            ).build()
        controller.imageAnalysisBackpressureStrategy = ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST
        controller.setImageAnalysisAnalyzer(
            thread,
            QrAnalyzer { text ->
                val code = ScannedCode.of(text)
                main.execute {
                    if (code == null) {
                        unknown++
                    } else if (!found) {
                        found = true
                        report(code)
                    }
                }
            },
        )
        controller.torchState.observe(lifecycle) { torch = it == TorchState.ON }
        // The first zoom value says that the camera runs and can be asked.
        controller.zoomState.observe(lifecycle) {
            hasTorch = controller.cameraInfo?.hasFlashUnit() == true
        }
        controller.initializationFuture.addListener({
            if (!gone) {
                failed = !controller.hasCamera(CameraSelector.DEFAULT_BACK_CAMERA)
                if (!failed) controller.bindToLifecycle(lifecycle)
            }
        }, main)
        onDispose {
            gone = true
            controller.clearImageAnalysisAnalyzer()
            controller.unbind()
            thread.shutdown()
        }
    }
    LaunchedEffect(unknown) {
        if (unknown > 0) {
            showUnknown = true
            delay(3_000)
            showUnknown = false
        }
    }

    Box(modifier) {
        val picture = stringResource(R.string.fill_camera_picture)
        AndroidView(
            {
                PreviewView(it).apply {
                    this.controller = controller
                    // On the view: a screen reader does not see the label of what holds it.
                    contentDescription = picture
                    importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_YES
                }
            },
            Modifier.fillMaxSize(),
        )
        if (hasTorch) {
            FilledTonalIconToggleButton(
                checked = torch,
                onCheckedChange = { controller.enableTorch(it) },
                modifier = Modifier.align(Alignment.TopEnd).padding(16.dp),
            ) { Icon(painterResource(R.drawable.fill_ic_torch), stringResource(R.string.fill_torch)) }
        }
        Column(
            Modifier.align(Alignment.BottomCenter).fillMaxWidth()
                .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.9f)).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            val text = when {
                failed -> R.string.fill_no_camera
                showUnknown -> R.string.fill_unknown_code
                else -> R.string.fill_scan_text
            }
            Text(stringResource(text), Modifier.semantics { liveRegion = LiveRegionMode.Polite })
        }
    }
}
