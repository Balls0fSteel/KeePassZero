// What the activity shows: a stack of pages, the open database, and links that wait for one.

package app.keepasszero

import android.content.Context
import android.net.Uri
import android.os.Build
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import app.keepasszero.core.Cloud
import app.keepasszero.core.CloudState
import app.keepasszero.core.CoreServices
import app.keepasszero.core.DatabaseRef
import app.keepasszero.core.EditOutcome
import app.keepasszero.core.Failure
import app.keepasszero.core.SaveState
import app.keepasszero.core.Session
import app.keepasszero.core.SessionState
import app.keepasszero.core.StorageException
import app.keepasszero.core.failure
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException
import app.keepasszero.pages.BrowsePage
import app.keepasszero.pages.CodeLink
import app.keepasszero.pages.CodeSetupPage
import app.keepasszero.pages.EditPage
import app.keepasszero.pages.EntryPage
import app.keepasszero.pages.HomePage
import app.keepasszero.pages.Place
import app.keepasszero.pages.ScanPage
import app.keepasszero.pages.UnlockPage
import app.keepasszero.ui.IconCache
import app.keepasszero.ui.Words
import app.keepasszero.ui.removeIfEmpty
import app.keepasszero.ui.words
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select

/** The system's file window is open for [page]; null: for a page of an app that has ended since. */
class FileWindow(val kind: Kind, val page: Page?) {
    /** For a database to open, a file the page itself uses, or a new file. */
    enum class Kind { OPEN, USE, NEW }
}

class AppModel(
    val core: CoreServices,
    private val saves: CoroutineScope,
) : ViewModel() {
    val pages = mutableStateListOf<Page>()

    var session by mutableStateOf<Session?>(null)
        private set

    /** For a moment after each save: the file holds what is on screen. */
    var justSaved by mutableStateOf(false)
        private set

    /** The old format must be converted before anything can be saved: the question is on screen. */
    var asksUpgrade by mutableStateOf(false)

    /** A lock cut an edit off: whether to make it now is on screen. */
    var asksDraft by mutableStateOf(false)
        private set

    /** The database whose lock cut off an edit that was to be kept. */
    private var draftOf: String? = null

    /** A short note at the bottom, and a problem that waits for the user. */
    var note by mutableStateOf<Words?>(null)
    var problem by mutableStateOf<Words?>(null)

    /** A one-time-code link that waits until the user picks its entry. */
    var link by mutableStateOf<CodeLink?>(null)
        private set
    private var linkTimer: Job? = null

    /** The system prompt for quick unlock comes up once, when the unlock page is next in front. */
    var offersQuickUnlock by mutableStateOf(false)

    /** Another app was in front, or this one has just started. */
    var wasAway = true

    val icons = IconCache()

    var fileWindow: FileWindow? = null

    /** Where the user was, by id only, to return there after unlocking the same database. */
    private class Spot(val database: String, val places: List<Place>, val entry: String?)

    private var spot: Spot? = null
    private var watch: Job? = null

    init {
        pages += HomePage(this)
        viewModelScope.launch {
            core.sessions.state.collect { state ->
                if (state is SessionState.Open) enter(state.session) else leave()
            }
        }
    }

    private var isStarted = false

    /**
     * Straight to the database used last; Back leads to the list. Not when a file came along:
     * the quick unlock prompt would come up for the wrong database first.
     */
    fun begin(withFile: Boolean) {
        if (isStarted) return
        isStarted = true
        if (withFile || session != null || pages.size > 1) return
        core.recents.lastUsed()?.let { pages += UnlockPage(this, it) }
    }

    override fun onCleared() {
        pages.forEach { it.close() }
        pages.clear()
    }

    // Pages

    fun push(page: Page) {
        pages += page
    }

    /** From a list that may have an entry open beside it: the new page takes its place. */
    fun pushFrom(list: Page, page: Page) {
        closeAbove(list)
        push(page)
    }

    /** The back arrow of a list, which need not be the page in front. */
    fun backFrom(list: Page) {
        closeAbove(list)
        back()
    }

    /** Closes what was opened from [page]. */
    fun backTo(page: Page) = closeAbove(page)

    private fun closeAbove(page: Page) {
        while (page in pages && pages.last() !== page) remove(pages.last())
    }

    fun back() {
        val top = pages.last()
        if (top.interceptsBack) top.onBack() else if (pages.size > 1) remove(top)
    }

    fun remove(page: Page) {
        if (pages.size > 1 && pages.remove(page)) page.close()
    }

    private fun show(new: List<Page>) {
        val old = pages.toList()
        pages.clear()
        pages.addAll(new)
        old.filter { it !in new }.forEach { it.close() }
    }

    // The open database

    private fun enter(opened: Session) {
        if (opened === session) return
        leave()
        session = opened
        justSaved = false
        asksUpgrade = false
        asksDraft = opened.hasDraft
        // No room for the copy, or the change was refused.
        if (!asksDraft && draftOf == opened.database.id) problem = Words(R.string.edit_lost)
        if (draftOf == opened.database.id) draftOf = null
        offersQuickUnlock = false
        watch = viewModelScope.launch {
            var saving = false
            opened.saveState.collectLatest { state ->
                if (state == SaveState.Pending(Failure.UPGRADE_NEEDED)) asksUpgrade = true
                justSaved = saving && state == SaveState.Clean
                saving = state == SaveState.Saving
                if (justSaved) {
                    delay(SAVED_SHOWN_MS)
                    justSaved = false
                }
            }
        }
        val back = spot?.takeIf { it.database == opened.database.id }
        spot = null
        when (cloudOf(opened.database)?.state(opened.database.uri)) {
            CloudState.OFFLINE -> note = Words(R.string.offline_version)
            CloudState.SIGN_IN -> note = Words(R.string.sign_in_version)
            else -> Unit
        }
        show(
            buildList {
                add(BrowsePage(this@AppModel, opened, Place.Root))
                back?.places?.forEach { add(BrowsePage(this@AppModel, opened, it)) }
                back?.entry?.let { add(EntryPage(this@AppModel, opened, it)) }
                if (link != null) add(CodeSetupPage(this@AppModel, opened))
            }
        )
    }

    private fun leave() {
        val closed = session ?: return
        session = null
        watch?.cancel()
        justSaved = false
        asksUpgrade = false
        asksDraft = false
        icons.clear()
        spot = Spot(
            closed.database.id,
            pages.filterIsInstance<BrowsePage>().map { it.place }.filter { it != Place.Root },
            pages.filterIsInstance<EntryPage>().lastOrNull()?.id,
        )
        val cutOff = pages.filterIsInstance<EditPage>().firstOrNull { it.isUnsaved }
        // Asked now: a page that is gone has no text any more.
        val canWait = cutOff?.canWait == true
        show(listOf(HomePage(this), UnlockPage(this, asListed(closed.database))))
        when {
            cutOff == null -> Unit
            canWait -> {
                draftOf = closed.database.id
                note = Words(R.string.edit_waits)
            }
            else -> problem = Words(R.string.edit_lost)
        }
    }

    fun answerDraft(keep: Boolean) {
        asksDraft = false
        val on = session ?: return
        saves.launch {
            if (!keep) on.dropDraft()
            else if (!on.restoreDraft() && session === on) problem = Words(R.string.edit_not_restored)
        }
    }

    /** The app goes behind another one, where it may be ended without another word. */
    fun left() {
        wasAway = true
        session?.keepAside()
    }

    /** The file window answered and no page is waiting. */
    fun unheard(kind: FileWindow.Kind, uri: Uri, context: Context) {
        when (kind) {
            FileWindow.Kind.OPEN -> open(uri)
            // An attachment, a key file or an export is no database to open.
            FileWindow.Kind.USE -> problem = Words(R.string.file_not_used)
            FileWindow.Kind.NEW -> viewModelScope.launch {
                removeIfEmpty(context, uri)
                problem = Words(R.string.nothing_saved)
            }
        }
    }

    /** The app is in front again. A turned phone is no return. */
    fun returned() {
        if (!wasAway) return
        wasAway = false
        offersQuickUnlock = true
        if (pages.any { it is EditPage }) session?.dropAside()
        // The file may have been changed on another device meanwhile.
        val on = session ?: return
        viewModelScope.launch { if (on.refresh() && session === on) note = Words(R.string.merged) }
    }

    /** Its key file may have changed since the database was opened. */
    fun asListed(database: DatabaseRef): DatabaseRef = core.recents.items.value.firstOrNull { it.id == database.id } ?: database

    /** The service a database is on, when we reach it ourselves. */
    fun cloudOf(database: DatabaseRef): Cloud? =
        core.clouds.firstOrNull { database.uri.scheme == Cloud.SCHEME && it.id == database.uri.authority }

    val isEditing: Boolean get() = pages.any { it is EditPage && it.isDirty }

    fun open(uri: Uri) {
        viewModelScope.launch {
            try {
                open(core.recents.add(uri))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                problem = ((e as? StorageException)?.reason ?: Failure.NO_ACCESS).words()
            }
        }
    }

    /** The file of the open database was picked again, after it could not be reached. */
    fun chooseAgain(uri: Uri) {
        viewModelScope.launch {
            try {
                val chosen = core.recents.add(uri)
                // The same one: access is back. The save merges what the file holds.
                if (chosen.id == session?.database?.id) save() else open(chosen)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                problem = ((e as? StorageException)?.reason ?: Failure.NO_ACCESS).words()
            }
        }
    }

    fun open(database: DatabaseRef) {
        if (session?.database?.id == database.id) return
        if (isEditing) {
            problem = Words(R.string.finish_edit_first)
            return
        }
        core.sessions.lock()
        leave()
        show(listOf(HomePage(this), UnlockPage(this, database)))
        offersQuickUnlock = true
    }

    fun closeDatabase() {
        core.sessions.lock()
        leave()
        show(listOf(HomePage(this)))
    }

    fun lock() {
        core.sessions.lock()
        leave()
    }

    /** Copies a secret and wipes [value]. [says]: with a note, for a page that does not show it itself. */
    fun copy(value: ByteArray, label: String, says: Boolean = true) {
        core.clipboard.copy(value)
        value.fill(0)
        // Android 13 and later show the copy themselves.
        if (says && Build.VERSION.SDK_INT < 33) {
            val seconds = core.settings.current.value.clipboardSeconds
            note = if (seconds > 0) Words(R.string.copied_clears, listOf(label, seconds)) else Words(R.string.copied, label)
        }
    }

    // Changes

    /**
     * Applies one change and saves it. Returns as soon as the change is in memory; the save goes
     * on, also without the activity, and its result shows in the save line. False: refused, and
     * nothing changed.
     */
    suspend fun change(build: (Vault) -> List<Command>): Boolean = change({}, build)

    /** [onRefused] hears why, when the core said it. */
    suspend fun change(onRefused: (Failure) -> Unit, build: (Vault) -> List<Command>): Boolean {
        val started = CompletableDeferred<Unit>()
        return step(started) { on ->
            try {
                on.edit { vault ->
                    started.complete(Unit)
                    build(vault)
                }
            } catch (e: VaultException) {
                onRefused(e.failure())
                throw e
            }
        }
    }

    suspend fun undo(): Boolean = step(CompletableDeferred(Unit)) { it.undo() }

    suspend fun redo(): Boolean = step(CompletableDeferred(Unit)) { it.redo() }

    /**
     * Once [started], edits before this one are done, and the session goes to Saving only when
     * the change was taken. The revision would not tell: taking a refused change back moves it too.
     */
    private suspend fun step(started: CompletableDeferred<Unit>, action: suspend (Session) -> EditOutcome): Boolean {
        val on = session ?: return false
        val work = saves.async {
            try {
                action(on)
                true
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                false
            }
        }
        val applied = saves.async {
            started.await()
            on.saveState.first { it == SaveState.Saving }
            true
        }
        return select {
            work.onAwait { it }
            applied.onAwait { it }
        }.also { applied.cancel() }
    }

    fun save() {
        val on = session ?: return
        saves.launch { on.save() }
    }

    fun upgrade() {
        asksUpgrade = false
        session?.allowUpgrade = true
        save()
    }

    // One-time-code links

    fun receiveLink(uri: String) {
        endLink()
        val new = try {
            CodeLink.read(uri)
        } catch (_: VaultException.Unsupported) {
            problem = Words(R.string.link_unsupported)
            return
        } catch (_: VaultException) {
            problem = Words(R.string.link_unreadable)
            return
        }
        link = new
        linkTimer = viewModelScope.launch {
            delay(LINK_LIFETIME_MS)
            endLink()
        }
        // An open form comes first; the question follows it.
        if (!isEditing) askForEntry()
    }

    fun askForEntry() {
        val on = session ?: return
        if (link != null && pages.none { it is CodeSetupPage }) push(CodeSetupPage(this, on))
    }

    fun endLink() {
        linkTimer?.cancel()
        link = null
        pages.filterIsInstance<CodeSetupPage>().forEach(::remove)
    }

    fun scan(onSetupLink: (String) -> Unit = ::receiveLink) {
        if (pages.none { it is ScanPage }) push(ScanPage(this, onSetupLink))
    }

    private companion object {
        const val LINK_LIFETIME_MS = 600_000L
        const val SAVED_SHOWN_MS = 4_000L
    }
}

