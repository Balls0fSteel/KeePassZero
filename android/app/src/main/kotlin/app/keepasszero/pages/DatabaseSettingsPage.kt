package app.keepasszero.pages

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.VaultPage
import app.keepasszero.core.Session
import app.keepasszero.ffi.CipherKind
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.DatabaseSettings
import app.keepasszero.ffi.KdfFamily
import app.keepasszero.ffi.KdfSettings
import app.keepasszero.ffi.VaultInfo
import app.keepasszero.ffi.kdfSettingsWeakness
import app.keepasszero.ui.ChoiceLine
import app.keepasszero.ui.ConfirmDialog
import app.keepasszero.ui.FormFrame
import app.keepasszero.ui.Hint
import app.keepasszero.ui.Line
import app.keepasszero.ui.Section
import app.keepasszero.ui.SwitchLine
import app.keepasszero.ui.Warning
import app.keepasszero.ui.Words
import app.keepasszero.ui.words
import kotlinx.coroutines.launch

/** Numbers are kept as typed until they are applied. */
data class KdfForm(val family: KdfFamily, val memoryMiB: String, val iterations: String, val lanes: String, val rounds: String) {
    /** Null while a number is missing or outside what a phone can do. */
    fun settings(): KdfSettings? {
        val memory = memoryMiB.toLongOrNull()?.takeIf { it in 1..MAX_MEMORY_MIB }?.let { (it * MIB).toULong() }
        val passes = iterations.toLongOrNull()?.takeIf { it in 1..100 }?.toULong()
        val threads = lanes.toIntOrNull()?.takeIf { it in 1..64 }?.toUInt()
        return when (family) {
            KdfFamily.AES_KDF -> rounds.toLongOrNull()?.takeIf { it in 1..1_000_000_000 }?.let { KdfSettings.AesKdf(it.toULong()) }
            KdfFamily.ARGON2D -> KdfSettings.Argon2d(memory ?: return null, passes ?: return null, threads ?: return null)
            KdfFamily.ARGON2ID -> KdfSettings.Argon2id(memory ?: return null, passes ?: return null, threads ?: return null)
        }
    }

    companion object {
        private const val MIB = 1024L * 1024
        const val MAX_MEMORY_MIB = 1024L

        fun of(kdf: KdfSettings) = when (kdf) {
            is KdfSettings.Argon2id -> KdfForm(KdfFamily.ARGON2ID, mib(kdf.memory), kdf.iterations.toString(), kdf.parallelism.toString(), "600000")
            is KdfSettings.Argon2d -> KdfForm(KdfFamily.ARGON2D, mib(kdf.memory), kdf.iterations.toString(), kdf.parallelism.toString(), "600000")
            is KdfSettings.AesKdf -> KdfForm(KdfFamily.AES_KDF, "64", "2", "2", kdf.rounds.toString())
        }

        private fun mib(bytes: ULong) = (bytes.toLong() / MIB).coerceAtLeast(1).toString()
    }
}

class DatabaseSettingsPage(app: AppModel, session: Session) : VaultPage(app, session) {
    private var before: DatabaseSettings? = null
    private var info: VaultInfo? = null
    private var form by mutableStateOf<DatabaseSettings?>(null)
    private var kdf by mutableStateOf<KdfForm?>(null)
    private var firstKdf: KdfForm? = null
    private var cipher by mutableStateOf(CipherKind.AES256)
    private var historyItems by mutableStateOf("")
    private var historyMiB by mutableStateOf("")
    private var working by mutableStateOf(false)
    private var asksToLeave by mutableStateOf(false)

    init {
        scope.launch {
            val (settings, facts) = read { it.databaseSettings() to it.info() } ?: return@launch app.remove(this@DatabaseSettingsPage)
            before = settings
            info = facts
            firstKdf = KdfForm.of(facts.kdf)
            kdf = firstKdf
            cipher = facts.cipher
            historyItems = if (settings.historyMaxItems < 0) "" else settings.historyMaxItems.toString()
            historyMiB = if (settings.historyMaxSize < 0) "" else (settings.historyMaxSize / MIB).toString()
            form = settings
        }
    }

    override fun close() {
        super.close()
        form = null
        before = null
        info = null
    }

    /** The form with its two number fields; an untouched size keeps its exact bytes. */
    private fun wanted(): DatabaseSettings? {
        val now = form ?: return null
        val old = before ?: return null
        val items = if (historyItems.isEmpty()) -1 else historyItems.toIntOrNull()?.takeIf { it in 0..1000 } ?: return null
        val size = when {
            historyMiB.isEmpty() -> -1
            old.historyMaxSize >= 0 && historyMiB == (old.historyMaxSize / MIB).toString() -> old.historyMaxSize
            else -> (historyMiB.toLongOrNull()?.takeIf { it in 0..1024 } ?: return null) * MIB
        }
        return now.copy(historyMaxItems = items, historyMaxSize = size)
    }

    private val isKdfChanged get() = kdf != firstKdf
    private val isDirty get() = form != null && (wanted() != before || isKdfChanged || cipher != info?.cipher)
    override val interceptsBack get() = isDirty

    override fun onBack() {
        asksToLeave = true
    }

    private fun save() {
        val new = wanted() ?: return
        val newKdf = if (isKdfChanged) kdf?.settings() ?: return else null
        val newCipher = cipher.takeIf { it != info?.cipher }
        working = true
        scope.launch {
            // The core keeps changes that cannot be undone in an edit of their own.
            val done = (new == before || app.change { listOf(Command.SetDatabaseSettings(new)) }) &&
                (newKdf == null && newCipher == null || app.change {
                    listOfNotNull(newKdf?.let(Command::SetKdf), newCipher?.let(Command::SetCipher))
                })
            working = false
            if (done) app.remove(this@DatabaseSettingsPage) else app.problem = Words(R.string.change_refused)
        }
    }

    @Composable
    override fun Content() = FormFrame(
        stringResource(R.string.database_settings), app::back, scroll = scroll,
        actions = {
            val canSave = isDirty && wanted() != null && (!isKdfChanged || kdf?.settings() != null)
            if (working) CircularProgressIndicator(Modifier.padding(12.dp))
            else Button(::save, Modifier.padding(end = 8.dp), canSave) { Text(stringResource(R.string.save)) }
        },
    ) {
        val settings = form ?: return@FormFrame
        Column(Modifier.padding(horizontal = 16.dp)) {
            TextLine(settings.name, R.string.name) { form = settings.copy(name = it) }
            TextLine(settings.description, R.string.description) { form = settings.copy(description = it) }
            TextLine(settings.defaultUserName, R.string.default_user_name) { form = settings.copy(defaultUserName = it) }
        }
        Section(stringResource(R.string.bin_and_history))
        SwitchLine(stringResource(R.string.use_recycle_bin), settings.recycleBinEnabled, stringResource(R.string.use_recycle_bin_hint)) {
            form = settings.copy(recycleBinEnabled = it)
        }
        Column(Modifier.padding(horizontal = 16.dp)) {
            NumberLine(historyItems, R.string.history_items) { historyItems = it }
            NumberLine(historyMiB, R.string.history_size) { historyMiB = it }
        }
        Hint(stringResource(R.string.no_limit_hint))
        Section(stringResource(R.string.protection))
        Line(
            stringResource(R.string.change_key), Modifier.clickable { app.push(ChangeKeyPage(app, session)) },
            stringResource(R.string.change_key_hint), icon = R.drawable.ic_key,
        )
        KdfPart()
        ChoiceLine(
            stringResource(R.string.cipher),
            listOf(CipherKind.AES256 to "AES-256", CipherKind.CHA_CHA20 to "ChaCha20", CipherKind.TWOFISH to "Twofish"), cipher,
        ) { cipher = it }
        info?.let {
            Hint(pluralStringResource(R.plurals.format_line, it.entryCount.toInt(), "KDBX ${it.versionMajor}.${it.versionMinor}", it.entryCount.toInt()))
        }
        if (asksToLeave) ConfirmDialog(
            stringResource(R.string.discard_title), stringResource(R.string.discard_text), stringResource(R.string.discard),
            { asksToLeave = false }, dismiss = stringResource(R.string.keep_editing), dangerous = true,
        ) { app.remove(this@DatabaseSettingsPage) }
    }

    @Composable
    private fun KdfPart() {
        val now = kdf ?: return
        ChoiceLine(
            stringResource(R.string.kdf),
            listOf(
                KdfFamily.ARGON2ID to stringResource(R.string.kdf_argon2id), KdfFamily.ARGON2D to "Argon2d", KdfFamily.AES_KDF to "AES-KDF",
            ),
            now.family,
        ) { kdf = now.copy(family = it) }
        Column(Modifier.padding(horizontal = 16.dp)) {
            if (now.family == KdfFamily.AES_KDF) NumberLine(now.rounds, R.string.kdf_rounds) { kdf = now.copy(rounds = it) }
            else {
                NumberLine(now.memoryMiB, R.string.kdf_memory) { kdf = now.copy(memoryMiB = it) }
                NumberLine(now.iterations, R.string.kdf_iterations) { kdf = now.copy(iterations = it) }
                NumberLine(now.lanes, R.string.kdf_lanes) { kdf = now.copy(lanes = it) }
            }
        }
        Hint(stringResource(R.string.kdf_hint))
        // An untouched setting is judged as the file has it.
        val settings = if (isKdfChanged) now.settings() else info?.kdf
        if (settings == null) Warning(stringResource(R.string.kdf_out_of_range))
        else kdfSettingsWeakness(settings)?.let { Warning(stringResource(it.words())) }
    }

    @Composable
    private fun TextLine(value: String, label: Int, onChange: (String) -> Unit) = OutlinedTextField(
        value, onChange, Modifier.fillMaxWidth().padding(vertical = 4.dp), enabled = !working,
        label = { Text(stringResource(label)) }, singleLine = true,
    )

    @Composable
    private fun NumberLine(value: String, label: Int, onChange: (String) -> Unit) = OutlinedTextField(
        value, { onChange(it.filter(Char::isDigit).take(10)) }, Modifier.fillMaxWidth().padding(vertical = 4.dp),
        enabled = !working, label = { Text(stringResource(label)) }, singleLine = true,
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
    )

    private companion object {
        const val MIB = 1024L * 1024
    }
}
