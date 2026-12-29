package app.keepasszero.pages

import android.content.Context
import android.net.Uri
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.lifecycle.viewModelScope
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.VaultPage
import app.keepasszero.core.Failure
import app.keepasszero.core.Session
import app.keepasszero.core.StorageException
import app.keepasszero.core.now
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntrySummary
import app.keepasszero.ffi.GroupInfo
import app.keepasszero.ffi.SearchOptions
import app.keepasszero.ffi.TagInfo
import app.keepasszero.ffi.UndoState
import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException
import app.keepasszero.ui.Generator
import app.keepasszero.ui.Words
import app.keepasszero.ui.mergeWords
import app.keepasszero.ui.words
import app.keepasszero.ui.writeFile
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** What a list page lists. */
sealed interface Place {
    /** The database's top group. */
    data object Root : Place
    data class Group(val id: String) : Place
    data object All : Place
    data object Favorites : Place
    data object Codes : Place
    data object Passkeys : Place
    data object Expiring : Place
    data class Tag(val name: String) : Place
}

/** One loaded list. */
class Listing(
    val query: String,
    /** The group shown, null for a list across groups. */
    val group: GroupInfo?,
    val groups: List<GroupInfo>,
    val entries: List<EntrySummary>,
    /** For the first page of a database: what is wanted most, from every group. */
    val favorites: List<EntrySummary>,
    val recent: List<EntrySummary>,
    val tree: List<GroupInfo>,
    val tags: List<TagInfo>,
    val undo: UndoState,
    val isEmptyDatabase: Boolean,
    val newestFirst: Boolean,
)

class BrowsePage(app: AppModel, session: Session, val place: Place) : VaultPage(app, session) {
    var query by mutableStateOf("")
    var listing by mutableStateOf<Listing?>(null)
        private set
    var refreshing by mutableStateOf(false)
        private set
    val list = LazyListState()

    override val interceptsBack get() = query.isNotEmpty()

    override fun onBack() {
        query = ""
    }

    override fun close() {
        super.close()
        query = ""
        listing = null
    }

    init {
        scope.launch {
            val order = app.core.settings.current.map { it.newestFirst }.distinctUntilChanged()
            combine(session.revision, snapshotFlow { query.trim() }, order, ::Triple).collectLatest { (_, text, newestFirst) ->
                val new = read { load(it, text, newestFirst) }
                // Null: locked, or this group is gone, also when another copy was merged in.
                if (new == null) return@collectLatest app.remove(this@BrowsePage)
                val moved = listing?.let { it.query != text || it.newestFirst != newestFirst } ?: false
                listing = new
                if (moved) list.requestScrollToItem(0)
            }
        }
        scope.launch { snapshotFlow { query }.collectLatest { if (it.isNotEmpty()) app.core.sessions.userActive() } }
    }

    private fun load(vault: Vault, text: String, newestFirst: Boolean): Listing {
        val tree = vault.groups()
        val info = vault.info()
        val group = when (place) {
            Place.Root -> tree.first { it.id == info.rootGroupId }
            is Place.Group -> tree.firstOrNull { it.id == place.id } ?: throw VaultException.NotFound()
            else -> null
        }
        val inBin = group != null && (group.isRecycleBin || group.inRecycleBin)
        val options = when {
            // A search looks everywhere, but the recycle bin keeps to itself.
            text.isNotEmpty() && inBin -> SearchOptions(groupId = info.recycleBinId, includeSubgroups = true)
            text.isNotEmpty() -> SearchOptions()
            group != null -> SearchOptions(groupId = group.id)
            place is Place.Tag -> SearchOptions(tag = place.name)
            place == Place.Codes -> SearchOptions(hasOtp = true)
            place == Place.Passkeys -> SearchOptions(hasPasskey = true)
            place == Place.Expiring -> SearchOptions(expiresBeforeUnix = now() + EXPIRING_SECONDS)
            else -> SearchOptions()
        }
        var entries = vault.entries(text, options)
        // The core finds one spelling of a tag at a time.
        if (place == Place.Favorites && text.isEmpty()) entries = entries.filter { it.isFavorite }
        // What the list shows already is not repeated below it.
        val elsewhere = if (place != Place.Root || text.isNotEmpty()) emptyList()
        else vault.entries("", SearchOptions()).filter { it.groupId != info.rootGroupId }
        val favorites = elsewhere.filter { it.isFavorite }.inOrder(newestFirst = false).take(MAX_FAVORITES)
        return Listing(
            query = text,
            group = group,
            groups = if (group == null || text.isNotEmpty()) emptyList()
            else tree.filter { it.parentId == group.id }.sortedBy { it.isRecycleBin },
            // The file's order means little on a phone.
            entries = entries.inOrder(newestFirst),
            favorites = favorites,
            recent = elsewhere.filter { it.id !in favorites.map { one -> one.id } }.inOrder(newestFirst = true).take(MAX_RECENT),
            tree = tree,
            tags = if (place == Place.Root) vault.tags().filterNot { isFavoriteTag(it.name) } else emptyList(),
            undo = vault.undoState(),
            isEmptyDatabase = info.entryCount == 0uL,
            newestFirst = newestFirst,
        )
    }

    fun refresh() {
        refreshing = true
        scope.launch {
            try {
                if (session.refresh()) app.note = Words(R.string.merged)
            } finally {
                refreshing = false
            }
        }
    }

    /** Another copy of this database, which stays as it is. */
    fun merge(from: Uri) {
        if (refreshing) return
        refreshing = true
        // Not this page's scope: the result counts also after the user has left it, but not over
        // another database.
        app.viewModelScope.launch {
            try {
                val words = session.merge(from).words()
                if (app.session === session) app.note = words
            } catch (e: StorageException) {
                if (e.reason != Failure.LOCKED && app.session === session) app.problem = e.reason.mergeWords()
            } finally {
                refreshing = false
            }
        }
    }

    fun open(entry: EntrySummary) = app.pushFrom(this, EntryPage(app, session, entry.id))

    fun go(to: Place) = app.pushFrom(this, BrowsePage(app, session, to))

    /** New things go into the group shown, or the top group from a list across groups. */
    fun newEntry() {
        val target = listing?.group ?: listing?.tree?.firstOrNull() ?: return
        app.pushFrom(this, EditPage(app, session, null, target.id))
    }

    fun newGroup(name: String) {
        val target = listing?.group ?: listing?.tree?.firstOrNull() ?: return
        run { listOf(Command.AddGroup(target.id, name)) }
    }

    /** The group may live on in the recycle bin; its page closes in any case. */
    fun deleteGroup(id: String) {
        scope.launch {
            if (app.change { listOf(Command.DeleteGroup(id)) }) app.remove(this@BrowsePage)
            else app.problem = Words(R.string.change_refused)
        }
    }

    /** Applies a change that needs no more than a word when it is refused. */
    fun run(build: (Vault) -> List<Command>) {
        scope.launch { if (!app.change(build)) app.problem = Words(R.string.change_refused) }
    }

    var generator: Generator? = null

    fun revise(redo: Boolean) {
        scope.launch {
            val done = if (redo) app.redo() else app.undo()
            if (!done) app.problem = Words(R.string.change_refused)
        }
    }

    /** All entries as CSV, not encrypted: the user has read the warning. */
    fun export(context: Context, to: Uri) {
        scope.launch {
            var csv: ByteArray? = null
            // Wiped on a lock in the middle as well.
            val written = try {
                read { vault -> vault.exportCsv().also { csv = it } }?.let { writeFile(context, to, it) } == true
            } finally {
                csv?.fill(0)
            }
            if (written) app.note = Words(R.string.export_done) else app.problem = Words(R.string.export_failed)
        }
    }

    @Composable
    override fun Content() = BrowseScreen(this)

    private companion object {
        const val MAX_FAVORITES = 6
        const val MAX_RECENT = 5
        const val EXPIRING_SECONDS = 30 * 86_400L
    }
}
