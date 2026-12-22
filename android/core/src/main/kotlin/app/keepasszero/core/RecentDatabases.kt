package app.keepasszero.core

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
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
    private val _items = MutableStateFlow(load())
    override val items: StateFlow<List<DatabaseRef>> = _items.asStateFlow()

    /** Set by [Core]: removes what belongs to a forgotten database. */
    var onForget: suspend (DatabaseRef) -> Unit = {}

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
        change { listOf(item) + it.filter { other -> other.id != id } }
        item
    }

    override fun setKeyFile(id: String, keyFile: Uri?) {
        if (keyFile != null) runCatching { resolver.takePersistableUriPermission(keyFile, READ) }
        val old = _items.value.firstOrNull { it.id == id }?.keyFile
        change { list -> list.map { if (it.id == id) it.copy(keyFile = keyFile) else it } }
        if (old != null) release(old)
    }

    fun opened(id: String) = change { list ->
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

    /** At start: access that a run without a list left behind. */
    fun releaseUnlisted() = resolver.persistedUriPermissions.forEach { release(it.uri) }

    private fun release(uri: Uri) {
        if (_items.value.any { it.uri == uri || it.keyFile == uri }) return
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

    private fun load(): List<DatabaseRef> = runCatching {
        val json = JSONArray(file.readText())
        (0 until json.length()).map { json.getJSONObject(it) }.map {
            fun text(key: String) = if (it.isNull(key)) null else it.getString(key)
            DatabaseRef(
                it.getString("id"), Uri.parse(it.getString("uri")), it.getString("name"),
                text("provider"), text("keyFile")?.let(Uri::parse), it.getLong("lastOpened"),
            )
        }
    }.getOrDefault(emptyList())

    private companion object {
        const val READ = Intent.FLAG_GRANT_READ_URI_PERMISSION
        const val WRITE = Intent.FLAG_GRANT_WRITE_URI_PERMISSION
    }
}
