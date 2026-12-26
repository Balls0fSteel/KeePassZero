package app.keepasszero.pages

import androidx.compose.foundation.clickable
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import app.keepasszero.AppModel
import app.keepasszero.Page
import app.keepasszero.R
import app.keepasszero.core.Backup
import app.keepasszero.core.DatabaseRef
import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import app.keepasszero.ui.Hint
import app.keepasszero.ui.Line
import app.keepasszero.ui.NothingHere
import app.keepasszero.ui.PageFrame
import app.keepasszero.ui.Words
import app.keepasszero.ui.dateTime
import app.keepasszero.ui.panel
import app.keepasszero.ui.rememberNewFile
import app.keepasszero.ui.size
import app.keepasszero.ui.words
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.launch

/** Encrypted earlier versions of one file; no password is needed to save a copy of one. */
class BackupsPage(app: AppModel, private val database: DatabaseRef) : Page(app) {
    private var backups by mutableStateOf<List<Backup>?>(null)
    private var chosen: Backup? = null

    init {
        scope.launch { backups = app.core.backups.list(database.id) }
    }

    @Composable
    override fun Content() {
        val save = rememberNewFile(app) { uri ->
            val backup = chosen ?: return@rememberNewFile
            chosen = null
            scope.launch {
                try {
                    app.core.backups.export(database.id, backup, uri)
                    app.note = Words(R.string.file_saved)
                } catch (e: StorageException) {
                    app.problem = if (e.reason == Failure.CONFLICT) Words(R.string.file_not_empty) else e.reason.words()
                }
            }
        }
        PageFrame(stringResource(R.string.backups), app::back) { inner ->
            LazyColumn(contentPadding = inner) {
                item { Hint(stringResource(R.string.backups_hint)) }
                panel(backups.orEmpty(), { it.id }) { backup ->
                    val bytes = size(backup.size)
                    Line(
                        dateTime(backup.time / 1000),
                        Modifier.clickable(onClickLabel = stringResource(R.string.save_as)) {
                            chosen = backup
                            save(fileName(backup))
                        }.testTag("backup"),
                        if (backup.unsaved) stringResource(R.string.backup_unsaved, bytes) else bytes,
                        icon = if (backup.unsaved) R.drawable.ic_warning else R.drawable.ic_history,
                    )
                }
                if (backups?.isEmpty() == true) item { NothingHere(R.drawable.ic_history, stringResource(R.string.no_backups)) }
            }
        }
    }

    private fun fileName(backup: Backup): String {
        val day = SimpleDateFormat("yyyy-MM-dd HHmm", Locale.ROOT).format(Date(backup.time))
        return database.name.removeSuffix(".kdbx") + " " + day + ".kdbx"
    }
}
