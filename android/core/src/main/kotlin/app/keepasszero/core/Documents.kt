package app.keepasszero.core

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract.Document
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import java.io.File
import java.io.FileNotFoundException
import java.io.FileOutputStream
import java.io.IOException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

internal suspend fun <T> onIo(block: suspend CoroutineScope.() -> T): T = withContext(Dispatchers.IO, block)

/** Files from other apps: reading, and writing that is checked by reading back. */
internal class Documents(
    private val context: Context, private val scope: CoroutineScope, private val clouds: List<Cloud> = emptyList(),
) {
    private val resolver: ContentResolver = context.contentResolver

    /** What a provider says about a file. Any column can be missing. */
    class About(val exists: Boolean, val name: String?, val size: Long?, val flags: Int?)

    /** The service we reach ourselves, for one of its addresses; null for every other file. */
    private fun cloud(uri: Uri): Cloud? {
        if (uri.scheme != Cloud.SCHEME) return null
        // Listed by a build that knows more services than this one.
        return clouds.firstOrNull { it.id == uri.authority } ?: throw StorageException(Failure.NO_ACCESS)
    }

    suspend fun about(uri: Uri): About {
        val cloud = cloud(uri) ?: return aboutNow(uri)
        return cloud.about(uri).let { About(true, it.name, it.size, null) }
    }

    private fun aboutNow(uri: Uri): About {
        if (uri.scheme == ContentResolver.SCHEME_FILE) {
            val file = File(uri.path.orEmpty())
            return About(file.exists(), file.name, file.length(), null)
        }
        val cursor = try {
            resolver.query(uri, null, null, null, null)
        } catch (e: SecurityException) {
            throw StorageException(Failure.NO_ACCESS)
        } catch (_: Exception) {
            null
        }
        cursor?.use {
            if (it.moveToFirst()) {
                fun column(name: String) = it.getColumnIndex(name).takeIf { i -> i >= 0 && !it.isNull(i) }
                return About(
                    true,
                    column(OpenableColumns.DISPLAY_NAME)?.let(it::getString),
                    column(OpenableColumns.SIZE)?.let(it::getLong),
                    column(Document.COLUMN_FLAGS)?.let(it::getInt),
                )
            }
        }
        return About(false, null, null, null)
    }

    /** The providing app's name, when it is one we may see. */
    fun provider(uri: Uri): String? {
        clouds.firstOrNull { uri.scheme == Cloud.SCHEME && it.id == uri.authority }?.let { return it.name }
        val authority = uri.authority?.takeIf { uri.scheme == ContentResolver.SCHEME_CONTENT } ?: return null
        val info = runCatching { context.packageManager.resolveContentProvider(authority, 0) }.getOrNull()
        return info?.applicationInfo?.loadLabel(context.packageManager)?.toString()
    }

    /** Asks a cloud provider to look for a newer version. Most ignore it; none may block us. */
    private suspend fun askForNewest(uri: Uri) {
        if (uri.scheme != ContentResolver.SCHEME_CONTENT) return
        val signal = CancellationSignal()
        val asking = scope.async(Dispatchers.IO) { runCatching { resolver.refresh(uri, null, signal) } }
        if (withTimeoutOrNull(REFRESH_MS) { asking.await() } == null) signal.cancel()
    }

    suspend fun read(uri: Uri, signal: CancellationSignal? = null, limit: Int = MAX_FILE): ByteArray = onIo {
        cloud(uri)?.let { return@onIo it.read(uri, signal, limit) }
        askForNewest(uri)
        readNow(uri, signal, limit)
    }

    /** [read], but gives a provider that shows an empty file while it fetches one some time. */
    suspend fun readSettled(uri: Uri, signal: CancellationSignal? = null): ByteArray {
        var file = read(uri, signal)
        for (pause in EMPTY_PAUSES) {
            if (file.isNotEmpty()) break
            delay(pause)
            file = read(uri, signal)
        }
        return file
    }

    private fun readNow(uri: Uri, signal: CancellationSignal? = null, limit: Int = MAX_FILE): ByteArray {
        try {
            val file = resolver.openAssetFileDescriptor(uri, "r", signal) ?: throw FileNotFoundException()
            return file.use { descriptor ->
                descriptor.createInputStream().use { readAll(it, descriptor.length, limit) }
            }
        } catch (e: Exception) {
            throw StorageException(whyUnreadable(uri, e))
        }
    }

    private fun readAll(from: java.io.InputStream, expected: Long, limit: Int): ByteArray {
        var buffer = ByteArray(expected.coerceIn(0, limit.toLong()).toInt() + SPARE)
        var size = 0
        while (true) {
            val n = from.read(buffer, size, buffer.size - size)
            if (n < 0) return buffer.copyOf(size)
            size += n
            if (size > limit) throw StorageException(Failure.TOO_LARGE)
            if (size == buffer.size) buffer = buffer.copyOf(minOf(size.toLong() * 2, limit + 1L).toInt())
        }
    }

    private fun whyUnreadable(uri: Uri, e: Exception): Failure = when {
        e is StorageException -> e.reason
        e is SecurityException -> Failure.NO_ACCESS
        e is android.os.OperationCanceledException -> Failure.CANCELLED
        e.errno() == OsConstants.EACCES || e.errno() == OsConstants.EPERM -> Failure.NO_ACCESS
        else -> try {
            // A cloud provider that lists the file but cannot open it has no copy here.
            if (aboutNow(uri).exists) Failure.OFFLINE else Failure.FILE_MISSING
        } catch (gone: StorageException) {
            gone.reason
        }
    }

    /**
     * Writes [bytes] and reads them back; returns only when the provider gives exactly these
     * bytes. Closing without an error proves nothing (the write may go through a pipe), and
     * some providers answer with the old version for a moment.
     *
     * [over] is the SHA-256 of the version just read. A service we reach ourselves replaces only
     * that one and otherwise throws [ChangedMeanwhile]; other apps offer no such check.
     */
    suspend fun replace(uri: Uri, bytes: ByteArray, over: String) = onIo {
        cloud(uri)?.let { return@onIo it.replace(uri, bytes, over) }
        val target = openForWriting(uri)
        try {
            writeTo(target, bytes)
        } catch (e: Exception) {
            runCatching { target.closeWithError("write failed") }
            throw StorageException(whyUnwritable(e))
        }
        var last = Failure.WRITE_NOT_KEPT
        for (pause in READ_BACK_PAUSES) {
            delay(pause)
            try {
                if (readNow(uri).contentEquals(bytes)) return@onIo
                last = Failure.WRITE_NOT_KEPT
            } catch (e: StorageException) {
                last = e.reason
            }
        }
        throw StorageException(if (last == Failure.NO_ACCESS) last else Failure.WRITE_NOT_KEPT)
    }

    /** The file is not listed any more. */
    fun forget(uri: Uri) {
        if (uri.scheme == Cloud.SCHEME) clouds.firstOrNull { it.id == uri.authority }?.forget(uri)
    }

    /** For exports: a file that already holds something is never replaced. */
    suspend fun writeNew(uri: Uri, bytes: ByteArray) {
        if (read(uri).isNotEmpty()) throw StorageException(Failure.CONFLICT)
        replace(uri, bytes, sha256(ByteArray(0)))
    }

    private fun openForWriting(uri: Uri): ParcelFileDescriptor {
        var refused: Exception? = null
        // "w" alone is left out: since Android 10 it need not truncate.
        for (mode in listOf("wt", "rwt", "rw")) {
            try {
                resolver.openFileDescriptor(uri, mode)?.let { return it }
            } catch (e: Exception) {
                refused = refused ?: e
            }
        }
        val reason = refused?.let(::whyUnwritable)
        if (reason == Failure.NO_SPACE) throw StorageException(reason)
        // Readable but not writable is another message than gone.
        readable(uri)?.let { throw StorageException(it) }
        val flags = aboutNow(uri).flags
        val saysWritable = flags != null && flags and Document.FLAG_SUPPORTS_WRITE != 0
        val denied = refused is SecurityException || reason == Failure.READ_ONLY
        throw StorageException(if (saysWritable && !denied) Failure.OFFLINE else Failure.READ_ONLY)
    }

    /** Null when the file can be opened for reading, else why not. */
    private fun readable(uri: Uri): Failure? = try {
        resolver.openFileDescriptor(uri, "r")?.close()
        null
    } catch (e: Exception) {
        whyUnreadable(uri, e)
    }

    private fun writeTo(target: ParcelFileDescriptor, bytes: ByteArray) {
        FileOutputStream(target.fileDescriptor).write(bytes)
        // Also for a provider that accepted "wt" and did not truncate.
        val stat = Os.fstat(target.fileDescriptor)
        if (OsConstants.S_ISREG(stat.st_mode) && stat.st_size != bytes.size.toLong()) {
            runCatching { Os.ftruncate(target.fileDescriptor, bytes.size.toLong()) }
        }
        try {
            Os.fsync(target.fileDescriptor)
        } catch (e: ErrnoException) {
            // A pipe cannot be synced; a disk that says it is full or broken counts.
            if (e.isDiskFull() || e.errno == OsConstants.EIO) throw e
        }
        if (target.canDetectErrors()) target.checkError()
        target.close()
    }

    private fun whyUnwritable(e: Exception): Failure = when {
        e.isDiskFull() -> Failure.NO_SPACE
        e is SecurityException -> Failure.READ_ONLY
        e.errno() in setOf(OsConstants.EACCES, OsConstants.EPERM, OsConstants.EROFS) -> Failure.READ_ONLY
        e is IOException || e is ErrnoException -> Failure.WRITE_NOT_KEPT
        else -> Failure.INTERNAL
    }

    companion object {
        /** The same limit as the desktop apps. */
        const val MAX_FILE = 512 shl 20
        const val MAX_KEY_FILE = 16 shl 20
        private const val SPARE = 8192
        private const val REFRESH_MS = 8_000L
        private val EMPTY_PAUSES = longArrayOf(300, 700, 1000)
        private val READ_BACK_PAUSES = longArrayOf(0, 100, 200, 400, 800, 1500, 2000)
    }
}
