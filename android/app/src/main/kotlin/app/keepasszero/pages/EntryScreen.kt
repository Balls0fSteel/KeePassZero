package app.keepasszero.pages

import android.content.ActivityNotFoundException
import android.content.Intent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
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
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.keepasszero.R
import app.keepasszero.core.now
import app.keepasszero.ffi.FieldInfo
import app.keepasszero.ffi.OtpCode
import app.keepasszero.ui.ConfirmDialog
import app.keepasszero.ui.EntryIcon
import app.keepasszero.ui.GroupPicker
import app.keepasszero.ui.IconAction
import app.keepasszero.ui.Line
import app.keepasszero.ui.MenuLine
import app.keepasszero.ui.PageFrame
import app.keepasszero.ui.RevealAction
import app.keepasszero.ui.SaveLine
import app.keepasszero.ui.Section
import app.keepasszero.ui.Warning
import app.keepasszero.ui.Words
import app.keepasszero.ui.dateTime
import app.keepasszero.ui.rememberNewFile
import app.keepasszero.ui.size

@Composable
fun EntryScreen(page: EntryPage) {
    val app = page.app
    val loaded = page.loaded
    val lifecycle = LocalLifecycleOwner.current.lifecycle
    // Keyed on the page: every entry shown gets its own running clock.
    LaunchedEffect(page.key, loaded?.entry?.hasOtp) {
        if (loaded?.entry?.hasOtp == true) lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) { page.runClock() }
    }
    LifecycleStartEffect(page.key) { onStopOrDispose { page.conceal() } }

    PageFrame(
        stringResource(R.string.entry), app::back,
        actions = {
            IconAction(R.drawable.ic_lock, stringResource(R.string.lock), onClick = app::lock)
            if (loaded != null) EntryMenu(page, loaded)
        },
        bottom = { SaveLine(app) },
        floating = {
            if (loaded != null && !loaded.entry.inRecycleBin) {
                FloatingActionButton(page::edit) { Icon(painterResource(R.drawable.ic_edit), stringResource(R.string.edit)) }
            }
        },
    ) { inner ->
        if (loaded != null) Column(
            Modifier.padding(inner).verticalScroll(page.scroll).padding(bottom = 96.dp).testTag("entry_page"),
        ) { Body(page, loaded) }
    }
}

@Composable
private fun Body(page: EntryPage, loaded: EntryPage.Loaded) {
    val entry = loaded.entry
    val context = LocalContext.current
    Row(Modifier.fillMaxWidth().padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
        EntryIcon(page.app, entry.iconId, entry.customIconId, 56.dp)
        Spacer(Modifier.width(16.dp))
        Column {
            Text(
                entry.title.orEmpty().ifEmpty { stringResource(R.string.untitled) },
                Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall,
            )
            Text(
                entry.groupPath.joinToString(" / "), color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
    entry.expiresAt?.let {
        if (it <= now()) Warning(stringResource(R.string.expired_on, dateTime(it)))
    }
    page.code?.let { CodeLine(it, entry.fields.any { f -> f.name.startsWith("HmacOtp-") }, page::copyCode) }
    if (entry.hasPasskey) {
        Line(
            stringResource(R.string.passkey),
            Modifier.testTag("passkey"),
            if (loaded.passkeyUser.isEmpty()) loaded.passkeySite
            else stringResource(R.string.passkey_for, loaded.passkeyUser, loaded.passkeySite),
            icon = R.drawable.ic_passkey,
        )
    }
    shownFields(entry.fields).forEach { FieldLine(page, it) }
    val notes = entry.fields.firstOrNull { it.name == NOTES && it.hasValue }
    if (notes != null) {
        if (notes.isConcealed) FieldLine(page, notes)
        else {
            Section(stringResource(R.string.notes))
            SelectionContainer { Text(notes.value.orEmpty(), Modifier.fillMaxWidth().padding(horizontal = 16.dp)) }
        }
    }
    if (entry.attachments.isNotEmpty()) {
        Section(stringResource(R.string.attachments))
        val save = rememberNewFile(page.app) { page.export(context, it) }
        entry.attachments.forEach { file ->
            Line(
                file.name,
                Modifier.clickable(!file.damaged, stringResource(R.string.save_as)) {
                    page.exporting = file.name
                    save(file.name)
                },
                if (file.damaged) stringResource(R.string.attachment_damaged) else file.size?.let { size(it.toLong()) },
                icon = R.drawable.ic_attach,
            )
        }
    }
    if (entry.tags.isNotEmpty()) Line(entry.tags.joinToString(", "), subtitle = stringResource(R.string.tags), icon = R.drawable.ic_tag)
    HorizontalDivider(Modifier.padding(vertical = 8.dp))
    val times = listOfNotNull(
        entry.expiresAt?.takeIf { it > now() }?.let { stringResource(R.string.expires_on, dateTime(it)) },
        entry.modified?.let { stringResource(R.string.modified_on, dateTime(it)) },
        entry.created?.let { stringResource(R.string.created_on, dateTime(it)) },
    )
    Text(
        times.joinToString("\n"), Modifier.padding(horizontal = 16.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall,
    )
    if (entry.historyCount > 0u) {
        Line(
            stringResource(R.string.history), Modifier.clickable { page.app.push(HistoryPage(page.app, page.session, page.id)) },
            stringResource(R.string.history_count, entry.historyCount.toInt()), icon = R.drawable.ic_history,
        )
    }
}

/** A tap anywhere copies; the eye shows a hidden value. */
@Composable
private fun FieldLine(page: EntryPage, field: FieldInfo) {
    val context = LocalContext.current
    val label = standardLabel(field.name)?.let { stringResource(it) } ?: field.name
    val shown = page.shown[field.name]
    val value = if (field.isConcealed) shown else field.value.orEmpty()
    val link = if (field.name == URL && !field.isConcealed) webLink(value.orEmpty()) else null
    val hiddenText = stringResource(R.string.hidden_value)
    Row(
        Modifier.fillMaxWidth().clickable(onClickLabel = stringResource(R.string.copy)) { page.copy(field.name, label) }
            .testTag("field:${field.name}").heightIn(min = 60.dp).padding(start = 16.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(label, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelMedium)
            if (value == null) {
                Text(DOTS, Modifier.semantics { contentDescription = hiddenText }, style = MaterialTheme.typography.bodyLarge)
            } else {
                Text(
                    value, style = MaterialTheme.typography.bodyLarge,
                    fontFamily = if (field.isConcealed) FontFamily.Monospace else null,
                )
            }
        }
        if (field.isConcealed) RevealAction(shown != null, label) { page.reveal(field.name) }
        if (link != null) IconAction(R.drawable.ic_open, stringResource(R.string.open_address)) {
            try {
                context.startActivity(Intent(Intent.ACTION_VIEW, link.toUri()).addCategory(Intent.CATEGORY_BROWSABLE))
            } catch (_: ActivityNotFoundException) {
                page.app.problem = Words(R.string.no_browser)
            }
        }
        IconAction(R.drawable.ic_copy, stringResource(R.string.copy_field, label)) { page.copy(field.name, label) }
    }
}

const val DOTS = "\u2022\u2022\u2022\u2022\u2022\u2022\u2022\u2022"

@Composable
private fun CodeLine(code: OtpCode, isCounter: Boolean, onCopy: (String) -> Unit) {
    val label = stringResource(R.string.one_time_code)
    Row(
        Modifier.fillMaxWidth().clickable(onClickLabel = stringResource(R.string.copy)) { onCopy(label) }
            .padding(start = 16.dp, end = 4.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(label, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelMedium)
            Text(
                grouped(code.code), Modifier.testTag("code"), color = MaterialTheme.colorScheme.primary,
                style = MaterialTheme.typography.headlineMedium, fontFamily = FontFamily.Monospace,
            )
            if (!isCounter && code.period > 0u) {
                LinearProgressIndicator(
                    { code.remaining.toFloat() / code.period.toFloat() },
                    Modifier.fillMaxWidth().padding(end = 12.dp, top = 4.dp, bottom = 4.dp),
                )
                Text(
                    stringResource(R.string.code_changes, code.remaining.toInt()), Modifier.testTag("countdown"),
                    color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall,
                )
            }
        }
        IconAction(R.drawable.ic_copy, stringResource(R.string.copy_field, label)) { onCopy(label) }
    }
}

/** "123456" as "123 456", "12345678" as "1234 5678". */
fun grouped(code: String): String =
    if (code.length == 6 || code.length == 8) code.take(code.length / 2) + " " + code.drop(code.length / 2) else code

private enum class Doing { MOVE, DELETE }

@Composable
private fun EntryMenu(page: EntryPage, loaded: EntryPage.Loaded) {
    var open by remember { mutableStateOf(false) }
    var doing by remember { mutableStateOf<Doing?>(null) }
    val inBin = loaded.entry.inRecycleBin
    Box {
        IconAction(R.drawable.ic_more, stringResource(R.string.more)) { open = true }
        DropdownMenu(open, { open = false }) {
            MenuLine(stringResource(if (inBin) R.string.restore else R.string.move_entry), R.drawable.ic_folder) {
                open = false
                doing = Doing.MOVE
            }
            val favorite = loaded.entry.tags.any(::isFavoriteTag)
            if (!inBin) MenuLine(stringResource(if (favorite) R.string.favorite_remove else R.string.favorite_add), R.drawable.ic_star) {
                open = false
                page.setFavorite(!favorite)
            }
            if (!inBin) MenuLine(stringResource(R.string.duplicate), R.drawable.ic_copy) {
                open = false
                page.duplicate()
            }
            MenuLine(stringResource(if (loaded.deletesForever) R.string.delete_forever else R.string.delete), R.drawable.ic_delete) {
                open = false
                // Into the recycle bin needs no question: it can be undone and restored.
                if (loaded.deletesForever) doing = Doing.DELETE else page.delete()
            }
        }
    }
    when (doing) {
        null -> Unit
        Doing.MOVE -> GroupPicker(
            stringResource(if (inBin) R.string.restore_to else R.string.move_to), loaded.groups, onDismiss = { doing = null }, onPick = page::move,
        )
        Doing.DELETE -> ConfirmDialog(
            stringResource(R.string.delete_forever), stringResource(R.string.delete_entry_text),
            stringResource(R.string.delete), { doing = null }, dangerous = true, onConfirm = page::delete,
        )
    }
}
