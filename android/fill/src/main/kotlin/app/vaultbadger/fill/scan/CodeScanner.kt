package app.vaultbadger.fill.scan

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import app.vaultbadger.fill.Fill
import app.vaultbadger.fill.FillStatus
import app.vaultbadger.fill.R
import app.vaultbadger.fill.ui.Message
import app.vaultbadger.fill.ui.PageAction
import app.vaultbadger.fill.ui.PageFrame

/**
 * The full-screen QR code scanner, for any of the app's pages to show. A passkey code goes to
 * Google Play services from here, and [onClose] follows. A one-time-code setup link comes to
 * [onCodeSetup] with its secret: store it with the core's setup command and keep it nowhere.
 */
@Composable
fun CodeScanner(onCodeSetup: (String) -> Unit, onClose: () -> Unit) {
    val context = LocalContext.current
    val activity = LocalActivity.current ?: return
    val sessions = remember { Fill.services(context).sessions }
    var allowed by remember { mutableStateOf(cameraAllowed(activity)) }
    var asked by rememberSaveable { mutableStateOf(false) }
    // What was scanned stays in memory only.
    var passkey by remember { mutableStateOf<ScannedCode.Passkey?>(null) }
    var problem by remember { mutableStateOf<HandoffProblem?>(null) }
    var done by remember { mutableStateOf(false) }

    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        allowed = it
        asked = true
    }
    LaunchedEffect(Unit) { if (!allowed && !asked) ask.launch(Manifest.permission.CAMERA) }
    // The user may come back from the settings with something turned on.
    LifecycleResumeEffect(Unit) {
        allowed = cameraAllowed(activity)
        if (problem != null) problem = PasskeyHandoff.problem(context) ?: problem.takeIf { it == HandoffProblem.NO_PLAY_SERVICES }
        onPauseOrDispose {}
    }
    // The camera page has left the screen when this runs, so the camera is being released.
    LaunchedEffect(passkey, problem) {
        val code = passkey ?: return@LaunchedEffect
        if (problem != null || done) return@LaunchedEffect
        problem = PasskeyHandoff.problem(context)
        if (problem != null) return@LaunchedEffect
        sessions.expectReturn()
        if (PasskeyHandoff.open(activity, code)) {
            done = true
            onClose()
        } else {
            problem = HandoffProblem.NO_PLAY_SERVICES
        }
    }

    PageFrame(stringResource(R.string.fill_scan_title), onClose) { modifier ->
        when {
            problem != null -> HandoffHelp(problem!!, activity, modifier, sessions::expectReturn) {
                passkey = null
                problem = null
            }
            passkey != null || done -> Unit
            allowed -> CameraPage(modifier) { code ->
                when (code) {
                    is ScannedCode.Passkey -> passkey = code
                    is ScannedCode.CodeSetup -> {
                        done = true
                        onCodeSetup(code.link)
                    }
                }
            }
            asked -> Message(
                stringResource(R.string.fill_camera_off),
                stringResource(R.string.fill_camera_off_text),
                modifier,
                PageAction(stringResource(R.string.fill_open_settings)) {
                    sessions.expectReturn()
                    FillStatus.open(
                        activity,
                        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}")),
                    )
                },
            )
        }
    }
}

private fun cameraAllowed(activity: Activity) =
    ContextCompat.checkSelfPermission(activity, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

/** What stops a passkey code on this phone, and the way to change it. */
@Composable
internal fun HandoffHelp(
    problem: HandoffProblem,
    activity: Activity,
    modifier: Modifier,
    beforeSettings: () -> Unit,
    onScanAgain: () -> Unit,
) {
    var settingsMissing by remember(problem) { mutableStateOf(false) }
    val scanAgain = PageAction(stringResource(R.string.fill_scan_again), onScanAgain)
    val openSettings = stringResource(R.string.fill_open_settings)
    fun settings(open: () -> Boolean) = PageAction(openSettings) {
        beforeSettings()
        settingsMissing = !open()
    }
    when (problem) {
        HandoffProblem.OLD_ANDROID -> Message(
            stringResource(R.string.fill_old_android),
            stringResource(R.string.fill_old_android_text),
            modifier,
            scanAgain,
        )
        HandoffProblem.PROVIDER_OFF -> {
            val name = stringResource(R.string.fill_app_name)
            Message(
                stringResource(R.string.fill_provider_off, name),
                stringResource(if (settingsMissing) R.string.fill_provider_off_steps else R.string.fill_provider_off_text, name),
                modifier,
                settings { FillStatus.openPasskeySettings(activity) },
                scanAgain,
            )
        }
        HandoffProblem.BLUETOOTH_OFF -> Message(
            stringResource(R.string.fill_bluetooth_off),
            stringResource(R.string.fill_bluetooth_off_text),
            modifier,
            settings { FillStatus.openBluetoothSettings(activity) },
            scanAgain,
        )
        HandoffProblem.NO_PLAY_SERVICES -> Message(
            stringResource(R.string.fill_no_play_services),
            stringResource(R.string.fill_no_play_services_text),
            modifier,
            scanAgain,
        )
    }
}
