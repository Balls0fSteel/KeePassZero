package app.vaultbadger.fill.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.vaultbadger.core.CoreServices
import app.vaultbadger.core.DatabaseRef
import app.vaultbadger.core.Session
import app.vaultbadger.core.SessionState
import app.vaultbadger.fill.R

/**
 * Shows [content] with an open database, and before that whatever it takes to open one:
 * the list of databases and the unlock form. Locking goes back to the form.
 */
@Composable
internal fun SessionGate(
    services: CoreServices,
    title: String,
    request: String?,
    /** The database the user already picked, if any. */
    databaseId: String?,
    onClose: () -> Unit,
    /** False while a save runs: switching would close the database under it. */
    canSwitch: Boolean = true,
    content: @Composable (Session, Modifier) -> Unit,
) {
    val state by services.sessions.state.collectAsStateWithLifecycle()
    val listed by services.recents.items.collectAsStateWithLifecycle()
    // A file that was never unlocked is nobody's database yet: any app can send one.
    val databases = listed.filter { it.lastOpened > 0 }
    var chosen by rememberSaveable { mutableStateOf(databaseId) }
    var choosing by rememberSaveable { mutableStateOf(false) }

    val open = (state as? SessionState.Open)?.session
        ?.takeIf { !choosing && (chosen == null || it.database.id == chosen) }
    val selected = if (choosing) null else databases.find { it.id == chosen } ?: databases.singleOrNull()

    PageFrame(
        title,
        onClose,
        actions = {
            if (canSwitch && databases.size > 1 && (open != null || selected != null)) {
                TextButton({ choosing = true }) { Text(stringResource(R.string.fill_other_database)) }
            }
        },
    ) { modifier ->
        when {
            open != null -> content(open, modifier)
            selected != null -> UnlockForm(services, selected, modifier, request)
            databases.isEmpty() -> Message(
                stringResource(R.string.fill_no_databases),
                stringResource(R.string.fill_no_databases_text, stringResource(R.string.fill_app_name)),
                modifier,
            )
            else -> DatabaseList(databases, modifier) {
                chosen = it.id
                choosing = false
            }
        }
    }
}

@Composable
private fun DatabaseList(databases: List<DatabaseRef>, modifier: Modifier, onPick: (DatabaseRef) -> Unit) {
    LazyColumn(modifier) {
        item { SectionTitle(stringResource(R.string.fill_choose_database)) }
        items(databases, key = { it.id }) { database ->
            ListItem(
                headlineContent = { Text(database.title) },
                supportingContent = database.provider?.let { { Text(it) } },
                leadingContent = { Icon(painterResource(R.drawable.fill_ic_lock), null) },
                modifier = Modifier.clickable(role = Role.Button) { onPick(database) },
            )
        }
    }
}
