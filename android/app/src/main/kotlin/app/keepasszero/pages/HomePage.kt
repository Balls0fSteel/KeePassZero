package app.keepasszero.pages

import androidx.compose.foundation.Image
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.keepasszero.AppModel
import app.keepasszero.Page
import app.keepasszero.R
import app.keepasszero.core.DatabaseRef
import app.keepasszero.ui.ConfirmDialog
import app.keepasszero.ui.Glyph
import app.keepasszero.ui.IconAction
import app.keepasszero.ui.Line
import app.keepasszero.ui.LinkBanner
import app.keepasszero.ui.MenuLine
import app.keepasszero.ui.PageFrame
import app.keepasszero.ui.Section
import app.keepasszero.ui.ago
import app.keepasszero.ui.rememberOpenFile
import kotlinx.coroutines.launch

class HomePage(app: AppModel) : Page(app) {
    @Composable
    override fun Content() {
        val recents by app.core.recents.items.collectAsStateWithLifecycle()
        PageFrame(
            stringResource(R.string.app_name), null,
            actions = {
                IconAction(R.drawable.ic_settings, stringResource(R.string.settings)) { app.push(SettingsPage(app)) }
            },
            bottom = { Actions() },
        ) { inner ->
            LazyColumn(Modifier.fillMaxSize(), contentPadding = inner) {
                item { LinkBanner(app) }
                if (recents.isEmpty()) {
                    item { Welcome() }
                } else {
                    item { Section(stringResource(R.string.recent_databases)) }
                    items(recents, { it.id }) { Recent(it) }
                }
            }
        }
    }

    @Composable
    private fun Welcome() = Column(
        Modifier.fillMaxWidth().padding(horizontal = 32.dp, vertical = 40.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Image(painterResource(R.drawable.ic_zero), null, Modifier.size(112.dp))
        Text(stringResource(R.string.welcome_title), style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center)
        Text(
            stringResource(R.string.welcome_text), textAlign = TextAlign.Center,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }

    /** At the bottom, where the thumb is. */
    @Composable
    private fun Actions() {
        val pick = rememberOpenFile(app) { app.open(it) }
        val open = { if (app.core.clouds.isEmpty()) pick() else app.push(PlacesPage(app) { app.open(it) }) }
        Surface(color = MaterialTheme.colorScheme.surfaceContainerLow) {
            Column(
                Modifier.fillMaxWidth().heightIn(max = 360.dp).verticalScroll(rememberScrollState())
                    .navigationBarsPadding().padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    stringResource(R.string.open_hint), color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium,
                )
                Button(open, Modifier.fillMaxWidth().heightIn(min = 52.dp)) { Label(R.drawable.ic_folder, R.string.open_database) }
                FilledTonalButton({ app.push(NewDatabasePage(app)) }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
                    Label(R.drawable.ic_add, R.string.new_database)
                }
                OutlinedButton({ app.scan() }, Modifier.fillMaxWidth().heightIn(min = 48.dp)) {
                    Label(R.drawable.ic_scan, R.string.scan_code)
                }
            }
        }
    }

    @Composable
    private fun Label(icon: Int, text: Int) {
        Glyph(icon, Modifier.size(20.dp), androidx.compose.material3.LocalContentColor.current)
        Spacer(Modifier.width(8.dp))
        Text(stringResource(text))
    }

    @Composable
    private fun Recent(database: DatabaseRef) {
        var menu by remember { mutableStateOf(false) }
        var forgets by remember { mutableStateOf(false) }
        val opened = ago(database.lastOpened)
        Line(
            database.name,
            Modifier.clickable { app.open(database) },
            database.provider?.let { stringResource(R.string.provider_and_time, it, opened) } ?: opened,
            icon = R.drawable.ic_database,
            trailing = {
                Row {
                    Box {
                        IconAction(R.drawable.ic_more, stringResource(R.string.more_for, database.name)) { menu = true }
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
