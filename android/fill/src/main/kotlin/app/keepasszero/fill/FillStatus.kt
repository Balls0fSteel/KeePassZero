package app.keepasszero.fill

import android.app.Activity
import android.bluetooth.BluetoothManager
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentSender
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.view.autofill.AutofillManager
import androidx.annotation.ChecksSdkIntAtLeast
import androidx.credentials.CredentialManager
import app.keepasszero.fill.passkey.LoginProviderService

/** Whether Android uses KeePassZero to fill, and the settings that change it. */
object FillStatus {
    /** Android 14 and later can keep passkeys in an app. */
    @get:ChecksSdkIntAtLeast(api = Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    val passkeysSupported: Boolean
        get() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE

    fun autofillSupported(context: Context): Boolean =
        context.getSystemService(AutofillManager::class.java)?.isAutofillSupported == true

    /** Android's autofill service is ours. */
    fun autofillOn(context: Context): Boolean =
        context.getSystemService(AutofillManager::class.java)?.hasEnabledAutofillServices() == true

    /**
     * KeePassZero is turned on as a place for passkeys and passwords. Null: the phone does not
     * say. Android 14's own check was seen to fail with an error inside the system.
     */
    fun passkeysOn(context: Context): Boolean? {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return false
        val manager = context.getSystemService(android.credentials.CredentialManager::class.java) ?: return false
        return try {
            manager.isEnabledCredentialProviderService(ComponentName(context, LoginProviderService::class.java))
        } catch (_: RuntimeException) {
            null
        }
    }

    fun bluetoothOn(context: Context): Boolean =
        context.getSystemService(BluetoothManager::class.java)?.adapter?.isEnabled == true

    /** Opens the page where autofill is turned on. False when this phone has none. */
    fun openAutofillSettings(activity: Activity): Boolean = open(
        activity,
        Intent(Settings.ACTION_REQUEST_SET_AUTOFILL_SERVICE, Uri.parse("package:${activity.packageName}")),
    )

    /** Opens the page where passkeys are turned on. False: only written steps can help. */
    fun openPasskeySettings(activity: Activity): Boolean {
        if (!passkeysSupported) return false
        try {
            val page = CredentialManager.create(activity).createSettingsPendingIntent()
            activity.startIntentSender(page.intentSender, null, 0, 0, 0)
            return true
        } catch (_: IntentSender.SendIntentException) {
        } catch (_: RuntimeException) {
            // Some makers' builds have no such page: try the older way.
        }
        return open(
            activity,
            Intent(Settings.ACTION_CREDENTIAL_PROVIDER, Uri.parse("package:${activity.packageName}")),
        )
    }

    fun openBluetoothSettings(activity: Activity): Boolean =
        open(activity, Intent(Settings.ACTION_BLUETOOTH_SETTINGS))

    internal fun open(activity: Activity, intent: Intent): Boolean = try {
        activity.startActivity(intent)
        true
    } catch (_: ActivityNotFoundException) {
        false
    } catch (_: SecurityException) {
        false
    }
}
