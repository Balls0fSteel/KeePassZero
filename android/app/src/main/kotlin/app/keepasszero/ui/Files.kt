// The system's file pages. The app may stay in the background for them without locking.

package app.keepasszero.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import app.keepasszero.AppModel
import app.keepasszero.R
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.IOException

/** Lets the user pick any file; the result comes to [onPicked]. */
@Composable
fun rememberOpenFile(app: AppModel, onPicked: (Uri) -> Unit): () -> Unit {
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { it?.let(onPicked) }
    return { app.leaveFor { launcher.launch(arrayOf("*/*")) } }
}

/** Lets the user choose a place and a name for a new file. */
@Composable
fun rememberNewFile(app: AppModel, onPicked: (Uri) -> Unit): (String) -> Unit {
    val launcher = rememberLauncherForActivityResult(object : ActivityResultContracts.CreateDocument(ANY) {
        override fun createIntent(context: Context, input: String): Intent =
            super.createIntent(context, input).setType(typeOf(input))
    }) { it?.let(onPicked) }
    return { name -> app.leaveFor { launcher.launch(name) } }
}

private fun AppModel.leaveFor(launch: () -> Unit) {
    core.sessions.expectReturn()
    try {
        launch()
    } catch (_: ActivityNotFoundException) {
        problem = Words(R.string.no_file_picker)
    }
}

private const val ANY = "application/octet-stream"

private fun typeOf(name: String) =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: ANY

/** Keeps the right to read a key file after a restart; not every provider gives it. */
fun keepAccess(context: Context, uri: Uri) {
    try {
        context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
    } catch (_: SecurityException) {
    }
}

fun fileName(context: Context, uri: Uri): String {
    val shown = try {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
    } catch (_: Exception) {
        null
    }
    return shown ?: uri.lastPathSegment?.substringAfterLast('/') ?: ""
}

/** Null when the file cannot be read or holds more than [limit] bytes. */
suspend fun readFile(context: Context, uri: Uri, limit: Int): ByteArray? = withContext(Dispatchers.IO) {
    try {
        context.contentResolver.openInputStream(uri)?.use { input ->
            val buffer = java.io.ByteArrayOutputStream()
            val part = ByteArray(64 * 1024)
            while (true) {
                val count = input.read(part)
                if (count < 0) break
                if (buffer.size() + count > limit) return@use null
                buffer.write(part, 0, count)
            }
            buffer.toByteArray()
        }
    } catch (_: IOException) {
        null
    } catch (_: SecurityException) {
        null
    }
}

suspend fun writeFile(context: Context, uri: Uri, bytes: ByteArray): Boolean = withContext(Dispatchers.IO) {
    try {
        val out = context.contentResolver.openOutputStream(uri, "wt") ?: return@withContext false
        out.use { it.write(bytes) }
        true
    } catch (_: Exception) {
        false
    }
}
