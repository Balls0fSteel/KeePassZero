package app.vaultbadger.pages

import androidx.compose.material3.LocalTextStyle
import app.vaultbadger.fill.ui.ownDirection
import app.vaultbadger.fill.ui.leftToRight
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewModelScope
import app.vaultbadger.AppModel
import app.vaultbadger.R
import app.vaultbadger.VaultPage
import app.vaultbadger.core.Session
import app.vaultbadger.ffi.Command
import app.vaultbadger.ffi.FieldInfo
import app.vaultbadger.ffi.HistoryComparison
import app.vaultbadger.ffi.HistoryVersion
import app.vaultbadger.ui.ConfirmDialog
import app.vaultbadger.ui.FormFrame
import app.vaultbadger.ui.IconAction
import app.vaultbadger.ui.Line
import app.vaultbadger.ui.NothingHere
import app.vaultbadger.ui.Onward
import app.vaultbadger.ui.PageFrame
import app.vaultbadger.ui.Panel
import app.vaultbadger.ui.RevealAction
import app.vaultbadger.ui.SaveLine
import app.vaultbadger.ui.Words
import app.vaultbadger.ui.dateTime
import app.vaultbadger.ui.panel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/** The earlier versions of one entry, newest first. */
class HistoryPage(app: AppModel, session: Session, private val entryId: String) : VaultPage(app, session) {
    private var versions by mutableStateOf<List<HistoryVersion>?>(null)

    init {
        scope.launch {
            session.revision.collectLatest {
                versions = read { it.entryHistory(entryId).reversed() } ?: return@collectLatest app.remove(this@HistoryPage)
            }
        }
    }

    override fun close() {
        super.close()
        versions = null
    }

    @Composable
    override fun Content() = PageFrame(stringResource(R.string.history), app::back, bottom = { SaveLine(app) }) { inner ->
        LazyColumn(Modifier.fillMaxWidth(), contentPadding = inner) {
            panel(versions.orEmpty(), { it.index.toInt() }) { version ->
                Line(
                    version.entry.modified?.let(::dateTime) ?: stringResource(R.string.unknown_time),
                    Modifier.clickable { app.push(VersionPage(app, session, entryId, version.index)) }.testTag("version"),
                    version.entry.title, icon = R.drawable.ic_history, trailing = { Onward() },
                )
            }
            if (versions?.isEmpty() == true) item { NothingHere(R.drawable.ic_history, stringResource(R.string.no_history)) }
        }
    }
}

/** One earlier version, with what differs from the entry as it is now. */
class VersionPage(app: AppModel, session: Session, private val entryId: String, private val index: UInt) : VaultPage(app, session) {
    private var loaded by mutableStateOf<HistoryComparison?>(null)
    private val shown = mutableStateMapOf<String, String>()

    init {
        scope.launch {
            loaded = read { it.compareHistory(entryId, index) } ?: return@launch app.remove(this@VersionPage)
            // Any change may shift the numbers of the versions: this page is then out of date.
            val opened = session.revision.value
            session.revision.collectLatest { if (it != opened) app.remove(this@VersionPage) }
        }
    }

    override fun close() {
        super.close()
        shown.clear()
        loaded = null
    }

    private fun reveal(name: String) {
        if (shown.remove(name) != null) return
        scope.launch {
            read { it.revealHistory(entryId, index, name) }?.let {
                shown[name] = it.decodeToString()
                it.fill(0)
            }
        }
    }

    private fun run(command: Command, note: Int) {
        // Not this page's scope: the change itself closes the page.
        app.viewModelScope.launch {
            if (app.change { listOf(command) }) app.note = Words(note) else app.problem = Words(R.string.change_refused)
        }
    }

    @Composable
    override fun Content() {
        var deletes by rememberSaveable { mutableStateOf(false) }
        val old = loaded?.previous
        FormFrame(
            old?.modified?.let(::dateTime) ?: stringResource(R.string.history), app::back,
            actions = { IconAction(R.drawable.ic_delete, stringResource(R.string.delete_version)) { deletes = true } },
            bottom = { SaveLine(app) },
        ) {
            if (old == null) return@FormFrame
            Button({ run(Command.RestoreHistory(entryId, index), R.string.version_restored) }, Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 52.dp)) {
                Text(stringResource(R.string.restore_version))
            }
            val now = loaded!!.current.fields.filter { it.hasValue }.map { it.name }
            val fields = old.fields.filter { it.hasValue && (it.name == TITLE || it.name == NOTES) }.sortedByDescending { it.name } + shownFields(old.fields)
            val changed = loaded!!.changedFields
            Panel {
                fields.forEach { field ->
                    row {
                        Field(
                            field,
                            when (field.name) {
                                !in now -> R.string.field_gone
                                in changed -> R.string.field_changed
                                else -> null
                            },
                        )
                    }
                }
            }
            Panel(modifier = Modifier.padding(top = 16.dp)) {
                if (old.hasOtp) row { Line(stringResource(R.string.one_time_code), icon = R.drawable.ic_clock) }
                if (old.hasPasskey) row { Line(stringResource(R.string.passkey), icon = R.drawable.ic_passkey) }
                old.attachments.forEach { row { Line(it.name, icon = R.drawable.ic_attach) } }
                if (old.tags.isNotEmpty()) row { Line(old.tags.joinToString(", "), icon = R.drawable.ic_tag) }
            }
        }
        if (deletes) ConfirmDialog(
            stringResource(R.string.delete_version), stringResource(R.string.delete_version_text), stringResource(R.string.delete),
            { deletes = false }, dangerous = true,
        ) { run(Command.DeleteHistory(entryId, index), R.string.version_deleted) }
    }

    @Composable
    private fun Field(field: FieldInfo, mark: Int?) {
        val label = standardLabel(field.name)?.let { stringResource(it) } ?: field.name
        val hiddenText = stringResource(R.string.hidden_value)
        Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(
                    if (mark == null) label else label + " \u00B7 " + stringResource(mark),
                    color = if (mark == null) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.tertiary,
                    style = MaterialTheme.typography.labelMedium,
                )
                val value = if (field.isConcealed) shown[field.name] else field.value.orEmpty()
                if (value == null) Text(DOTS, Modifier.semantics { contentDescription = hiddenText })
                else Text(
                    value, fontFamily = if (field.isConcealed) FontFamily.Monospace else null,
                    style = if (field.isConcealed || field.name == USER_NAME || field.name == URL) LocalTextStyle.current.leftToRight()
                    else LocalTextStyle.current.ownDirection(),
                )
            }
            if (field.isConcealed) RevealAction(shown[field.name] != null, label) { reveal(field.name) }
        }
    }
}
