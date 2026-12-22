package app.keepasszero.cloud

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.util.Base64
import app.keepasszero.core.Cloud
import java.io.File
import java.security.MessageDigest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/** The services this build can reach. One without the ID its maker registered is left out. */
object Clouds {
    internal var oneDrive: OneDrive? = null
    internal val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    fun start(context: Context, oneDriveClientId: String): List<Cloud> {
        if (oneDriveClientId.isEmpty()) return emptyList()
        val http = SystemHttp()
        val login = MicrosoftSignIn(http, oneDriveClientId, redirect(context))
        val folder = File(context.noBackupFilesDir, "onedrive")
        return listOf(OneDrive(folder, KeystoreSealer(), http, login).also { oneDrive = it })
    }

    /** As Microsoft registers an Android app: its name and the SHA-1 of its signing certificate. */
    @SuppressLint("PackageManagerGetSignatures") // Our own, and only to name ourselves.
    fun redirect(context: Context): String {
        val packages = context.packageManager
        @Suppress("DEPRECATION")
        val certificate = packages.getPackageInfo(context.packageName, PackageManager.GET_SIGNING_CERTIFICATES)
            .signingInfo!!.apkContentsSigners.first().toByteArray()
        val hash = MessageDigest.getInstance("SHA-1").digest(certificate)
        return "msauth://${context.packageName}/" + encoded(Base64.encodeToString(hash, Base64.NO_WRAP))
    }
}

/** The browser ends a sign-in here. Shows nothing, and returns to the app. */
class RedirectActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        take(intent.data)
    }

    override fun onNewIntent(intent: android.content.Intent) {
        super.onNewIntent(intent)
        take(intent.data)
    }

    private fun take(answer: Uri?) {
        val service = Clouds.oneDrive
        if (answer != null && answer.isHierarchical && service != null) Clouds.scope.launch { service.answered(answer) }
        packageManager.getLaunchIntentForPackage(packageName)?.let(::startActivity)
        finish()
    }
}
