package app.vaultbadger.pages

import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.vaultbadger.AppModel
import app.vaultbadger.FileWindow
import app.vaultbadger.Page
import app.vaultbadger.R
import app.vaultbadger.core.DatabaseRef
import app.vaultbadger.ui.ButtonLabel
import app.vaultbadger.ui.ConfirmDialog
import app.vaultbadger.ui.IconAction
import app.vaultbadger.ui.Line
import app.vaultbadger.ui.LinkBanner
import app.vaultbadger.ui.MenuLine
import app.vaultbadger.ui.PageFrame
import app.vaultbadger.ui.Section
import app.vaultbadger.ui.ago
import app.vaultbadger.ui.panel
import app.vaultbadger.ui.place
import app.vaultbadger.ui.rememberOpenFile
import kotlinx.coroutines.launch

class HomePage(app: AppModel) : Page(app) {
    @Composable
    override fun Content() {
        val recents by app.core.recents.items.collectAsStateWithLifecycle()
        PageFrame(
            stringResource(R.string.app_name), null,
            actions = {
                // The first start has nothing yet that a scanned code could go into.
                if (recents.isNotEmpty()) IconAction(R.drawable.ic_scan, stringResource(R.string.scan_code)) { app.scan() }
                IconAction(R.drawable.ic_settings, stringResource(R.string.settings)) { app.push(SettingsPage(app)) }
            },
            bottom = { Actions(isFirstStart = recents.isEmpty()) },
        ) { inner ->
            LazyColumn(Modifier.fillMaxSize(), contentPadding = inner) {
                item { LinkBanner(app) }
                if (recents.isEmpty()) {
                    item { Welcome() }
                } else {
                    item { Section(stringResource(R.string.recent_databases)) }
                    panel(recents, { it.id }) { Recent(it) }
                }
            }
        }
    }

    @Composable
    private fun Welcome() = Column(
        Modifier.fillMaxWidth().padding(horizontal = 32.dp, vertical = 56.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Image(painterResource(R.drawable.ic_badger), null, Modifier.size(112.dp))
        Text(stringResource(R.string.welcome_title), style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center)
        Text(
            stringResource(R.string.welcome_text), textAlign = TextAlign.Center,
            color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyLarge,
        )
    }

    /** At the bottom, where the thumb is. */
    @Composable
    private fun Actions(isFirstStart: Boolean) {
        val pick = rememberOpenFile(app, FileWindow.Kind.OPEN) { app.open(it) }
        val open = { if (app.core.clouds.isEmpty()) pick() else app.push(PlacesPage(app) { app.open(it) }) }
        Surface {
            Column(
                Modifier.fillMaxWidth().navigationBarsPadding().padding(16.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally,
            ) {
                val wide = Modifier.widthIn(max = 480.dp).fillMaxWidth().heightIn(min = 52.dp)
                val label = @Composable { ButtonLabel(R.drawable.ic_folder, R.string.open_database) }
                // With a list above it, the list is what most people came for.
                if (isFirstStart) Button(open, wide) { label() } else FilledTonalButton(open, wide) { label() }
                OutlinedButton({ app.push(NewDatabasePage(app)) }, wide) { ButtonLabel(R.drawable.ic_add, R.string.new_database) }
            }
        }
    }

    @Composable
    private fun Recent(database: DatabaseRef) {
        var menu by remember { mutableStateOf(false) }
        var forgets by rememberSaveable { mutableStateOf(false) }
        val opened = if (database.lastOpened > 0) ago(database.lastOpened) else null
        Line(
            database.title,
            Modifier.clickable { app.open(database) },
            database.place()?.let { place -> opened?.let { stringResource(R.string.provider_and_time, place, it) } ?: place }
                ?: opened ?: stringResource(R.string.not_opened),
            icon = R.drawable.ic_database, strong = true,
            trailing = {
                Row {
                    Box {
                        IconAction(R.drawable.ic_more, stringResource(R.string.more_for, database.title)) { menu = true }
                        DropdownMenu(menu, { menu = false }) {
                            MenuLine(stringResource(R.string.backups), R.drawable.ic_history) {
                                menu = false
                                app.push(BackupsPage(app, database))
                            }
                            MenuLine(stringResource(R.string.forget_database), R.drawable.ic_close) {
                                menu = false
                                forgets = true
                            }
                        }
                    }
                }
            },
        )
        if (forgets) {
            ConfirmDialog(
                stringResource(R.string.forget_title), stringResource(R.string.forget_text),
                stringResource(R.string.forget), { forgets = false },
            ) { scope.launch { app.core.recents.forget(database.id) } }
        }
    }
}
