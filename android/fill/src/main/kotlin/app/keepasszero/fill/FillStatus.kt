package app.keepasszero.fill

import android.app.Activity
import android.bluetooth.BluetoothManager
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Context
import android.content.ContentResolver
import android.content.Intent
import android.content.IntentSender
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.view.autofill.AutofillManager
import androidx.annotation.ChecksSdkIntAtLeast
import androidx.credentials.CredentialManager
import app.keepasszero.fill.passkey.LoginProviderService
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** A Chrome that has its own switch for filling by another app's service. */
enum class Chrome(val packageName: String) { STABLE("com.android.chrome"), BETA("com.chrome.beta") }

/** How that switch stands. [UNSAID]: an older Chrome, or one that did not answer. */
enum class ChromeFilling { ON, OFF, UNSAID, ABSENT }

/** [ask] gives Chrome's number: 1 on, 0 off, null when it has none. It may throw. */
internal fun chromeFilling(isInstalled: Boolean, ask: () -> Int?): ChromeFilling {
    if (!isInstalled) return ChromeFilling.ABSENT
    return try {
        when (ask()) {
            1 -> ChromeFilling.ON
            0 -> ChromeFilling.OFF
            else -> ChromeFilling.UNSAID
        }
    } catch (_: RuntimeException) {
        ChromeFilling.UNSAID
    }
}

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

    /**
     * Chrome ignores our autofill service until its own switch is on. It is asked away from
     * the main thread: the question may have to start Chrome first.
     */
    suspend fun chromeFilling(context: Context): Map<Chrome, ChromeFilling> = withContext(Dispatchers.IO) {
        Chrome.entries.associateWith { chrome -> chromeFilling(isInstalled(context, chrome)) { askChrome(context, chrome) } }
    }

    private fun isInstalled(context: Context, chrome: Chrome): Boolean = try {
        context.packageManager.getApplicationInfo(chrome.packageName, 0).enabled
    } catch (_: PackageManager.NameNotFoundException) {
        false
    }

    private fun askChrome(context: Context, chrome: Chrome): Int? {
        val uri = Uri.Builder().scheme(ContentResolver.SCHEME_CONTENT)
            .authority("${chrome.packageName}.AutofillThirdPartyModeContentProvider")
            .path("autofill_third_party_mode").build()
        val column = "autofill_third_party_state"
        return context.contentResolver.query(uri, arrayOf(column), null, null, null)?.use {
            if (it.moveToFirst()) it.getInt(it.getColumnIndexOrThrow(column)) else null
        }
    }

    /** Opens [chrome]'s own settings. False when it has no such page. */
    fun openChromeSettings(activity: Activity, chrome: Chrome): Boolean = open(
        activity,
        Intent(Intent.ACTION_APPLICATION_PREFERENCES)
            .addCategory(Intent.CATEGORY_DEFAULT)
            .addCategory(Intent.CATEGORY_APP_BROWSER)
            .addCategory(Intent.CATEGORY_PREFERENCE)
            .setPackage(chrome.packageName),
    )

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
