package app.keepasszero.pages

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.VaultPage
import app.keepasszero.core.Session
import app.keepasszero.core.now
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntryDetail
import app.keepasszero.ffi.GroupInfo
import app.keepasszero.ffi.OtpCode
import app.keepasszero.ffi.Vault
import app.keepasszero.ui.Words
import app.keepasszero.ui.writeFile
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

class EntryPage(app: AppModel, session: Session, val id: String) : VaultPage(app, session) {
    class Loaded(
        val entry: EntryDetail,
        val passkeySite: String,
        val passkeyUser: String,
        val groups: List<GroupInfo>,
        /** Deleting removes the entry for good. */
        val deletesForever: Boolean,
    )

    var loaded by mutableStateOf<Loaded?>(null)
        private set

    /** Concealed fields on show, by name. */
    val shown = mutableStateMapOf<String, String>()
    var code by mutableStateOf<OtpCode?>(null)
        private set

    /** The field whose value was just copied: its row says so for a moment. */
    var copied by mutableStateOf<String?>(null)
        private set
    private var copiedTimer: Job? = null

    /** The attachment the user is choosing a place for. */
    var exporting: String? = null

    init {
        scope.launch {
            session.revision.collectLatest {
                val new = read(::load) ?: return@collectLatest app.remove(this@EntryPage)
                conceal()
                loaded = new
            }
        }
    }

    override fun close() {
        super.close()
        conceal()
        loaded = null
    }

    private fun load(vault: Vault): Loaded {
        val entry = vault.entry(id)
        fun plain(name: String) =
            if (!entry.hasPasskey || entry.fields.none { it.name == name }) "" else vault.reveal(id, name).decodeToString()
        return Loaded(
            entry, plain(PASSKEY_SITE), plain(PASSKEY_USER), vault.groups(),
            entry.inRecycleBin || !vault.databaseSettings().recycleBinEnabled,
        )
    }

    /** Hides every value and the code (page left, app left, lock). */
    fun conceal() {
        shown.clear()
        code = null
    }

    /** References resolved, as in a copy; the edit page has the stored text. */
    fun reveal(field: String) {
        if (shown.remove(field) != null) return
        scope.launch {
            read { it.resolve(id, field) }?.let {
                shown[field] = it.decodeToString()
                it.fill(0)
            }
        }
    }

    /** References resolved. */
    fun copy(field: String, label: String) = copy(field, label) { it.resolve(id, field) }

    fun copyCode(label: String) = copy(CODE, label) { vault -> vault.totp(id, now())?.code?.encodeToByteArray() ?: ByteArray(0) }

    private fun copy(field: String, label: String, value: (Vault) -> ByteArray) {
        scope.launch {
            val bytes = read(value) ?: return@launch
            app.copy(bytes, label, says = false)
            copied = field
            copiedTimer?.cancel()
            copiedTimer = launch {
                delay(COPIED_SHOWN_MS)
                copied = null
            }
        }
    }

    /** Keeps the code and its countdown current for as long as this page is in front. */
    suspend fun runClock() {
        try {
            while (true) {
                code = read { it.totp(id, now()) }
                delay(1000 - System.currentTimeMillis() % 1000)
            }
        } finally {
            code = null
        }
    }

    fun export(context: Context, to: Uri) {
        val name = exporting ?: return
        exporting = null
        scope.launch {
            val bytes = read { it.attachment(id, name) }
            val written = bytes != null && writeFile(context, to, bytes)
            bytes?.fill(0)
            if (written) app.note = Words(R.string.file_saved) else app.problem = Words(R.string.file_not_saved)
        }
    }

    fun edit() {
        loaded?.let { app.push(EditPage(app, session, id, it.entry.groupId)) }
    }

    fun move(to: String) = run { listOf(Command.MoveEntry(id, to)) }

    fun setFavorite(on: Boolean) = run { vault -> listOf(Command.EditEntry(id, listOf(favoriteEdit(vault.entry(id).tags, on)))) }

    fun duplicate() {
        var copy: String? = null
        scope.launch {
            val done = app.change { vault ->
                copy = vault.apply(Command.DuplicateEntry(id), now()).createdId
                emptyList()
            }
            if (!done) app.problem = Words(R.string.change_refused)
            else copy?.let {
                app.remove(this@EntryPage)
                app.push(EntryPage(app, session, it))
            }
        }
    }

    fun delete() {
        scope.launch {
            val forever = loaded?.deletesForever == true
            if (!app.change { listOf(Command.DeleteEntry(id)) }) {
                app.problem = Words(R.string.change_refused)
            } else {
                if (!forever) app.note = Words(R.string.moved_to_bin)
                app.remove(this@EntryPage)
            }
        }
    }

    private fun run(build: (Vault) -> List<Command>) {
        scope.launch { if (!app.change(build)) app.problem = Words(R.string.change_refused) }
    }

    @Composable
    override fun Content() = EntryScreen(this)

    companion object {
        /** Stands for the one-time code in [copied]. */
        const val CODE = "code"
        private const val COPIED_SHOWN_MS = 4_000L
    }
}
