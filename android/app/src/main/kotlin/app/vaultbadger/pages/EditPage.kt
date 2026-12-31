package app.vaultbadger.pages

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import app.vaultbadger.AppModel
import app.vaultbadger.R
import app.vaultbadger.VaultPage
import app.vaultbadger.core.Session
import app.vaultbadger.core.now
import app.vaultbadger.ffi.Command
import app.vaultbadger.ffi.CustomIconInfo
import app.vaultbadger.ffi.EntryEdit
import app.vaultbadger.ffi.OneTimeCodeSettings
import app.vaultbadger.ffi.Vault
import app.vaultbadger.ffi.VaultException
import app.vaultbadger.ffi.oneTimeCodeLink
import app.vaultbadger.ffi.readOneTimeCode
import app.vaultbadger.ui.Generator
import app.vaultbadger.ui.Words
import app.vaultbadger.ui.fileName
import app.vaultbadger.ui.readFile
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/** The key and the options of a code as they are being changed. */
class CodeForm(val old: OneTimeCodeSettings) {
    var key by mutableStateOf(old.key)
    var changed by mutableStateOf(old)
    var period by mutableStateOf(old.period.toString())
}

/** The form for a new entry ([entryId] null) or an existing one. A lock keeps it apart ([canWait]); it is never written half done. */
class EditPage(app: AppModel, session: Session, val entryId: String?, private val groupId: String) : VaultPage(app, session) {
    private var original = EntryDraft()
    var draft by mutableStateOf<EntryDraft?>(null)
    var hasPasskey by mutableStateOf(false)
        private set
    /** The code the entry has, for changing it; null when it has none that can be shown. */
    private var storedCode: OneTimeCodeSettings? = null
    var customIcons by mutableStateOf<List<CustomIconInfo>>(emptyList())
        private set
    var working by mutableStateOf(false)
        private set
    var asksToLeave by mutableStateOf(false)

    // What is open over the form and holds a secret. Here, so that turning the phone keeps it.
    var generator by mutableStateOf<Generator?>(null)
    var codeForm by mutableStateOf<CodeForm?>(null)
    val typedCode = mutableStateOf("")

    val isDirty: Boolean get() = draft.let { it != null && it != original }

    /** The save has begun to change the vault, which goes on also when the database locks now. */
    @Volatile
    private var isTaken = false

    /** Text that a lock would cut off. */
    val isUnsaved: Boolean get() = isDirty && !isTaken

    /** The database can keep this edit when it locks. A form with a mistake in it is lost. */
    val canWait: Boolean get() = isUnsaved && draft?.isValid == true
    override val interceptsBack get() = isDirty || working

    override fun onBack() {
        if (!working) asksToLeave = true
    }

    init {
        session.unfinished = { if (canWait) waiting() else null }
        scope.launch {
            val start = read(::load) ?: return@launch app.remove(this@EditPage)
            original = start
            draft = start
        }
        scope.launch { snapshotFlow { draft }.collectLatest { app.core.sessions.userActive() } }
    }

    override fun close() {
        super.close()
        session.unfinished = null
        original = EntryDraft()
        draft = null
        storedCode = null
        generator = null
        codeForm = null
        typedCode.value = ""
    }

    private fun load(vault: Vault): EntryDraft {
        customIcons = vault.customIcons().filter { it.size > 0u }
        if (entryId == null) return EntryDraft(userName = vault.databaseSettings().defaultUserName)
        hasPasskey = vault.entry(entryId).hasPasskey
        storedCode = codeOf(vault, entryId)
        return read(vault, entryId)
    }

    /** Null as well for a code of a kind we do not make, or a broken one. */
    private fun codeOf(vault: Vault, id: String) = try {
        vault.oneTimeCodeSettings(id)
    } catch (_: VaultException.InvalidArgument) {
        null
    } catch (_: VaultException.Unsupported) {
        null
    }

    private fun read(vault: Vault, id: String): EntryDraft {
        val entry = vault.entry(id)
        val values = entry.fields.filter { !isPasskeyField(it.name) && !isCodeField(it.name) }.associate { field ->
            // An address is shown without the password inside it; the form needs all of it.
            val shown = field.value.takeUnless { field.name == URL || field.name.startsWith("KP2A_URL") }
            field.name to when {
                !field.hasValue -> ""
                else -> shown ?: vault.reveal(id, field.name).let { bytes -> bytes.decodeToString().also { bytes.fill(0) } }
            }
        }
        return EntryDraft(
            title = values[TITLE].orEmpty(),
            userName = values[USER_NAME].orEmpty(),
            password = values[PASSWORD].orEmpty(),
            url = values[URL].orEmpty(),
            notes = values[NOTES].orEmpty(),
            tags = entry.tags.filterNot(::isFavoriteTag).joinToString(", "),
            favoriteTags = entry.tags.filter(::isFavoriteTag),
            expiresAt = entry.expiresAt,
            iconId = entry.iconId?.toInt() ?: 0,
            customIconId = entry.customIconId,
            fields = entry.fields.filter { isCustomField(it.name) }.map { FieldDraft(it.name, values[it.name].orEmpty(), it.`protected`) },
            files = entry.attachments.map { FileDraft(it.name, it.size?.toLong()) },
            codeFields = entry.fields.filter { isCodeField(it.name) }.map { it.name },
        )
    }

    fun update(change: (EntryDraft) -> EntryDraft) {
        draft = draft?.let(change)
    }

    /** The key of the field that was just added, which gets the keyboard once. */
    var newField: Int? = null

    fun addField() = update {
        val field = FieldDraft("", "", isProtected = false, isProtectionChosen = false)
        newField = field.key
        it.copy(fields = it.fields + field)
    }

    fun setField(field: FieldDraft) = update { d -> d.copy(fields = d.fields.map { if (it.key == field.key) field else it }) }

    fun removeField(field: FieldDraft) = update { d -> d.copy(fields = d.fields.filter { it.key != field.key }) }

    /** Fields named like a secret are protected without being asked. */
    fun nameField(field: FieldDraft, name: String) {
        setField(field.copy(name = name))
        if (field.isProtectionChosen || name.isBlank()) return
        scope.launch {
            val secret = read { it.shouldProtect(entryId ?: groupId, name) } ?: return@launch
            draft?.fields?.firstOrNull { it.key == field.key && it.name == name && !it.isProtectionChosen }
                ?.let { setField(it.copy(isProtected = secret)) }
        }
    }

    fun addFile(context: Context, uri: Uri) {
        scope.launch {
            val name = fileName(context, uri).ifEmpty { "file" }
            val data = readFile(context, uri, MAX_FILE)
            when {
                data == null -> app.problem = Words(R.string.file_not_added)
                draft?.files?.any { it.name == name } == true -> app.problem = Words(R.string.file_exists)
                else -> update { it.copy(files = it.files + FileDraft(name, data.size.toLong(), data)) }
            }
        }
    }

    /** Takes an `otpauth` link or the bare setup key many sites show as text. */
    fun addCode(text: String) = storeCode {
        val code = readOneTimeCode(text)
        // Another app shows this name for the code.
        if (code.issuer == null && code.account == null) code.copy(account = draft?.title.orEmpty().ifEmpty { "VaultBadger" }) else code
    }

    /** The one-time code as the form has it, or null when there is none to show. */
    fun code(): OneTimeCodeSettings? {
        val draft = draft ?: return null
        return draft.codeLink?.let(::readOneTimeCode) ?: storedCode.takeIf { draft.codeFields.isNotEmpty() }
    }

    /** Stores [code] with a key as typed; the key it came with stays valid however short. */
    fun changeCode(code: OneTimeCodeSettings, key: String) {
        if (key == code.key && code == code()) return
        storeCode { if (key == code.key) code else code.copy(key = readOneTimeCode(key).key) }
    }

    private fun storeCode(code: () -> OneTimeCodeSettings) {
        try {
            val link = oneTimeCodeLink(code())
            update { it.copy(codeLink = link) }
        } catch (_: VaultException.Unsupported) {
            app.problem = Words(R.string.link_unsupported)
        } catch (_: VaultException) {
            app.problem = Words(R.string.code_unreadable)
        }
    }

    fun removeCode() = update { it.copy(codeLink = null, codeFields = emptyList()) }

    private fun changes(new: EntryDraft): List<EntryEdit> =
        // A new entry starts empty; the user name filled in for it is a change too.
        new.changes(if (entryId == null) EntryDraft() else original)

    private fun waiting(): ((Vault) -> List<Command>)? {
        val changes = changes(draft ?: return null)
        return { vault ->
            // The save came first after all.
            if (isTaken) throw CancellationException()
            listOf(Command.EditEntry(entryId ?: vault.apply(Command.AddEntry(groupId), now()).createdId!!, changes))
        }
    }

    private class ChangedElsewhere : Exception()

    fun save() {
        val new = draft ?: return
        if (!isDirty) return app.remove(this)
        if (!new.isValid || working) return
        working = true
        val changes = changes(new)
        var created: String? = null
        var isStale = false
        scope.launch {
            val done = app.change { vault ->
                isTaken = true
                val id = entryId ?: vault.apply(Command.AddEntry(groupId), now()).createdId!!.also { created = it }
                if (entryId != null) {
                    // A merge may have changed the entry since the form opened. Never write over that unseen.
                    val current = read(vault, entryId)
                    isStale = new.touched(original).any { current.value(it) != original.value(it) } ||
                        (new.changesCode(original) && codeOf(vault, entryId) != storedCode)
                    if (isStale) throw ChangedElsewhere()
                }
                if (changes.isEmpty()) emptyList() else listOf(Command.EditEntry(id, changes))
            }
            working = false
            // The app may have left while the save waited for its turn. That copy is no unfinished edit now.
            if (done) session.dropAside()
            isTaken = false
            if (done) {
                app.remove(this@EditPage)
                created?.let { app.push(EntryPage(app, session, it)) }
                app.askForEntry()
            } else {
                app.problem = Words(if (isStale) R.string.entry_changed else R.string.change_refused)
            }
        }
    }

    fun discard() {
        app.remove(this)
        app.askForEntry()
    }

    @Composable
    override fun Content() = EditScreen(this)

    private companion object {
        /** A phone copies an attachment several times in memory while it saves. */
        const val MAX_FILE = 32 * 1024 * 1024
    }
}
