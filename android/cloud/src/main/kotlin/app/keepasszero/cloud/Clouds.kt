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
    internal var all: List<WebCloud> = emptyList()
    internal val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    fun start(context: Context, oneDriveClientId: String, dropboxAppKey: String, googleClientId: String): List<Cloud> {
        val http = SystemHttp()
        val sealer by lazy { KeystoreSealer() }
        fun folder(name: String) = File(context.noBackupFilesDir, name)
        all = listOfNotNull(
            oneDriveClientId.ifEmpty { null }?.let {
                oneDrive(folder("onedrive"), sealer, http, SignIn(http, it, microsoftRedirect(context), SignIn.microsoft))
            },
            dropboxAppKey.ifEmpty { null }?.let {
                dropbox(folder("dropbox"), sealer, http, SignIn(http, it, dropboxRedirect(context), SignIn.dropbox))
            },
            googleClientId.ifEmpty { null }?.let {
                googleDrive(folder("googledrive"), sealer, http, SignIn(http, it, googleRedirect(context), SignIn.google))
            },
        )
        return all
    }

    internal fun oneDrive(folder: File, sealer: Sealer, http: Http, login: SignIn) =
        WebCloud("onedrive", "OneDrive", folder, sealer, login) { who, token -> Graph(http, token, who?.account?.id) }

    internal fun dropbox(folder: File, sealer: Sealer, http: Http, login: SignIn) =
        WebCloud("dropbox", "Dropbox", folder, sealer, login) { who, token -> Dropbox(http, token, who?.root) }

    internal fun googleDrive(folder: File, sealer: Sealer, http: Http, login: SignIn) =
        WebCloud("googledrive", "Google Drive", folder, sealer, login) { _, token -> Drive(http, token) }

    /** Google knows an Android app by its ID and certificate. One slash only. */
    fun googleRedirect(context: Context) = "${context.packageName}:/google"

    /** Registered word for word in Dropbox's App Console. */
    fun dropboxRedirect(context: Context) = "${context.packageName}://dropbox"

    /** As Microsoft registers an Android app: its name and the SHA-1 of its signing certificate. */
    @SuppressLint("PackageManagerGetSignatures") // Our own, and only to name ourselves.
    fun microsoftRedirect(context: Context): String {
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
        // Each looks only at the answer to its own question.
        if (answer != null && answer.isHierarchical) Clouds.all.forEach { Clouds.scope.launch { it.answered(answer) } }
        packageManager.getLaunchIntentForPackage(packageName)?.let(::startActivity)
        finish()
    }
}
