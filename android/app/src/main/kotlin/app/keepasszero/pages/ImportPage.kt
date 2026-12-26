package app.keepasszero.pages

import android.content.Context
import android.net.Uri
import androidx.annotation.PluralsRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.VaultPage
import app.keepasszero.core.Session
import app.keepasszero.core.now
import app.keepasszero.ffi.ImportException
import app.keepasszero.ffi.ImportFile
import app.keepasszero.ffi.ImportSummary
import app.keepasszero.ui.FileRead
import app.keepasszero.ui.Hint
import app.keepasszero.ui.IconAction
import app.keepasszero.ui.Line
import app.keepasszero.ui.PageFrame
import app.keepasszero.ui.Panel
import app.keepasszero.ui.SaveLine
import app.keepasszero.ui.Warning
import app.keepasszero.ui.Words
import app.keepasszero.ui.readBounded
import app.keepasszero.ui.words
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What the chosen file holds, before anything changes, and then the import. */
class ImportPage(app: AppModel, session: Session, context: Context, uri: Uri) : VaultPage(app, session) {
    private var summary by mutableStateOf<ImportSummary?>(null)
    private var working by mutableStateOf(false)

    /** How many entries came in, once they have. */
    private var imported by mutableStateOf<Int?>(null)

    // The file's passwords. The page may close while the file is still being read.
    private val gate = Any()
    private var file: ImportFile? = null
    private var isClosed = false

    init {
        scope.launch {
            val problem = open(context, uri)
            if (problem != null) {
                app.problem = problem
                return@launch app.remove(this@ImportPage)
            }
            // Counted again when another copy of the database is merged in meanwhile.
            session.revision.collectLatest {
                val from = file
                if (from != null && !working) summary = count(from) ?: return@collectLatest app.remove(this@ImportPage)
            }
        }
    }

    /**
     * Null when the file is ready. Its bytes are only ever in memory, and wiped also when the
     * page closes meanwhile, so this is never cut off.
     */
    private suspend fun open(context: Context, uri: Uri): Words? = withContext(NonCancellable + Dispatchers.Default) {
        val bytes = when (val read = readBounded(context, uri, MAX_IMPORT)) {
            is FileRead.Bytes -> read.bytes
            FileRead.TooLarge -> return@withContext Words(R.string.import_too_large)
            FileRead.Failed -> return@withContext Words(R.string.import_unreadable)
        }
        try {
            keep(ImportFile.read(bytes))
            null
        } catch (e: ImportException) {
            e.words()
        } catch (_: OutOfMemoryError) {
            Words(R.string.import_too_large)
        } finally {
            bytes.fill(0)
        }
    }

    private fun keep(new: ImportFile) = synchronized(gate) { if (isClosed) new.destroy() else file = new }

    private fun drop() = synchronized(gate) {
        file?.destroy()
        file = null
    }

    override fun close() {
        super.close()
        synchronized(gate) { isClosed = true }
        drop()
        summary = null
    }

    private suspend fun count(from: ImportFile): ImportSummary? = read {
        try {
            it.importSummary(from, now())
        } catch (_: IllegalStateException) {
            // The page was closed, and the file with it.
            null
        }
    }

    /** An import that has begun is not left half way. */
    override val interceptsBack get() = working

    private fun start(group: String) {
        val from = file ?: return
        working = true
        scope.launch {
            var count = 0
            val done = app.change { vault ->
                val now = now()
                val sum = vault.importSummary(from, now)
                count = (sum.entries - sum.alreadyHere).toInt()
                vault.importEntries(from, null, group, skipExisting = true, now)
                emptyList()
            }
            working = false
            if (done) {
                drop()
                imported = count
            } else {
                app.problem = Words(R.string.change_refused)
            }
        }
    }

    @Composable
    override fun Content() {
        val summary = summary
        val imported = imported
        PageFrame(
            stringResource(R.string.import_title), app::back,
            actions = { IconAction(R.drawable.ic_lock, stringResource(R.string.lock), onClick = app::lock) },
            backIcon = R.drawable.ic_close, backLabel = stringResource(if (imported == null) R.string.cancel else R.string.back),
            bottom = {
                // Opaque: the page scrolls behind it.
                if (imported != null) SaveLine(app)
                else if (summary != null) Surface {
                    val group = stringResource(R.string.import_group)
                    Button(
                        { start(group) }, Modifier.navigationBarsPadding().fillMaxWidth().padding(16.dp).heightIn(min = 52.dp).testTag("import"),
                        !working && summary.entries > summary.alreadyHere,
                    ) {
                        if (working) CircularProgressIndicator(Modifier.size(24.dp)) else Text(stringResource(R.string.import_title))
                    }
                }
            },
        ) { inner ->
            if (imported == null && summary == null) Working(stringResource(R.string.import_reading), Modifier.padding(inner))
            else Column(Modifier.padding(inner).fillMaxWidth().verticalScroll(scroll).padding(bottom = 32.dp).testTag("import_page")) {
                if (imported != null) Done(imported) else if (summary != null) Summary(summary)
            }
        }
    }

    @Composable
    private fun Done(count: Int) {
        Panel(modifier = Modifier.padding(top = 8.dp, bottom = 8.dp)) { row { Line(counted(R.plurals.import_done, count.toUInt()), icon = R.drawable.ic_done) } }
        Warning(stringResource(R.string.import_delete_file))
        Button(app::back, Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 52.dp)) { Text(stringResource(R.string.done)) }
    }

    @Composable
    private fun Summary(sum: ImportSummary) {
        val allHere = sum.alreadyHere >= sum.entries
        Panel(modifier = Modifier.padding(top = 8.dp)) {
            row { Line(counted(R.plurals.import_entries, sum.entries), subtitle = stringResource(sum.format.words()), icon = R.drawable.ic_archive) }
            if (sum.alreadyHere > 0u && !allHere) row { Line(counted(R.plurals.import_here, sum.alreadyHere), icon = R.drawable.ic_done) }
            if (sum.codes > 0u) row { Line(counted(R.plurals.import_codes, sum.codes), icon = R.drawable.ic_clock) }
        }
        val leftOut = listOf(
            Triple(R.plurals.import_passkeys, sum.leftOutPasskeys, R.drawable.ic_passkey),
            Triple(R.plurals.import_files, sum.leftOutFiles, R.drawable.ic_attach),
            Triple(R.plurals.import_old_passwords, sum.leftOutOldPasswords, R.drawable.ic_history),
        ).filter { it.second > 0u }
        Panel(title = stringResource(R.string.import_left_out)) {
            leftOut.forEach { (text, count, icon) -> row { Line(counted(text, count), icon = icon) } }
        }
        Hint(stringResource(if (allHere) R.string.import_all_here else R.string.import_where), Modifier.padding(top = 16.dp))
    }

    @Composable
    private fun counted(@PluralsRes text: Int, count: UInt) = pluralStringResource(text, count.toInt(), count.toInt())

    private companion object {
        /** As much as the core reads. */
        const val MAX_IMPORT = 64 shl 20
    }
}
