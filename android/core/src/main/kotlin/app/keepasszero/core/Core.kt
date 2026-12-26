package app.keepasszero.core

import android.annotation.SuppressLint
import android.app.Application
import android.content.Context
import app.keepasszero.ffi.hardenProcess
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/** The one instance of everything. `Core.start(context)` in `Application.onCreate`. */
@SuppressLint("StaticFieldLeak") // Only the application context is kept, for the app's life.
object Core : CoreServices {
    @Volatile
    private var parts: Parts? = null

    fun start(context: Context, clouds: List<Cloud> = emptyList()): CoreServices {
        synchronized(this) {
            if (parts == null) parts = Parts(context.applicationContext as Application, clouds)
        }
        return this
    }

    private fun started() = checkNotNull(parts) { "Core.start was not called" }

    override val settings: SettingsStore get() = started().settings
    override val recents: Recents get() = started().recents
    override val sessions: Sessions get() = started().sessions
    override val quickUnlock: QuickUnlock get() = started().quickUnlock
    override val backups: Backups get() = started().copies
    override val clipboard: SecretClipboard get() = started().clipboard
    override val clouds: List<Cloud> get() = started().clouds

    internal fun lockIfDue() = started().watch.enforce()
    internal fun clearClipboard() = started().clipboard.clearUnlessForeign()
}

private class Parts(app: Application, val clouds: List<Cloud>) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val folder: File = app.noBackupFilesDir
    val settings = PrefsSettings(app)
    private val documents = Documents(app, scope, clouds)
    val copies = CopyStore(File(folder, "copies")) { settings.current.value.backupCount }
    val recents = RecentDatabases(app, File(folder, "recents.json"), documents, settings)
    val quickUnlock = KeystoreQuickUnlock(app, settings)
    private val costs = CostApprovals(app, settings)
    val clipboard = SystemClipboard(app, settings)
    val watch = LockWatch(app, settings)
    val sessions = SessionManager(documents, copies, recents, quickUnlock, costs, scope, watch) { clipboard.clearIfOurs() }

    init {
        // No core dumps with an open database in them.
        hardenProcess()
        copies.exporter = documents::writeNew
        recents.onForget = ::forget
        recents.hasUnsaved = { copies.unsaved(it.id).isNotEmpty() }
        settings.onChange = { old, new ->
            if (old.rememberDatabases && !new.rememberDatabases) {
                quickUnlock.disableAll()
                costs.forgetAll()
                recents.forgetAll((sessions.state.value as? SessionState.Open)?.session?.database)
            }
            watch.enforce()
        }
        recents.releaseUnlisted()
        if (!settings.current.value.rememberDatabases) scope.launch {
            clouds.forEach { it.forgetFiles() }
        }
        watch.install(app)
    }

    private suspend fun forget(database: DatabaseRef) {
        if ((sessions.state.value as? SessionState.Open)?.session?.database?.id == database.id) sessions.lock()
        quickUnlock.disable(database.id)
        costs.forget(database.id)
        sessions.withFile(database.id) {
            copies.removeCheckpoint(database.id)
            copies.dropDraft(database.id)
            val waiting = copies.unsaved(database.id)
            if (waiting.isEmpty()) return@withFile
            // Without the key only identical bytes prove that nothing would be lost.
            val file = try {
                sha256(documents.read(database.uri))
            } catch (_: StorageException) {
                return@withFile
            }
            waiting.filter { sha256(it.bytes()) == file }.forEach { copies.remove(database.id, it) }
        }
    }
}
