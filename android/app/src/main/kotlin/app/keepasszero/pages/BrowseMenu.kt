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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.keepasszero.R
import app.keepasszero.core.Failure
import app.keepasszero.core.SaveState
import app.keepasszero.ffi.Command
import app.keepasszero.ui.ConfirmDialog
import app.keepasszero.ui.GeneratorSheet
import app.keepasszero.ui.GroupPicker
import app.keepasszero.ui.IconAction
import app.keepasszero.ui.MenuLine
import app.keepasszero.ui.NameDialog
import app.keepasszero.ui.rememberNewFile
import app.keepasszero.ui.rememberOpenFile
import kotlinx.coroutines.launch

private const val EXPORT_NAME = "KeePassZero export.csv"

private enum class Asking { NEW_GROUP, RENAME, MOVE, DELETE, EMPTY_BIN, GENERATOR, MERGE, EXPORT }

/** Everything about the group shown and the database. */
@Composable
fun BrowseMenu(page: BrowsePage, listing: Listing) {
    val app = page.app
    val group = listing.group
    var open by remember { mutableStateOf(false) }
    var asking by remember { mutableStateOf<Asking?>(null) }
    val inBin = group != null && (group.isRecycleBin || group.inRecycleBin)
    val context = LocalContext.current
    // An entry beside the list closes first: on a tablet turned meanwhile it would be alone on
    // screen, and the answer comes only to a page that is there.
    // Every file: providers name neither a 1Password export nor many CSV files rightly.
    val pickImport = rememberOpenFile(app) { app.pushFrom(page, ImportPage(app, page.session, context.applicationContext, it)) }
    val pickExport = rememberNewFile(app) { page.export(context.applicationContext, it) }
    val pickMerge = rememberOpenFile(app, page::merge)
    val writable = remember { !app.core.recents.isLent(page.session.database) }
    val state by page.session.saveState.collectAsStateWithLifecycle()
    // What is shown is not what the file holds; that comes first.
    val recovering = (state as? SaveState.Pending)?.reason.let { it == Failure.DAMAGED || it == Failure.CONFLICT }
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
            Item(if (listing.newestFirst) R.string.sort_by_name else R.string.sort_by_change, R.drawable.ic_list) {
                app.core.settings.update { it.copy(newestFirst = !listing.newestFirst) }
            }
            Item(R.string.undo, R.drawable.ic_undo, listing.undo.canUndo) { page.revise(redo = false) }
            Item(R.string.redo, R.drawable.ic_redo, listing.undo.canRedo) { page.revise(redo = true) }
            HorizontalDivider()
            Item(R.string.password_generator, R.drawable.ic_dice) { asking = Asking.GENERATOR }
            Item(R.string.health, R.drawable.ic_done) { app.pushFrom(page, HealthPage(app, page.session)) }
            Item(R.string.import_file, R.drawable.ic_archive, writable) {
                app.backTo(page)
                pickImport()
            }
            Item(R.string.merge_file, R.drawable.ic_refresh, writable && !page.refreshing && !recovering) { asking = Asking.MERGE }
            Item(R.string.export_csv, R.drawable.ic_open) { asking = Asking.EXPORT }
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
        Asking.GENERATOR -> stringResource(R.string.password).let { label ->
            GeneratorSheet(done, R.string.copy_password) { app.copy(it.encodeToByteArray(), label) }
        }
        Asking.MERGE -> ConfirmDialog(
            stringResource(R.string.merge_title), stringResource(R.string.merge_text), stringResource(R.string.merge_choose), done,
        ) {
            app.backTo(page)
            pickMerge()
        }
        Asking.EXPORT -> ConfirmDialog(
            stringResource(R.string.export_title), stringResource(R.string.export_text),
            stringResource(R.string.export_confirm), done, dangerous = true,
        ) {
            app.backTo(page)
            pickExport(EXPORT_NAME)
        }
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
