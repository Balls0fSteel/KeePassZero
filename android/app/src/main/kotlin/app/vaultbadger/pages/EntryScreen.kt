package app.vaultbadger.pages

import app.vaultbadger.fill.ui.ownDirection
import app.vaultbadger.fill.ui.leftToRight
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SuggestionChip
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.vaultbadger.R
import app.vaultbadger.core.now
import app.vaultbadger.ffi.FieldInfo
import app.vaultbadger.ffi.OtpCode
import app.vaultbadger.ui.ConfirmDialog
import app.vaultbadger.ui.EntryIcon
import app.vaultbadger.ui.GroupPicker
import app.vaultbadger.ui.IconAction
import app.vaultbadger.ui.Line
import app.vaultbadger.ui.MenuLine
import app.vaultbadger.ui.Onward
import app.vaultbadger.ui.PageFrame
import app.vaultbadger.ui.Panel
import app.vaultbadger.ui.RevealAction
import app.vaultbadger.ui.SaveLine
import app.vaultbadger.ui.Section
import app.vaultbadger.ui.Warning
import app.vaultbadger.ui.Words
import app.vaultbadger.ui.dateTime
import app.vaultbadger.ui.hidden
import app.vaultbadger.ui.passwordText
import app.vaultbadger.ui.rememberNewFile
import app.vaultbadger.ui.size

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

    val title = loaded?.entry?.title.orEmpty().ifEmpty { stringResource(R.string.untitled) }
    // The page begins with the title; the bar takes over once that has scrolled away.
    val header = with(LocalDensity.current) { 56.dp.roundToPx() }
    val scrolled by remember(page, header) { derivedStateOf { page.scroll.value > header } }
    // On a phone held sideways a round button would lie over the copy buttons.
    val isLow = LocalConfiguration.current.screenHeightDp < 480
    val canEdit = loaded != null && !loaded.entry.inRecycleBin
    PageFrame(
        title, app::back,
        actions = {
            if (isLow && canEdit) IconAction(R.drawable.ic_edit, stringResource(R.string.edit), onClick = page::edit)
            if (loaded != null && !loaded.entry.inRecycleBin) Star(loaded.entry.tags.any(::isFavoriteTag), page::setFavorite)
            IconAction(R.drawable.ic_lock, stringResource(R.string.lock), onClick = app::lock)
            if (loaded != null) EntryMenu(page, loaded)
        },
        bottom = { SaveLine(app) },
        floating = {
            if (!isLow && canEdit) {
                FloatingActionButton(page::edit) { Icon(painterResource(R.drawable.ic_edit), stringResource(R.string.edit)) }
            }
        },
        showsTitle = loaded != null && scrolled,
    ) { inner ->
        if (loaded != null) Column(
            Modifier.padding(top = inner.calculateTopPadding()).fillMaxSize().verticalScroll(page.scroll)
                .padding(bottom = inner.calculateBottomPadding() + 96.dp).testTag("entry_page"),
        ) { Body(page, loaded, title) }
    }
}

@Composable
private fun Star(isFavorite: Boolean, onChange: (Boolean) -> Unit) {
    val label = stringResource(if (isFavorite) R.string.favorite_remove else R.string.favorite_add)
    IconButton({ onChange(!isFavorite) }) {
        Icon(
            painterResource(if (isFavorite) R.drawable.ic_star else R.drawable.ic_star_outline), label,
            tint = if (isFavorite) MaterialTheme.colorScheme.primary else LocalContentColor.current,
        )
    }
}

@Composable
private fun Body(page: EntryPage, loaded: EntryPage.Loaded, title: String) {
    val entry = loaded.entry
    val context = LocalContext.current
    Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 8.dp, bottom = 20.dp), verticalAlignment = Alignment.CenterVertically) {
        EntryIcon(page.app, entry.title, entry.iconId, entry.customIconId, 56.dp)
        Spacer(Modifier.width(16.dp))
        Column {
            Text(title, Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
            // The top group is the database itself.
            val path = entry.groupPath.drop(1)
            if (path.isNotEmpty()) Text(
                path.joinToString(" / "), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
    entry.expiresAt?.let {
        if (it <= now()) Warning(stringResource(R.string.expired_on, dateTime(it)), Modifier.padding(bottom = 8.dp))
    }
    val fields = shownFields(entry.fields)
    val (own, standard) = fields.partition { isCustomField(it.name) }
    val (address, login) = standard.partition { it.name == URL }
    Panel {
        login.forEach { row { FieldLine(page, it) } }
        page.code?.let { code -> row { CodeLine(page, code, entry.fields.any { f -> f.name.startsWith("HmacOtp-") }) } }
        if (entry.hasPasskey) row {
            Line(
                stringResource(R.string.passkey),
                Modifier.testTag("passkey"),
                if (loaded.passkeyUser.isEmpty()) loaded.passkeySite
                else stringResource(R.string.passkey_for, loaded.passkeyUser, loaded.passkeySite),
                icon = R.drawable.ic_passkey,
            )
        }
        address.forEach { row { FieldLine(page, it) } }
    }
    Panel(title = stringResource(R.string.custom_fields)) { own.forEach { row { FieldLine(page, it) } } }
    entry.fields.firstOrNull { it.name == NOTES && it.hasValue }?.let { notes ->
        Panel(title = stringResource(R.string.notes)) {
            row {
                if (notes.isConcealed) FieldLine(page, notes)
                else SelectionContainer {
                    Text(notes.value.orEmpty(), Modifier.fillMaxWidth().padding(16.dp), style = MaterialTheme.typography.bodyLarge)
                }
            }
        }
    }
    if (entry.attachments.isNotEmpty()) {
        val save = rememberNewFile(page.app) { page.export(context, it) }
        Panel(title = stringResource(R.string.attachments)) {
            entry.attachments.forEach { file ->
                row {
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
        }
    }
    // The star at the top says that one.
    val tags = entry.tags.filterNot(::isFavoriteTag)
    if (tags.isNotEmpty()) {
        Section(stringResource(R.string.tags))
        FlowRow(Modifier.padding(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            tags.forEach { tag ->
                SuggestionChip({ page.app.push(BrowsePage(page.app, page.session, Place.Tag(tag))) }, { Text(tag) })
            }
        }
    }
    Panel(modifier = Modifier.padding(top = 24.dp)) {
        entry.expiresAt?.takeIf { it > now() }?.let { row { Line(stringResource(R.string.expires_on, dateTime(it)), icon = R.drawable.ic_clock) } }
        if (entry.historyCount > 0u) row {
            Line(
                stringResource(R.string.history), Modifier.clickable { page.app.push(HistoryPage(page.app, page.session, page.id)) },
                pluralStringResource(R.plurals.history_count, entry.historyCount.toInt(), entry.historyCount.toInt()),
                icon = R.drawable.ic_history, trailing = { Onward() },
            )
        }
    }
    Text(
        listOfNotNull(
            entry.modified?.let { stringResource(R.string.modified_on, dateTime(it)) },
            entry.created?.let { stringResource(R.string.created_on, dateTime(it)) },
        ).joinToString("\n"),
        Modifier.padding(horizontal = 20.dp, vertical = 16.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall,
    )
}

/** A value under its label. A tap anywhere copies, and the label then says so. */
@Composable
private fun ValueLine(
    page: EntryPage, key: String, label: String, onCopy: () -> Unit, modifier: Modifier = Modifier,
    actions: @Composable () -> Unit = {}, value: @Composable () -> Unit,
) = Row(
    modifier.fillMaxWidth().clickable(onClickLabel = stringResource(R.string.copy), onClick = onCopy)
        .heightIn(min = 64.dp).padding(start = 16.dp, end = 4.dp, top = 8.dp, bottom = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    val isCopied = page.copied == key
    Column(Modifier.weight(1f)) {
        val seconds = remember(isCopied) { page.app.core.settings.current.value.clipboardSeconds }
        Text(
            when {
                !isCopied -> label
                seconds > 0 -> stringResource(R.string.copied_clears, label, seconds)
                else -> stringResource(R.string.copied, label)
            },
            if (isCopied) Modifier.semantics { liveRegion = LiveRegionMode.Polite } else Modifier,
            color = if (isCopied) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.labelMedium,
        )
        value()
    }
    CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurfaceVariant) { actions() }
    IconButton(onCopy) {
        Icon(
            painterResource(if (isCopied) R.drawable.ic_done else R.drawable.ic_copy), stringResource(R.string.copy_field, label),
            tint = if (isCopied) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

/** The eye shows a hidden value. */
@Composable
private fun FieldLine(page: EntryPage, field: FieldInfo) {
    val context = LocalContext.current
    val app = if (field.isConcealed) null else appId(field.value.orEmpty())
    val label = if (app != null) stringResource(R.string.app) else standardLabel(field.name)?.let { stringResource(it) } ?: field.name
    val shown = page.shown[field.name]
    val value = if (field.isConcealed) shown else field.value.orEmpty()
    val link = if (field.name == URL && !field.isConcealed) webLink(value.orEmpty()) else null
    val hiddenText = stringResource(R.string.hidden_value)
    ValueLine(
        page, field.name, label, { page.copy(field.name, label) }, Modifier.testTag("field:${field.name}"),
        actions = {
            if (field.isConcealed) RevealAction(shown != null, label) { page.reveal(field.name) }
            if (link != null) IconAction(R.drawable.ic_open, stringResource(R.string.open_address)) {
                try {
                    context.startActivity(Intent(Intent.ACTION_VIEW, link.toUri()).addCategory(Intent.CATEGORY_BROWSABLE))
                } catch (_: ActivityNotFoundException) {
                    page.app.problem = Words(R.string.no_browser)
                }
            }
        },
    ) {
        if (value == null) {
            Text(DOTS, Modifier.semantics { contentDescription = hiddenText }, style = MaterialTheme.typography.bodyLarge, letterSpacing = 2.sp)
        } else if (field.isConcealed) {
            Text(passwordText(value), style = MaterialTheme.typography.bodyLarge.leftToRight(), fontFamily = FontFamily.Monospace)
        } else {
            val style = MaterialTheme.typography.bodyLarge
            Text(
                if (app != null) remember(app) { appName(context, app) } else value,
                style = if (field.name == USER_NAME || field.name == URL) style.leftToRight() else style.ownDirection(),
            )
        }
    }
}

/** Its name, when it is installed and the system lets us see it. The address says which app it is in any case. */
private fun appName(context: Context, id: String): String = try {
    val packages = context.packageManager
    packages.getApplicationLabel(packages.getApplicationInfo(id, 0)).toString().takeIf { it != id }?.let { "$it ($id)" } ?: id
} catch (_: PackageManager.NameNotFoundException) {
    id
}

const val DOTS = "\u2022\u2022\u2022\u2022\u2022\u2022\u2022\u2022"

@Composable
private fun CodeLine(page: EntryPage, code: OtpCode, isCounter: Boolean) {
    val label = stringResource(R.string.one_time_code)
    ValueLine(
        page, EntryPage.CODE, label, { page.copyCode(label) },
        actions = { if (!isCounter && code.period > 0u) TimeLeft(code.remaining.toInt(), code.period.toInt()) },
    ) {
        Text(
            grouped(code.code), Modifier.testTag("code"), color = MaterialTheme.colorScheme.primary,
            style = MaterialTheme.typography.headlineMedium.leftToRight(), fontWeight = FontWeight.Medium,
        )
    }
}

/** A ring that empties, with the seconds in it. */
@Composable
private fun TimeLeft(seconds: Int, period: Int) = Box(Modifier.padding(horizontal = 6.dp).size(36.dp), contentAlignment = Alignment.Center) {
    val spoken = stringResource(R.string.code_changes, seconds)
    val color = if (seconds <= LAST_SECONDS) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary
    CircularProgressIndicator(
        { seconds.toFloat() / period }, Modifier.fillMaxSize().clearAndSetSemantics { }, color,
        strokeWidth = 3.dp, trackColor = MaterialTheme.colorScheme.surfaceContainerHighest, gapSize = 0.dp,
    )
    // As large as the ring allows, whatever the text size of the phone is.
    val size = with(LocalDensity.current) { 12.dp.toSp() }
    Text(
        seconds.toString(), Modifier.testTag("countdown").semantics { contentDescription = spoken },
        color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = size, lineHeight = size, fontWeight = FontWeight.Medium,
    )
}

/** Too few to type the code in. */
private const val LAST_SECONDS = 5

/** "123456" as "123 456", "12345678" as "1234 5678". */
fun grouped(code: String): String =
    if (code.length == 6 || code.length == 8) code.take(code.length / 2) + " " + code.drop(code.length / 2) else code

private enum class Doing { MOVE, DELETE }

@Composable
private fun EntryMenu(page: EntryPage, loaded: EntryPage.Loaded) {
    var open by remember { mutableStateOf(false) }
    var doing by rememberSaveable { mutableStateOf<Doing?>(null) }
    val inBin = loaded.entry.inRecycleBin
    Box {
        IconAction(R.drawable.ic_more, stringResource(R.string.more)) { open = true }
        DropdownMenu(open, { open = false }) {
            MenuLine(stringResource(if (inBin) R.string.restore else R.string.move_entry), R.drawable.ic_folder) {
                open = false
                doing = Doing.MOVE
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
