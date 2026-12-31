package app.vaultbadger.pages

import androidx.compose.foundation.layout.Box
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import app.vaultbadger.R
import app.vaultbadger.ffi.Command
import app.vaultbadger.ui.ConfirmDialog
import app.vaultbadger.ui.Generator
import app.vaultbadger.ui.GeneratorSheet
import app.vaultbadger.ui.GroupPicker
import app.vaultbadger.ui.IconAction
import app.vaultbadger.ui.MenuLine
import app.vaultbadger.ui.NameDialog

private enum class Asking { NEW_GROUP, RENAME, MOVE, DELETE, EMPTY_BIN, GENERATOR }

/** What is done often, about the group shown; the rest of the database is on a page of its own. */
@Composable
fun BrowseMenu(page: BrowsePage, listing: Listing) {
    val app = page.app
    val group = listing.group
    var open by remember { mutableStateOf(false) }
    var asking by rememberSaveable { mutableStateOf<Asking?>(null) }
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
            Item(if (listing.newestFirst) R.string.sort_by_name else R.string.sort_by_change, R.drawable.ic_list) {
                app.core.settings.update { it.copy(newestFirst = !listing.newestFirst) }
            }
            if (listing.undo.canUndo) Item(R.string.undo, R.drawable.ic_undo) { page.revise(redo = false) }
            if (listing.undo.canRedo) Item(R.string.redo, R.drawable.ic_redo) { page.revise(redo = true) }
            HorizontalDivider()
            Item(R.string.password_generator, R.drawable.ic_dice) { asking = Asking.GENERATOR }
            Item(R.string.health, R.drawable.ic_done) { app.pushFrom(page, HealthPage(app, page.session)) }
            Item(R.string.scan_code, R.drawable.ic_scan) { app.scan() }
            HorizontalDivider()
            // An entry beside the list closes first: turned meanwhile, a tablet would show it alone.
            Item(R.string.database, R.drawable.ic_database) { app.pushFrom(page, DatabasePage(app, page.session, page)) }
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
        Asking.GENERATOR -> stringResource(R.string.password).let { label ->
            val state = page.generator ?: Generator().also { page.generator = it }
            val close = {
                page.generator = null
                done()
            }
            GeneratorSheet(state, close, R.string.copy_password) { app.copy(it.encodeToByteArray(), label) }
        }
    }
}
