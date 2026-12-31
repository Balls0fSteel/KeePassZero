package app.vaultbadger.fill.ui

import androidx.compose.material3.LocalTextStyle
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.vaultbadger.core.Session
import app.vaultbadger.ffi.PasskeyInfo
import app.vaultbadger.ffi.Vault
import app.vaultbadger.ffi.VaultException
import app.vaultbadger.fill.FillTarget
import app.vaultbadger.fill.Login
import app.vaultbadger.fill.Logins
import app.vaultbadger.fill.R
import app.vaultbadger.fill.Wanted

private class Rows(
    val suggested: List<Login>,
    val others: List<Login>,
    val passkeys: List<PasskeyInfo>,
    val canSave: Boolean,
)

/** The entries for [target] first, then all others, with a search. */
@Composable
internal fun EntryPicker(
    session: Session,
    target: FillTarget,
    wanted: Wanted?,
    /** Says which app gets a login that is not known to belong to it. */
    warning: String?,
    modifier: Modifier,
    passkeys: (Vault) -> List<PasskeyInfo> = { emptyList() },
    onPasskey: (PasskeyInfo) -> Unit = {},
    /** Asks, above the other entries, whether the picked one is to be offered from now on. */
    remember: (@Composable () -> Unit)? = null,
    onOther: ((Login) -> Unit)? = null,
    onLogin: (Login) -> Unit,
) {
    // Not saved with the page: it is the name of something in the database.
    var query by remember { mutableStateOf("") }
    var rows by remember { mutableStateOf<Rows?>(null) }
    val revision by session.revision.collectAsState()

    LaunchedEffect(query, revision) {
        rows = try {
            session.read { vault ->
                val suggested = wanted?.let { Logins.matching(vault, target, it) }.orEmpty()
                val known = suggested.map { it.id }.toSet()
                val found = wanted?.let { Logins.search(vault, query, it) }.orEmpty()
                val foundIds = found.map { it.id }.toSet()
                Rows(
                    suggested.filter { query.isBlank() || it.id in foundIds },
                    found.filter { it.id !in known },
                    passkeys(vault),
                    session.allowUpgrade || !vault.info().needsUpgrade,
                )
            }
        } catch (_: VaultException) {
            null // locked: the page goes back to the unlock form
        }
    }

    Column(modifier) {
        if (wanted != null) {
            OutlinedTextField(
                query,
                { query = it },
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                label = { Text(stringResource(R.string.fill_search)) },
                singleLine = true,
            )
        }
        val shown = rows ?: return@Column
        LazyColumn(Modifier.weight(1f)) {
            if (shown.passkeys.isNotEmpty()) {
                item { SectionTitle(stringResource(R.string.fill_passkeys)) }
                items(shown.passkeys, key = { "passkey " + it.entryId }) { passkey ->
                    Row(passkey.userName, passkey.rpId, passkey.rpId) { onPasskey(passkey) }
                }
            }
            if (shown.suggested.isNotEmpty()) {
                item { SectionTitle(stringResource(R.string.fill_suggested)) }
                items(shown.suggested, key = { it.id }) { Row(it) { onLogin(it) } }
            }
            if (shown.others.isNotEmpty()) {
                item { SectionTitle(stringResource(R.string.fill_other_entries)) }
                if (warning != null) {
                    item {
                        Text(
                            warning,
                            Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }
                if (remember != null && shown.canSave) item { remember() }
                items(shown.others, key = { it.id }) { Row(it) { (onOther ?: onLogin)(it) } }
            }
            if (shown.passkeys.isEmpty() && shown.suggested.isEmpty() && shown.others.isEmpty()) {
                item { Text(stringResource(R.string.fill_nothing_found), Modifier.padding(16.dp)) }
            }
        }
    }
}

@Composable
private fun Row(login: Login, onClick: () -> Unit) =
    Row(login.title.ifEmpty { stringResource(R.string.fill_no_title) }, login.userName.ifEmpty { login.url }, login.title, onClick)

@Composable
private fun Row(title: String, detail: String, tile: String, onClick: () -> Unit) {
    ListItem(
        headlineContent = { Text(title.ifEmpty { stringResource(R.string.fill_no_user_name) }, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = if (detail.isEmpty()) null else ({ Text(detail, maxLines = 1, overflow = TextOverflow.Ellipsis, style = LocalTextStyle.current.ownDirection()) }),
        leadingContent = { LetterTile(tile) },
        modifier = Modifier.clickable(role = Role.Button, onClick = onClick),
    )
}
