package app.vaultbadger.pages

import androidx.compose.material3.LocalTextStyle
import app.vaultbadger.fill.ui.ownDirection
import app.vaultbadger.fill.ui.leftToRight
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import app.vaultbadger.R
import app.vaultbadger.core.now
import app.vaultbadger.ffi.OneTimeCodeAlgorithm
import app.vaultbadger.ffi.OneTimeCodeSettings
import app.vaultbadger.ui.Generator
import app.vaultbadger.ui.ButtonLabel
import app.vaultbadger.ui.ConfirmDialog
import app.vaultbadger.ui.EntryIcon
import app.vaultbadger.ui.FormFrame
import app.vaultbadger.ui.GeneratorSheet
import app.vaultbadger.ui.Glyph
import app.vaultbadger.ui.IconAction
import app.vaultbadger.ui.IconPicker
import app.vaultbadger.ui.Line
import app.vaultbadger.ui.LocalCovered
import app.vaultbadger.ui.NameDialog
import app.vaultbadger.ui.Panel
import app.vaultbadger.ui.RevealAction
import app.vaultbadger.ui.StrengthLine
import app.vaultbadger.ui.SwitchLine
import app.vaultbadger.ui.dateTime
import app.vaultbadger.ui.hidden
import app.vaultbadger.ui.rememberOpenFile
import app.vaultbadger.ui.size
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZoneOffset

@Composable
fun EditScreen(page: EditPage) {
    val draft = page.draft
    FormFrame(
        stringResource(if (page.entryId == null) R.string.new_entry else R.string.edit_entry),
        page.app::back,
        backIcon = R.drawable.ic_close, backLabel = stringResource(R.string.cancel),
        actions = {
            if (page.working) CircularProgressIndicator(Modifier.padding(12.dp))
            else Button(page::save, Modifier.padding(end = 8.dp), enabled = draft?.isValid == true) { Text(stringResource(R.string.save)) }
        },
    ) { if (draft != null) Form(page, draft) }
    if (page.asksToLeave) {
        ConfirmDialog(
            stringResource(R.string.discard_title), stringResource(R.string.discard_text), stringResource(R.string.discard),
            { page.asksToLeave = false }, dismiss = stringResource(R.string.keep_editing), dangerous = true, onConfirm = page::discard,
        )
    }
}

@Composable
private fun Form(page: EditPage, draft: EntryDraft) {
    var picksIcon by rememberSaveable { mutableStateOf(false) }
    var picksDay by rememberSaveable { mutableStateOf(false) }

    Row(Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        val label = stringResource(R.string.change_icon)
        Box(
            Modifier.padding(end = 12.dp).size(62.dp).clickable(role = Role.Button) { picksIcon = true }.semantics { contentDescription = label },
        ) {
            EntryIcon(page.app, draft.title, draft.iconId.toUInt(), draft.customIconId, 56.dp)
            Box(
                Modifier.align(Alignment.BottomEnd).size(24.dp).clip(CircleShape).background(MaterialTheme.colorScheme.surface).padding(2.dp)
                    .clip(CircleShape).background(MaterialTheme.colorScheme.primary),
                contentAlignment = Alignment.Center,
            ) { Glyph(R.drawable.ic_edit, Modifier.size(12.dp), MaterialTheme.colorScheme.onPrimary) }
        }
        PlainField(draft.title, R.string.title, tag = "edit_title", capital = KeyboardCapitalization.Sentences) { v -> page.update { it.copy(title = v) } }
    }
    Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp)) {
        PlainField(draft.userName, R.string.user_name, KeyboardType.Email, "edit_user") { v -> page.update { it.copy(userName = v) } }
        SecretField(
            draft.password, stringResource(R.string.password), "edit_password",
            extra = {
                IconAction(R.drawable.ic_dice, stringResource(R.string.generate_password)) { page.generator = Generator() }
            },
        ) { v -> page.update { it.copy(password = v) } }
        StrengthLine(draft.password, Modifier.padding(bottom = 8.dp))
        PlainField(draft.url, R.string.address, KeyboardType.Uri, "edit_url") { v -> page.update { it.copy(url = v) } }
    }
    CodePart(page, draft)
    if (page.hasPasskey) Panel(title = stringResource(R.string.passkey)) {
        row {
            val removing = !draft.keepsPasskey
            Line(
                stringResource(if (removing) R.string.passkey_removed_title else R.string.passkey_there), icon = R.drawable.ic_passkey,
                subtitle = stringResource(if (removing) R.string.passkey_removed else R.string.passkey_kept),
                trailing = {
                    if (removing) TextButton({ page.update { it.copy(keepsPasskey = true) } }) { Text(stringResource(R.string.passkey_keep)) }
                    else IconAction(R.drawable.ic_delete, stringResource(R.string.passkey_remove)) { page.update { it.copy(keepsPasskey = false) } }
                },
            )
        }
    }
    CustomFields(page, draft)
    Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 24.dp)) {
        OutlinedTextField(
            draft.notes, { v -> page.update { it.copy(notes = v) } }, Modifier.fillMaxWidth().padding(vertical = 4.dp),
            label = { Text(stringResource(R.string.notes)) }, minLines = 3,
            keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
        )
        PlainField(draft.tags, R.string.tags, hint = R.string.tags_hint) { v -> page.update { it.copy(tags = v) } }
    }
    Files(page, draft)
    if (draft.expiresAt != null) Expiry(page, draft.expiresAt) { picksDay = true }
    // What most entries do without takes one line each until it is wanted.
    val context = LocalContext.current
    val addFile = rememberOpenFile(page.app) { page.addFile(context, it) }
    Panel(modifier = Modifier.padding(top = 24.dp)) {
        row { Line(stringResource(R.string.add_field), Modifier.clickable(onClick = page::addField), icon = R.drawable.ic_add) }
        row { Line(stringResource(R.string.add_file), Modifier.clickable(onClick = addFile), icon = R.drawable.ic_attach) }
        if (draft.expiresAt == null) row {
            Line(stringResource(R.string.add_expiry), Modifier.clickable { picksDay = true }, icon = R.drawable.ic_clock)
        }
    }

    if (picksDay) DayPicker(draft.expiresAt, { picksDay = false }) { day -> page.update { it.copy(expiresAt = day) } }
    if (picksIcon) IconPicker(page.app, page.customIcons, draft.title, { picksIcon = false }) { icon, custom ->
        page.update { it.copy(iconId = icon ?: it.iconId, customIconId = custom) }
    }
    page.generator?.let { GeneratorSheet(it, { page.generator = null }) { v -> page.update { d -> d.copy(password = v) } } }
}

@Composable
private fun PlainField(
    value: String, label: Int, type: KeyboardType = KeyboardType.Text, tag: String = "", hint: Int? = null,
    capital: KeyboardCapitalization = KeyboardCapitalization.None, onChange: (String) -> Unit,
) = OutlinedTextField(
    value, onChange, Modifier.fillMaxWidth().padding(vertical = 4.dp).testTag(tag),
    label = { Text(stringResource(label)) }, singleLine = true,
    supportingText = hint?.let { { Text(stringResource(it)) } },
    keyboardOptions = KeyboardOptions(capital, autoCorrectEnabled = type == KeyboardType.Text, keyboardType = type, imeAction = ImeAction.Next),
    // The user name and the address.
    textStyle = if (type == KeyboardType.Email || type == KeyboardType.Uri) LocalTextStyle.current.leftToRight() else LocalTextStyle.current,
)

@Composable
private fun SecretField(
    value: String, label: String, tag: String = "", extra: @Composable () -> Unit = {}, onChange: (String) -> Unit,
) {
    var shown by remember { mutableStateOf(false) }
    OutlinedTextField(
        value, onChange, Modifier.fillMaxWidth().padding(vertical = 4.dp).testTag(tag),
        label = { Text(label) }, singleLine = true,
        visualTransformation = if (shown && !LocalCovered.current) VisualTransformation.None else hidden,
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password),
        textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace).leftToRight(),
        trailingIcon = {
            Row {
                RevealAction(shown, label) { shown = !shown }
                extra()
            }
        },
    )
}

@Composable
private fun CodePart(page: EditPage, draft: EntryDraft) {
    var types by rememberSaveable { mutableStateOf(false) }
    val hasCode = draft.codeLink != null || draft.codeFields.isNotEmpty()
    var replaces by rememberSaveable { mutableStateOf(false) }
    // What is there now. A code of a kind we do not make can only be replaced.
    val code = remember(draft.codeLink, draft.codeFields) { page.code() }
    Panel(title = stringResource(R.string.one_time_code)) {
        if (hasCode) row {
            Column {
                Line(
                    stringResource(if (draft.codeLink != null) R.string.code_new else R.string.code_set),
                    subtitle = code?.facts(), icon = R.drawable.ic_clock,
                )
                Actions {
                    val change = stringResource(R.string.code_change)
                    val remove = stringResource(R.string.code_remove)
                    TextButton({ if (code != null) page.codeForm = CodeForm(code) else replaces = true }, Modifier.semantics { contentDescription = change }) {
                        Text(stringResource(R.string.change))
                    }
                    TextButton(page::removeCode, Modifier.semantics { contentDescription = remove }) {
                        Text(stringResource(R.string.remove), color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }
        if (!hasCode || replaces) row {
            Actions(Modifier.padding(top = 8.dp)) {
                TextButton({ page.app.scan(page::addCode) }) { ButtonLabel(R.drawable.ic_scan, R.string.scan_code) }
                TextButton({
                    page.typedCode.value = ""
                    types = true
                }) { ButtonLabel(R.drawable.ic_key, R.string.code_type) }
            }
        }
    }
    page.codeForm?.let { form ->
        CodeDialog(form, { page.codeForm = null }, {
            page.codeForm = null
            page.app.scan(page::addCode)
        }, page::changeCode)
    }
    if (types) {
        NameDialog(
            stringResource(R.string.code_type), stringResource(R.string.add), { types = false },
            label = stringResource(R.string.code_link_or_key), hint = stringResource(R.string.code_type_hint), typed = page.typedCode, onDone = page::addCode,
        )
    }
}

/** "6 digits, every 30 seconds" */
@Composable
private fun OneTimeCodeSettings.facts(): String {
    val every = pluralStringResource(R.plurals.code_every, period.toInt(), period.toInt())
    return if (steam) stringResource(R.string.code_steam) + ", " + every
    else pluralStringResource(R.plurals.code_facts, digits.toInt(), digits.toInt(), every)
}

@Composable
private fun Actions(modifier: Modifier = Modifier, content: @Composable () -> Unit) = FlowRow(
    modifier.fillMaxWidth().padding(start = 8.dp, end = 8.dp, bottom = 8.dp), horizontalArrangement = Arrangement.spacedBy(4.dp),
) { content() }

/** The key and the options of a code: most sites use the first of each. */
@Composable
private fun CodeDialog(
    form: CodeForm, onDismiss: () -> Unit, onScan: () -> Unit, onDone: (OneTimeCodeSettings, String) -> Unit,
) {
    val code = form.old
    var key by form::key
    var changed by form::changed
    var period by form::period
    val seconds = period.toUIntOrNull()?.takeIf { it in 1u..3600u }
    val kinds = listOf(6u to false, 7u to false, 8u to false, 5u to true)
        .let { if (code.digits to code.steam in it) it else it + (code.digits to code.steam) }
    AlertDialog(
        onDismiss,
        title = { Text(stringResource(R.string.code_change)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                TextButton(onScan) { ButtonLabel(R.drawable.ic_scan, R.string.code_scan_new) }
                SecretField(key, stringResource(R.string.code_key)) { key = it }
                Text(stringResource(R.string.code_digits), Modifier.padding(top = 12.dp, bottom = 4.dp))
                Choices(kinds, changed.digits to changed.steam, { (digits, steam) ->
                    if (steam) stringResource(R.string.code_steam) else digits.toString()
                }) { (digits, steam) -> changed = changed.copy(digits = digits, steam = steam) }
                Text(stringResource(R.string.code_algorithm), Modifier.padding(top = 12.dp, bottom = 4.dp))
                Choices(OneTimeCodeAlgorithm.entries, changed.algorithm, { "SHA-" + it.name.removePrefix("SHA") }) {
                    changed = changed.copy(algorithm = it)
                }
                OutlinedTextField(
                    period, { period = it.take(4) }, Modifier.fillMaxWidth().padding(top = 12.dp),
                    label = { Text(stringResource(R.string.code_period)) }, singleLine = true, isError = seconds == null,
                    supportingText = if (seconds == null) ({ Text(stringResource(R.string.code_period_range)) }) else null,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                )
            }
        },
        confirmButton = {
            TextButton({
                onDismiss()
                onDone(changed.copy(period = seconds ?: code.period), key.trim())
            }, enabled = seconds != null && key.isNotBlank()) { Text(stringResource(R.string.apply)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun <T> Choices(all: List<T>, chosen: T, name: @Composable (T) -> String, onPick: (T) -> Unit) =
    SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
        all.forEachIndexed { index, one ->
            SegmentedButton(one == chosen, { onPick(one) }, SegmentedButtonDefaults.itemShape(index, all.size), icon = {}) {
                Text(name(one), maxLines = 1)
            }
        }
    }

@Composable
private fun CustomFields(page: EditPage, draft: EntryDraft) = Panel(title = stringResource(R.string.custom_fields)) {
    draft.fields.forEach { field -> row { key(field.key) { CustomField(page, field, draft.problem(field)) } } }
}

@Composable
private fun CustomField(page: EditPage, field: FieldDraft, problem: FieldProblem?) = Column(Modifier.padding(bottom = 4.dp)) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        if (page.newField == field.key) {
            page.newField = null
            focus.requestFocus()
        }
    }
    Column(Modifier.padding(start = 16.dp, end = 8.dp, top = 8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                field.name, { page.nameField(field, it) }, Modifier.weight(1f).focusRequester(focus),
                label = { Text(stringResource(R.string.field_name)) }, singleLine = true,
                isError = problem != null && field.name.isNotEmpty(),
                supportingText = problem?.let { { Text(stringResource(it.words())) } },
                keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = ImeAction.Next),
            )
            IconAction(R.drawable.ic_delete, stringResource(R.string.remove_field, field.name)) { page.removeField(field) }
        }
        Column(Modifier.padding(end = 8.dp)) {
            if (field.isProtected) {
                SecretField(field.value, stringResource(R.string.field_value)) { page.setField(field.copy(value = it)) }
            } else {
                OutlinedTextField(
                    field.value, { page.setField(field.copy(value = it)) }, Modifier.fillMaxWidth().padding(vertical = 4.dp),
                    label = { Text(stringResource(R.string.field_value)) },
                    textStyle = LocalTextStyle.current.ownDirection(),
                )
            }
        }
    }
    SwitchLine(stringResource(R.string.field_protect), field.isProtected) {
        page.setField(field.copy(isProtected = it, isProtectionChosen = true))
    }
}

private fun FieldProblem.words() = when (this) {
    FieldProblem.NO_NAME -> R.string.field_no_name
    FieldProblem.SAME_NAME -> R.string.field_same_name
    FieldProblem.RESERVED_NAME -> R.string.field_reserved_name
}

@Composable
private fun Files(page: EditPage, draft: EntryDraft) = Panel(title = stringResource(R.string.attachments)) {
    draft.files.forEach { file ->
        row {
            Line(
                file.name, subtitle = file.size?.let { size(it) }, icon = R.drawable.ic_attach,
                trailing = {
                    IconAction(R.drawable.ic_delete, stringResource(R.string.remove_file, file.name)) {
                        page.update { d -> d.copy(files = d.files.filter { it !== file }) }
                    }
                },
            )
        }
    }
}

@Composable
private fun Expiry(page: EditPage, expires: Long, onPick: () -> Unit) = Panel(title = stringResource(R.string.expiry)) {
    row {
        Line(
            dateTime(expires), Modifier.clickable(onClick = onPick), stringResource(R.string.expiry_hint), icon = R.drawable.ic_clock,
            trailing = {
                IconAction(R.drawable.ic_delete, stringResource(R.string.expiry_remove)) { page.update { it.copy(expiresAt = null) } }
            },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DayPicker(expires: Long?, onDismiss: () -> Unit, onPick: (Long) -> Unit) {
    val zone = ZoneId.systemDefault()
    // The picker speaks UTC days; the entry expires at the end of that day here.
    val state = rememberDatePickerState(
        (expires?.let { Instant.ofEpochSecond(it).atZone(zone).toLocalDate() } ?: LocalDate.now().plusYears(1))
            .atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
    )
    DatePickerDialog(
        onDismiss,
        confirmButton = {
            TextButton({
                onDismiss()
                state.selectedDateMillis?.let { day ->
                    val end = Instant.ofEpochMilli(day).atZone(ZoneOffset.UTC).toLocalDate().atTime(LocalTime.of(23, 59)).atZone(zone)
                    onPick(end.toEpochSecond())
                }
            }) { Text(stringResource(R.string.choose)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    ) { DatePicker(state) }
}
