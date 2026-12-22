package app.keepasszero.pages

import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import app.keepasszero.R
import app.keepasszero.ffi.Command
import app.keepasszero.ui.ConfirmDialog
import app.keepasszero.ui.GroupPicker
import app.keepasszero.ui.IconAction
import app.keepasszero.ui.MenuLine
import app.keepasszero.ui.NameDialog
import kotlinx.coroutines.launch

private enum class Asking { NEW_GROUP, RENAME, MOVE, DELETE, EMPTY_BIN }

/** Everything about the group shown and the database. */
@Composable
fun BrowseMenu(page: BrowsePage, listing: Listing) {
    val app = page.app
    val group = listing.group
    var open by remember { mutableStateOf(false) }
    var asking by remember { mutableStateOf<Asking?>(null) }
    val inBin = group != null && (group.isRecycleBin || group.inRecycleBin)
    val owned = group != null && page.place is Place.Group && !group.isRecycleBin

    @Composable
    fun Item(text: Int, icon: Int, enabled: Boolean = true, action: () -> Unit) = MenuLine(stringResource(text), icon, enabled) {
        open = false
        action()
    }

    Box {
        IconAction(R.drawable.ic_more, stringResource(R.string.more)) { open = true }
        DropdownMenu(open, { open = false }) {
            if (!inBin) Item(R.string.new_group, R.drawable.ic_folder_add) { asking = Asking.NEW_GROUP }
            if (owned) {
                if (!inBin) Item(R.string.rename_group, R.drawable.ic_edit) { asking = Asking.RENAME }
                Item(R.string.move_group, R.drawable.ic_folder) { asking = Asking.MOVE }
                Item(R.string.delete_group, R.drawable.ic_delete) { asking = Asking.DELETE }
            }
            if (group?.isRecycleBin == true) {
                Item(R.string.empty_bin, R.drawable.ic_delete, listing.entries.isNotEmpty() || listing.groups.isNotEmpty()) {
                    asking = Asking.EMPTY_BIN
                }
            }
            HorizontalDivider()
            Item(R.string.undo, R.drawable.ic_undo, listing.undo.canUndo) { page.revise(redo = false) }
            Item(R.string.redo, R.drawable.ic_redo, listing.undo.canRedo) { page.revise(redo = true) }
            HorizontalDivider()
            QuickUnlockItem(page) { open = false }
            Item(R.string.scan_code, R.drawable.ic_scan) { app.scan() }
            Item(R.string.database_settings, R.drawable.ic_database) { app.push(DatabaseSettingsPage(app, page.session)) }
            Item(R.string.backups, R.drawable.ic_history) { app.push(BackupsPage(app, page.session.database)) }
            Item(R.string.settings, R.drawable.ic_settings) { app.push(SettingsPage(app)) }
        }
    }

    val done = { asking = null }
    when (asking) {
        null -> Unit
        Asking.NEW_GROUP -> NameDialog(stringResource(R.string.new_group), stringResource(R.string.create), done, onDone = page::newGroup)
        Asking.RENAME -> group?.let {
            NameDialog(stringResource(R.string.rename_group), stringResource(R.string.rename), done, it.name) { name ->
                page.run { listOf(Command.RenameGroup(group.id, name)) }
            }
        }
        Asking.MOVE -> group?.let {
            GroupPicker(stringResource(R.string.move_to), listing.tree, it, done) { to ->
                page.run { listOf(Command.MoveGroup(group.id, to)) }
            }
        }
        Asking.DELETE -> group?.let {
            ConfirmDialog(
                stringResource(R.string.delete_group),
                stringResource(if (inBin) R.string.delete_group_forever else R.string.delete_group_text),
                stringResource(R.string.delete), done, dangerous = true,
            ) { page.deleteGroup(group.id) }
        }
        Asking.EMPTY_BIN -> ConfirmDialog(
            stringResource(R.string.empty_bin), stringResource(R.string.empty_bin_text),
            stringResource(R.string.empty_bin_confirm), done, dangerous = true,
        ) { page.run { listOf(Command.EmptyRecycleBin) } }
    }
}

@Composable
private fun QuickUnlockItem(page: BrowsePage, onDone: () -> Unit) {
    val quick = page.app.core.quickUnlock
    val activity = LocalActivity.current
    if (!quick.isAvailable()) return
    val on = quick.isEnabled(page.session.database.id)
    MenuLine(stringResource(if (on) R.string.quick_turn_off else R.string.quick_turn_on), R.drawable.ic_fingerprint) {
        onDone()
        if (on) quick.disable(page.session.database.id)
        else if (activity != null) page.scope.launch { turnOnQuickUnlock(page.app, activity, page.session) }
    }
}
