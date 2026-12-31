package app.vaultbadger.core

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.CancellationSignal
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

/** The databases the user opened, in a private file. Kept only in memory when so set. */
internal class RecentDatabases(
    context: Context,
    private val file: File,
    private val documents: Documents,
    private val settings: SettingsStore,
) : Recents {
    private val resolver: ContentResolver = context.contentResolver
    private val stored = load()
    private val _items = MutableStateFlow(stored.orEmpty())
    override val items: StateFlow<List<DatabaseRef>> = _items.asStateFlow()

    /** Set by [Core]: removes what belongs to a forgotten database. */
    var onForget: suspend (DatabaseRef) -> Unit = {}

    /** Set by [Core]: whether changes wait that are not in the file. */
    var hasUnsaved: suspend (DatabaseRef) -> Boolean = { true }

    /** Tests set it: a test's own files are never lent. */
    var canWrite: (Uri) -> Boolean = {
        it.scheme != ContentResolver.SCHEME_CONTENT ||
            context.checkCallingOrSelfUriPermission(it, WRITE) == PackageManager.PERMISSION_GRANTED
    }

    override suspend fun add(uri: Uri): DatabaseRef = onIo {
        for (flags in listOf(READ or WRITE, READ)) {
            // A provider may grant only reading, or only until we are closed.
            if (runCatching { resolver.takePersistableUriPermission(uri, flags) }.isSuccess) break
        }
        val about = documents.about(uri)
        val id = sha256(uri.toString().toByteArray()).take(32)
        val old = _items.value.firstOrNull { it.id == id }
        val name = about.name?.takeIf { it.isNotBlank() } ?: old?.name
            ?: uri.lastPathSegment?.substringAfterLast('/')?.takeIf { it.isNotBlank() } ?: "KDBX"
        val item = DatabaseRef(id, uri, name, documents.provider(uri), old?.keyFile, old?.lastOpened ?: 0)
        val namesakes = _items.value.filter { it.id != id && it.name == name && it.provider == item.provider }
        if (isLent(item)) {
            val same = namesakes.firstOrNull { !isLent(it) && isSameFile(item, it, about.size) }
            if (same != null) {
                change { listOf(same) + it.filter { other -> other.id != same.id } }
                return@onIo same
            }
        } else {
            // Lent before it was picked: a second line for it would only confuse.
            namesakes.filter { isLent(it) && !hasUnsaved(it) }.forEach { forget(it.id) }
        }
        // Only the newest file that was never unlocked is kept: others could fill the list.
        _items.value.filter { it.id != id && it.lastOpened == 0L && !hasUnsaved(it) }.forEach { forget(it.id) }
        change { listOf(item) + it.filter { other -> other.id != id } }
        item
    }

    override fun isLent(database: DatabaseRef) = !canWrite(database.uri) && !isLasting(database.uri)

    private fun isLasting(uri: Uri) = uri.scheme != ContentResolver.SCHEME_CONTENT ||
        resolver.persistedUriPermissions.any { it.uri == uri && it.isReadPermission }

    /** Names repeat in other folders, so only equal bytes count. */
    private suspend fun isSameFile(lent: DatabaseRef, known: DatabaseRef, size: Long?): Boolean = coroutineScope {
        val signal = CancellationSignal()
        val timer = launch {
            delay(COMPARE_MS)
            signal.cancel()
        }
        try {
            val knownSize = documents.about(known.uri).size
            (size == null || knownSize == null || size == knownSize) &&
                documents.read(lent.uri, signal).contentEquals(documents.read(known.uri, signal))
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            false
        } finally {
            timer.cancel()
        }
    }

    override fun lastUsed(): DatabaseRef? {
        val last = _items.value.maxByOrNull { it.lastOpened }?.takeIf { it.lastOpened > 0 } ?: return null
        return last.takeIf { isLasting(it.uri) }
    }

    /** The key file of the open database, readable until the lock also when it is not remembered. */
    @Volatile
    private var inUse: Uri? = null

    /** [keyFile]: null when no database is open, or it has none. */
    fun use(keyFile: Uri?) {
        keyFile?.let(::keepReadable)
        val old = inUse
        inUse = keyFile
        old?.let(::release)
    }

    /** Not every app allows lasting access; the file then works for this once. */
    private fun keepReadable(uri: Uri) = runCatching { resolver.takePersistableUriPermission(uri, READ) }

    override fun setKeyFile(id: String, keyFile: Uri?) {
        keyFile?.let(::keepReadable)
        val old = _items.value.firstOrNull { it.id == id }?.keyFile
        change { list -> list.map { if (it.id == id) it.copy(keyFile = keyFile) else it } }
        if (old != null) release(old)
    }

    override fun opened(id: String) = change { list ->
        val item = list.firstOrNull { it.id == id } ?: return@change list
        listOf(item.copy(lastOpened = System.currentTimeMillis())) + (list - item)
    }

    override suspend fun forget(id: String) = onIo {
        val item = _items.value.firstOrNull { it.id == id } ?: return@onIo
        // While it is still listed and readable: whether its unsaved copy holds anything new.
        onForget(item)
        change { list -> list.filter { it.id != id } }
        release(item.uri)
        item.keyFile?.let(::release)
    }

    /** The user no longer wants a list. Access to [open] stays until the next start. */
    fun forgetAll(open: DatabaseRef?) {
        val gone = _items.value
        change { emptyList() }
        gone.filter { it.id != open?.id }.forEach {
            release(it.uri)
            it.keyFile?.let(::release)
        }
    }

    /**
     * At start, before anything is opened: access that an earlier run left behind. Android keeps
     * a limited number, and drops the oldest, which could be a database in the list.
     */
    fun releaseUnlisted() = unlisted(resolver.persistedUriPermissions.map { it.uri }).forEach(::release)

    /** None when the list could not be read: what is missing from it may still be wanted. */
    fun unlisted(granted: List<Uri>): List<Uri> =
        if (stored == null && settings.current.value.rememberDatabases) emptyList() else granted.filterNot(::isNeeded)

    private fun isNeeded(uri: Uri) = uri == inUse || _items.value.any { it.uri == uri || it.keyFile == uri }

    private fun release(uri: Uri) {
        if (isNeeded(uri)) return
        documents.forget(uri)
        for (flags in listOf(READ or WRITE, READ)) {
            if (runCatching { resolver.releasePersistableUriPermission(uri, flags) }.isSuccess) return
        }
    }

    @Synchronized
    private fun change(edit: (List<DatabaseRef>) -> List<DatabaseRef>) {
        _items.value = edit(_items.value)
        if (!settings.current.value.rememberDatabases) {
            file.delete()
            return
        }
        val json = JSONArray()
        for (item in _items.value) {
            json.put(
                JSONObject().put("uri", item.uri.toString()).put("name", item.name)
                    .put("provider", item.provider).put("keyFile", item.keyFile?.toString())
                    .put("lastOpened", item.lastOpened).put("id", item.id),
            )
        }
        // The list is a convenience: no space for it must not stop an unlock.
        runCatching { writeDurably(file, json.toString().toByteArray()) }
    }

    /** Null when there is no list, or none that can be read. */
    private fun load(): List<DatabaseRef>? = runCatching {
        val json = JSONArray(file.readText())
        (0 until json.length()).map { json.getJSONObject(it) }.map {
            fun text(key: String) = if (it.isNull(key)) null else it.getString(key)
            DatabaseRef(
                it.getString("id"), Uri.parse(it.getString("uri")), it.getString("name"),
                text("provider"), text("keyFile")?.let(Uri::parse), it.getLong("lastOpened"),
            )
        }
    }.getOrNull()

    private companion object {
        const val COMPARE_MS = 10_000L
        const val READ = Intent.FLAG_GRANT_READ_URI_PERMISSION
        const val WRITE = Intent.FLAG_GRANT_WRITE_URI_PERMISSION
    }
}
