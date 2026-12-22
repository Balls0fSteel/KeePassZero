package app.keepasszero.fill.scan

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import app.keepasszero.fill.FillStatus

/** Why a passkey code cannot be used on this phone now. */
internal enum class HandoffProblem { OLD_ANDROID, PROVIDER_OFF, BLUETOOTH_OFF, NO_PLAY_SERVICES }

/**
 * Gives a scanned `FIDO:/` link to Google Play services, which runs the exchange with the
 * other device (D34). No other app ever gets the link.
 */
internal object PasskeyHandoff {
    private const val PLAY_SERVICES = "com.google.android.gms"

    fun problem(context: Context): HandoffProblem? = when {
        !FillStatus.passkeysSupported -> HandoffProblem.OLD_ANDROID
        FillStatus.passkeysOn(context) == false -> HandoffProblem.PROVIDER_OFF
        !FillStatus.bluetoothOn(context) -> HandoffProblem.BLUETOOTH_OFF
        else -> null
    }

    fun intent(link: String): Intent =
        Intent(Intent.ACTION_VIEW, Uri.parse(link)).setPackage(PLAY_SERVICES)

    /** False when Play services is missing or does not take the link. */
    fun open(activity: Activity, code: ScannedCode.Passkey): Boolean =
        FillStatus.open(activity, intent(code.link)) ||
            // Intent filters compare schemes by case; some versions may know only this one.
            FillStatus.open(activity, intent("fido" + code.link.removePrefix("FIDO")))
}
