package app.keepasszero.fill.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.keepasszero.core.Session
import app.keepasszero.ffi.VaultException
import app.keepasszero.fill.Fill
import app.keepasszero.fill.FillTarget
import app.keepasszero.fill.Login
import app.keepasszero.fill.NewLogin
import app.keepasszero.fill.R
import app.keepasszero.fill.appLabel
import kotlinx.coroutines.launch

private class LoginPlace(val oldFormat: Boolean, val groups: List<GroupChoice>, val existing: List<Login>)

/** Asks where a login goes, a new entry or one with the same user name, and saves it. */
@Composable
internal fun SaveLoginPage(
    session: Session,
    login: NewLogin,
    saver: Saver,
    modifier: Modifier,
    onSaved: () -> Unit,
) {
    val context = LocalContext.current
    var place by remember(session) { mutableStateOf<LoginPlace?>(null) }
    var group by remember(session) { mutableStateOf<GroupChoice?>(null) }
    var update by remember(session) { mutableStateOf<Login?>(null) }
    LaunchedEffect(session) {
        place = try {
            session.read { vault ->
                LoginPlace(
                    vault.info().needsUpgrade && !session.allowUpgrade, groupChoices(vault), login.existing(vault),
                )
            }.also {
                group = it.groups.firstOrNull()
                update = it.existing.firstOrNull()
            }
        } catch (_: VaultException) {
            null
        }
    }
    val known = place ?: return
    if (known.oldFormat) {
        Message(stringResource(R.string.fill_cannot_save), stringResource(R.string.fill_old_format), modifier)
        return
    }
    val app = (login.target as? FillTarget.App)?.packageName ?: (login.target as? FillTarget.Claimed)?.packageName
    val title = (login.target as? FillTarget.App)?.let { appLabel(context, it.packageName) } ?: login.title

    fun save() {
        val entry = update
        val groupId = group?.id
        // Goes on when the page is closed: the user asked for this save.
        Fill.scope.launch {
            val saved = saver.run {
                if (entry != null) login.update(this, entry.id) else login.create(this, groupId!!, title)
            }
            if (saved) onSaved()
        }
    }

    val editable = !saver.busy && !saver.changed
    FormColumn(modifier) {
        if (login.target is FillTarget.Claimed) {
            ErrorText(claimText(login.target))
        } else {
            Fact(stringResource(if (app != null) R.string.fill_app else R.string.fill_site), title)
        }
        app?.let { Fact(stringResource(R.string.fill_app_id), it) }
        Fact(
            stringResource(R.string.fill_user_name),
            login.userName.ifEmpty { stringResource(R.string.fill_no_user_name) },
        )
        Fact(stringResource(R.string.fill_database), session.database.title)
        if (known.existing.isNotEmpty()) {
            Column(Modifier.selectableGroup()) {
                known.existing.forEach { entry ->
                    Choice(stringResource(R.string.fill_update_entry, entry.title), update == entry, editable) { update = entry }
                }
                Choice(stringResource(R.string.fill_new_entry), update == null, editable) { update = null }
            }
        }
        if (update == null) GroupPicker(known.groups, group, editable) { group = it }
        SaveStatus(saver, stringResource(R.string.fill_change_kept))
        Button(::save, Modifier.fillMaxWidth(), enabled = !saver.busy && (update != null || group != null)) {
            Text(stringResource(if (saver.changed) R.string.fill_try_again else R.string.fill_save))
        }
    }
}

@Composable
internal fun Choice(text: String, selected: Boolean, enabled: Boolean, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().selectable(selected, enabled, Role.RadioButton, onClick = onClick)
            .padding(vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        RadioButton(selected, null, enabled = enabled)
        Text(text)
    }
}

/** The progress of a save, or why the file does not have the change; [kept] says what now. */
@Composable
internal fun SaveStatus(saver: Saver, kept: String) {
    when (val state = saver.state) {
        Saver.State.Saving -> Busy(stringResource(R.string.fill_saving))
        is Saver.State.Kept -> ErrorText(stringResource(saveText(state.reason)) + " " + kept)
        Saver.State.Refused -> ErrorText(stringResource(R.string.fill_refused))
        Saver.State.Ready, Saver.State.Saved -> Unit
    }
}

/** Why the site of a page in an unknown app counts for nothing. */
@Composable
internal fun claimText(target: FillTarget.Claimed): String {
    val app = appLabel(LocalContext.current, target.packageName)
    return if (target.site == null) {
        stringResource(R.string.fill_unnamed_site, app)
    } else {
        stringResource(R.string.fill_claimed_site, app, target.site)
    }
}
