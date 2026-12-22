package app.keepasszero.core

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelFileDescriptor
import android.os.ProxyFileDescriptorCallback
import android.os.storage.StorageManager
import android.provider.DocumentsContract.Document
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.OsConstants
import java.io.File
import java.io.FileNotFoundException
import java.util.concurrent.ConcurrentHashMap
import kotlin.concurrent.thread

/** One file as a cloud app would offer it, with the ways such apps go wrong. */
class FakeFile(val name: String, @Volatile var bytes: ByteArray) {
    val uri: Uri = Uri.parse("content://${MisbehavingProvider.AUTHORITY}/$name")

    @Volatile var refuseModes = emptySet<String>()
    @Volatile var truncates = true
    /** Through a pipe: the writer never sees what becomes of its bytes. */
    @Volatile var pipe = false
    @Volatile var dropWrites = false
    /** Reads give the version before the write this many times. */
    @Volatile var staleReads = 0
    /** Keeps only so many bytes of a write. */
    @Volatile var cutAt: Int? = null
    @Volatile var revoked = false
    @Volatile var gone = false
    @Volatile var offline = false
    @Volatile var diskFull = false
    @Volatile var nullColumns = false
    @Volatile var shownAs = name
    @Volatile var flags: Int? = Document.FLAG_SUPPORTS_WRITE
    /** Reads wait this long. */
    @Volatile var slow = 0L
    @Volatile var onRead: (() -> Unit)? = null
    @Volatile var onWrite: (() -> Unit)? = null
    @Volatile var writes = 0
    @Volatile var refreshes = 0
    @Volatile var modes = emptyList<String>()

    private var before = bytes

    fun reading(): ByteArray {
        onRead?.invoke()
        if (slow > 0) Thread.sleep(slow)
        if (staleReads > 0) {
            staleReads--
            return before
        }
        return bytes
    }

    @Synchronized
    fun written(new: ByteArray) {
        writes++
        before = bytes
        if (dropWrites) return
        val kept = cutAt?.let { new.copyOf(minOf(it, new.size)) } ?: new
        bytes = if (truncates || kept.size >= bytes.size) kept else kept + bytes.copyOfRange(kept.size, bytes.size)
        onWrite?.invoke()
    }
}

class MisbehavingProvider : ContentProvider() {
    override fun onCreate() = true

    private fun file(uri: Uri): FakeFile {
        val file = files[uri.lastPathSegment] ?: throw FileNotFoundException()
        if (file.revoked) throw SecurityException()
        if (file.gone) throw FileNotFoundException()
        return file
    }

    override fun query(uri: Uri, p: Array<String>?, s: String?, a: Array<String>?, o: String?): Cursor? {
        val file = try {
            file(uri)
        } catch (_: FileNotFoundException) {
            return null
        }
        val columns = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE, Document.COLUMN_FLAGS)
        return MatrixCursor(columns).apply {
            if (file.nullColumns) addRow(arrayOf<Any?>(null, null, null))
            else addRow(arrayOf<Any?>(file.shownAs, file.bytes.size, file.flags))
        }
    }

    override fun refresh(uri: Uri, extras: android.os.Bundle?, signal: android.os.CancellationSignal?): Boolean {
        files[uri.lastPathSegment]?.let { it.refreshes++ }
        return true
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val file = file(uri)
        if (file.offline) throw FileNotFoundException()
        if (mode == "r") return give(file.reading())
        file.modes += mode
        if (mode in file.refuseModes) throw FileNotFoundException()
        return when {
            file.diskFull -> full(file)
            file.pipe -> take(file)
            else -> direct(file, mode)
        }
    }

    private fun temporary() = File.createTempFile("fake", null, context!!.cacheDir)

    private fun give(bytes: ByteArray): ParcelFileDescriptor {
        val temp = temporary().apply { writeBytes(bytes) }
        return ParcelFileDescriptor.open(temp, ParcelFileDescriptor.MODE_READ_ONLY).also { temp.delete() }
    }

    /** The writer gets a real file; its content counts when it is closed. */
    private fun direct(file: FakeFile, mode: String): ParcelFileDescriptor {
        val temp = temporary().apply { writeBytes(file.bytes) }
        val truncate = 't' in mode && file.truncates
        val flags = ParcelFileDescriptor.MODE_READ_WRITE or
            if (truncate) ParcelFileDescriptor.MODE_TRUNCATE else 0
        val closed = java.util.concurrent.CountDownLatch(1)
        val target = ParcelFileDescriptor.open(temp, flags, handler) {
            // The descriptor decided about its length itself.
            val honest = file.truncates
            file.truncates = true
            file.written(temp.readBytes())
            file.truncates = honest
            temp.delete()
            closed.countDown()
        }
        return target
    }

    private fun take(file: FakeFile): ParcelFileDescriptor {
        val (from, to) = ParcelFileDescriptor.createReliablePipe()
        thread { file.written(ParcelFileDescriptor.AutoCloseInputStream(from).use { it.readBytes() }) }
        return to
    }

    private fun full(file: FakeFile): ParcelFileDescriptor {
        file.written(ByteArray(0))
        val callback = object : ProxyFileDescriptorCallback() {
            override fun onGetSize() = 0L
            override fun onWrite(offset: Long, size: Int, data: ByteArray): Int =
                throw ErrnoException("write", OsConstants.ENOSPC)
            override fun onRelease() = Unit
        }
        return context!!.getSystemService(StorageManager::class.java)
            .openProxyFileDescriptor(ParcelFileDescriptor.MODE_WRITE_ONLY, callback, handler)
    }

    override fun getType(uri: Uri) = "application/octet-stream"
    override fun insert(uri: Uri, values: ContentValues?) = null
    override fun delete(uri: Uri, s: String?, a: Array<String>?) = 0
    override fun update(uri: Uri, v: ContentValues?, s: String?, a: Array<String>?) = 0

    companion object {
        const val AUTHORITY = "app.keepasszero.core.test.files"
        val files = ConcurrentHashMap<String, FakeFile>()
        private val handler by lazy { Handler(HandlerThread("fake files").apply { start() }.looper) }

        fun put(name: String, bytes: ByteArray) = FakeFile(name, bytes).also { files[name] = it }
    }
}
