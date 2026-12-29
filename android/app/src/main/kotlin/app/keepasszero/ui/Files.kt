// The system's file pages. The app may stay in the background for them without locking.

package app.keepasszero.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import androidx.compose.runtime.Composable
import app.keepasszero.AppModel
import app.keepasszero.FileWindow
import app.keepasszero.R
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import java.io.FileOutputStream

/** Lets the user pick any file; the result comes to [onPicked]. */
@Composable
fun rememberOpenFile(app: AppModel, kind: FileWindow.Kind = FileWindow.Kind.USE, onPicked: (Uri) -> Unit): () -> Unit {
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { it?.let(onPicked) }
    return { app.leaveFor(kind) { launcher.launch(arrayOf("*/*")) } }
}

/** Lets the user choose a place and a name for a new file. */
@Composable
fun rememberNewFile(app: AppModel, onPicked: (Uri) -> Unit): (String) -> Unit {
    val launcher = rememberLauncherForActivityResult(object : ActivityResultContracts.CreateDocument(ANY) {
        override fun createIntent(context: Context, input: String): Intent =
            super.createIntent(context, input).setType(typeOf(input))
    }) { it?.let(onPicked) }
    return { name -> app.leaveFor(FileWindow.Kind.NEW) { launcher.launch(name) } }
}

private fun AppModel.leaveFor(kind: FileWindow.Kind, launch: () -> Unit) {
    core.sessions.expectReturn()
    fileWindow = FileWindow(kind, pages.lastOrNull())
    try {
        launch()
    } catch (_: ActivityNotFoundException) {
        fileWindow = null
        problem = Words(R.string.no_file_picker)
    }
}

private const val ANY = "application/octet-stream"

private fun typeOf(name: String): String {
    val extension = name.substringAfterLast('.', "").lowercase()
    // Older versions of Android know CSV by another name.
    if (extension == "csv") return "text/csv"
    return MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension) ?: ANY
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

/** What [readBounded] gives. */
sealed interface FileRead {
    class Bytes(val bytes: ByteArray) : FileRead
    data object TooLarge : FileRead
    data object Failed : FileRead
}

/** Reads a file into memory only; no buffer but the result keeps what was in it. */
suspend fun readBounded(context: Context, uri: Uri, limit: Int): FileRead = withContext(Dispatchers.IO) {
    var buffer = ByteArray(64 * 1024)
    try {
        context.contentResolver.openInputStream(uri)?.use { input ->
            var size = 0
            while (true) {
                if (size == buffer.size) {
                    if (size > limit) return@use FileRead.TooLarge
                    // One byte more than allowed tells a full file from one that is too large.
                    val larger = buffer.copyOf(minOf(size * 2, limit + 1))
                    buffer.fill(0)
                    buffer = larger
                }
                val count = input.read(buffer, size, buffer.size - size)
                if (count < 0) break
                size += count
            }
            if (size > limit) FileRead.TooLarge else FileRead.Bytes(buffer.copyOf(size))
        } ?: FileRead.Failed
    } catch (_: OutOfMemoryError) {
        FileRead.TooLarge
    } catch (_: Exception) {
        FileRead.Failed
    } finally {
        buffer.fill(0)
    }
}

/** Null when the file cannot be read or holds more than [limit] bytes. */
suspend fun readFile(context: Context, uri: Uri, limit: Int): ByteArray? =
    (readBounded(context, uri, limit) as? FileRead.Bytes)?.bytes

/** False when it did not work; what was written until then is removed again. */
suspend fun writeFile(context: Context, uri: Uri, bytes: ByteArray): Boolean = withContext(Dispatchers.IO) {
    var begun = false
    try {
        val out = context.contentResolver.openOutputStream(uri, "wt") ?: return@withContext false
        begun = true
        out.use {
            it.write(bytes)
            try {
                (it as? FileOutputStream)?.fd?.let(Os::fsync)
            } catch (e: ErrnoException) {
                // A pipe to another app cannot be synced. A full or broken disk is an error.
                if (e.errno !in NO_SYNC) throw e
            }
        }
        true
    } catch (_: Exception) {
        if (begun) removePart(context, uri)
        false
    }
}

private val NO_SYNC = setOf(OsConstants.EINVAL, OsConstants.ENOTSUP, OsConstants.EOPNOTSUPP, OsConstants.ENOSYS)

enum class NewFile { SAVED, NOT_EMPTY, FAILED }

/**
 * For a secret that must not get lost: [NewFile.SAVED] only when the file gives the same bytes
 * back. A file that already holds something is never replaced, whatever the user chose.
 */
suspend fun writeNewFile(context: Context, uri: Uri, bytes: ByteArray): NewFile {
    when (readBounded(context, uri, 0)) {
        is FileRead.Bytes -> Unit
        FileRead.TooLarge -> return NewFile.NOT_EMPTY
        FileRead.Failed -> return NewFile.FAILED
    }
    if (!writeFile(context, uri, bytes)) return NewFile.FAILED
    // Some providers answer with the old version for a moment.
    for (pause in READ_BACK_PAUSES) {
        delay(pause)
        val back = readFile(context, uri, bytes.size) ?: continue
        val same = back.contentEquals(bytes)
        back.fill(0)
        if (same) return NewFile.SAVED
    }
    withContext(Dispatchers.IO) { removePart(context, uri) }
    return NewFile.FAILED
}

private val READ_BACK_PAUSES = longArrayOf(0, 100, 200, 400, 800, 1500)

/** A new file that was never written to. One that holds something is left alone. */
suspend fun removeIfEmpty(context: Context, uri: Uri) {
    if (readBounded(context, uri, 0) is FileRead.Bytes) withContext(Dispatchers.IO) { removePart(context, uri) }
}

/** Half a file is of no use, and may hold passwords. Emptied when it cannot be deleted. */
private fun removePart(context: Context, uri: Uri) {
    val deleted = try {
        DocumentsContract.deleteDocument(context.contentResolver, uri)
    } catch (_: Exception) {
        false
    }
    if (!deleted) try {
        context.contentResolver.openOutputStream(uri, "wt")?.close()
    } catch (_: Exception) {
    }
}
