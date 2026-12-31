package app.vaultbadger.pages

import android.content.Context
import android.net.Uri
import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.vaultbadger.AppModel
import app.vaultbadger.Page
import app.vaultbadger.R
import app.vaultbadger.VaultPage
import app.vaultbadger.core.Failure
import app.vaultbadger.core.SaveState
import app.vaultbadger.core.Session
import app.vaultbadger.ffi.VaultInfo
import app.vaultbadger.ui.ConfirmDialog
import app.vaultbadger.ui.FormFrame
import app.vaultbadger.ui.Line
import app.vaultbadger.ui.Onward
import app.vaultbadger.ui.Panel
import app.vaultbadger.ui.SaveLine
import app.vaultbadger.ui.place
import app.vaultbadger.ui.rememberNewFile
import app.vaultbadger.ui.rememberOpenFile
import app.vaultbadger.ui.size
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

private const val EXPORT_NAME = "VaultBadger export.csv"

/** Everything that concerns the open database as a whole. Results show on [list], the page it came from. */
class DatabasePage(app: AppModel, session: Session, private val list: BrowsePage) : VaultPage(app, session) {
    private enum class Asking { MERGE, EXPORT }

    private var asking by mutableStateOf<Asking?>(null)
    private var info by mutableStateOf<VaultInfo?>(null)

    init {
        scope.launch { session.revision.collectLatest { info = read { it.info() } } }
    }

    private fun importFrom(context: Context, from: Uri) = app.pushFrom(list, ImportPage(app, session, context, from))

    @Composable
    override fun Content() {
        val context = LocalContext.current
        // Every file: providers name neither a 1Password export nor many CSV files rightly.
        val pickImport = rememberOpenFile(app) { importFrom(context.applicationContext, it) }
        val pickExport = rememberNewFile(app) {
            app.backTo(list)
            list.export(context.applicationContext, it)
        }
        val pickMerge = rememberOpenFile(app) {
            app.backTo(list)
            list.merge(it)
        }
        val writable = remember { !app.core.recents.isLent(session.database) }
        val state by session.saveState.collectAsStateWithLifecycle()
        // What is shown is not what the file holds; that comes first.
        val recovering = (state as? SaveState.Pending)?.reason.let { it == Failure.DAMAGED || it == Failure.CONFLICT }
        FormFrame(stringResource(R.string.database), app::back, scroll = scroll, bottom = { SaveLine(app) }) {
            Head()
            Panel {
                row { Go(R.string.database_settings, R.string.database_settings_hint, R.drawable.ic_settings) { DatabaseSettingsPage(app, session) } }
                row { Go(R.string.change_key, R.string.change_key_hint, R.drawable.ic_key) { ChangeKeyPage(app, session) } }
                if (app.core.quickUnlock.isAvailable()) row { QuickUnlockSwitch(app, session, scope, R.drawable.ic_fingerprint) }
            }
            Panel(title = stringResource(R.string.copies)) {
                row { Go(R.string.backups, R.string.backups_line, R.drawable.ic_history) { BackupsPage(app, session.database) } }
                row {
                    Do(R.string.merge_file, R.string.merge_line, R.drawable.ic_merge, writable && !list.refreshing && !recovering) { asking = Asking.MERGE }
                }
            }
            Panel(title = stringResource(R.string.other_apps)) {
                row { Do(R.string.import_file, R.string.import_line, R.drawable.ic_archive, writable, pickImport) }
                row { Do(R.string.export_csv, R.string.export_line, R.drawable.ic_open) { asking = Asking.EXPORT } }
            }
        }
        val done = { asking = null }
        when (asking) {
            null -> Unit
            Asking.MERGE -> ConfirmDialog(
                stringResource(R.string.merge_title), stringResource(R.string.merge_text), stringResource(R.string.merge_choose), done,
                onConfirm = pickMerge,
            )
            Asking.EXPORT -> ConfirmDialog(
                stringResource(R.string.export_title), stringResource(R.string.export_text),
                stringResource(R.string.export_confirm), done, dangerous = true,
            ) { pickExport(EXPORT_NAME) }
        }
    }

    @Composable
    private fun Head() = Row(
        Modifier.padding(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 20.dp), verticalAlignment = Alignment.CenterVertically,
    ) {
        Image(painterResource(R.drawable.ic_badger), null, Modifier.size(56.dp))
        Spacer(Modifier.width(16.dp))
        Column {
            Text(session.database.title, Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
            val facts = info?.let {
                pluralStringResource(R.plurals.format_line, it.entryCount.toInt(), "KDBX ${it.versionMajor}.${it.versionMinor}", it.entryCount.toInt())
            }
            Text(
                listOfNotNull(session.database.place(), facts).joinToString(" \u00b7 "),
                color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium,
            )
        }
    }

    @Composable
    private fun Go(title: Int, hint: Int, icon: Int, page: () -> Page) = Line(
        stringResource(title), Modifier.clickable { app.push(page()) }, stringResource(hint), icon, trailing = { Onward() },
    )

    @Composable
    private fun Do(title: Int, hint: Int, icon: Int, enabled: Boolean = true, action: () -> Unit) = Line(
        stringResource(title), Modifier.clickable(enabled, onClick = action).alpha(if (enabled) 1f else 0.4f), stringResource(hint), icon,
    )
}
