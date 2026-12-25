package app.keepasszero.pages

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import app.keepasszero.R
import app.keepasszero.ffi.OneTimeCodeAlgorithm
import app.keepasszero.ffi.OneTimeCodeSettings
import app.keepasszero.ui.ConfirmDialog
import app.keepasszero.ui.EntryIcon
import app.keepasszero.ui.FormFrame
import app.keepasszero.ui.GeneratorSheet
import app.keepasszero.ui.Hint
import app.keepasszero.ui.IconAction
import app.keepasszero.ui.IconPicker
import app.keepasszero.ui.Line
import app.keepasszero.ui.LocalCovered
import app.keepasszero.ui.NameDialog
import app.keepasszero.ui.RevealAction
import app.keepasszero.ui.Section
import app.keepasszero.ui.StrengthLine
import app.keepasszero.ui.SwitchLine
import app.keepasszero.ui.dateTime
import app.keepasszero.ui.hidden
import app.keepasszero.ui.rememberOpenFile
import app.keepasszero.ui.size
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
    var picksIcon by remember { mutableStateOf(false) }
    var generates by remember { mutableStateOf(false) }

    Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        val label = stringResource(R.string.change_icon)
        Box(Modifier.padding(end = 12.dp).clickable(role = Role.Button) { picksIcon = true }.semantics { contentDescription = label }) {
            EntryIcon(page.app, draft.iconId.toUInt(), draft.customIconId, 56.dp)
        }
        PlainField(draft.title, R.string.title, tag = "edit_title", capital = KeyboardCapitalization.Sentences) { v -> page.update { it.copy(title = v) } }
    }
    Column(Modifier.padding(horizontal = 16.dp)) {
        PlainField(draft.userName, R.string.user_name, KeyboardType.Email, "edit_user") { v -> page.update { it.copy(userName = v) } }
        SecretField(
            draft.password, stringResource(R.string.password), "edit_password",
            extra = {
                IconAction(R.drawable.ic_dice, stringResource(R.string.generate_password)) { generates = true }
            },
        ) { v -> page.update { it.copy(password = v) } }
        StrengthLine(draft.password)
        PlainField(draft.url, R.string.address, KeyboardType.Uri, "edit_url") { v -> page.update { it.copy(url = v) } }
        OutlinedTextField(
            draft.notes, { v -> page.update { it.copy(notes = v) } }, Modifier.fillMaxWidth().padding(vertical = 4.dp),
            label = { Text(stringResource(R.string.notes)) }, minLines = 3,
            keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences),
        )
        PlainField(draft.tags, R.string.tags, hint = R.string.tags_hint) { v -> page.update { it.copy(tags = v) } }
    }
    CodePart(page, draft)
    if (page.hasPasskey) {
        val removing = !draft.keepsPasskey
        Line(
            stringResource(R.string.passkey), icon = R.drawable.ic_passkey,
            subtitle = stringResource(if (removing) R.string.passkey_removed else R.string.passkey_kept),
            trailing = {
                if (removing) TextButton({ page.update { it.copy(keepsPasskey = true) } }) { Text(stringResource(R.string.passkey_keep)) }
                else IconAction(R.drawable.ic_close, stringResource(R.string.passkey_remove)) { page.update { it.copy(keepsPasskey = false) } }
            },
        )
    }
    CustomFields(page, draft)
    Files(page, draft)
    Expiry(page, draft)

    if (picksIcon) IconPicker(page.app, page.customIcons, { picksIcon = false }) { icon, custom ->
        page.update { it.copy(iconId = icon ?: it.iconId, customIconId = custom) }
    }
    if (generates) GeneratorSheet({ generates = false }) { v -> page.update { it.copy(password = v) } }
}

@Composable
private fun PlainField(
    value: String, label: Int, type: KeyboardType = KeyboardType.Text, tag: String = "", hint: Int? = null,
    capital: KeyboardCapitalization = KeyboardCapitalization.None, onChange: (String) -> Unit,
) = OutlinedTextField(
    value, onChange, Modifier.fillMaxWidth().padding(vertical = 4.dp).testTag(tag),
    label = { Text(stringResource(label)) }, singleLine = true,
    supportingText = hint?.let { { Text(stringResource(it)) } },
    keyboardOptions = KeyboardOptions(capital, autoCorrectEnabled = type == KeyboardType.Text, keyboardType = type),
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
        textStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace),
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
    var types by remember { mutableStateOf(false) }
    var changing by remember { mutableStateOf<OneTimeCodeSettings?>(null) }
    val hasCode = draft.codeLink != null || draft.codeFields.isNotEmpty()
    Section(stringResource(R.string.one_time_code))
    if (hasCode) {
        Line(
            stringResource(if (draft.codeLink != null) R.string.code_new else R.string.code_set),
            icon = R.drawable.ic_clock,
            trailing = {
                Row {
                    val code = remember(draft.codeLink, draft.codeFields) { page.code() }
                    if (code != null) IconAction(R.drawable.ic_edit, stringResource(R.string.code_change)) { changing = code }
                    IconAction(R.drawable.ic_close, stringResource(R.string.code_remove), onClick = page::removeCode)
                }
            },
        )
    }
    Row(Modifier.padding(horizontal = 8.dp)) {
        TextButton({ page.app.scan(page::addCode) }) { Text(stringResource(R.string.scan_code)) }
        TextButton({ types = true }) { Text(stringResource(R.string.code_type)) }
    }
    changing?.let { code -> CodeDialog(code, { changing = null }, page::changeCode) }
    if (types) {
        NameDialog(
            stringResource(R.string.code_type), stringResource(R.string.add), { types = false },
            label = stringResource(R.string.code_link_or_key), hint = stringResource(R.string.code_type_hint), onDone = page::addCode,
        )
    }
}

/** The key and the options of a code: most sites use the first of each. */
@Composable
private fun CodeDialog(code: OneTimeCodeSettings, onDismiss: () -> Unit, onDone: (OneTimeCodeSettings, String) -> Unit) {
    var key by remember { mutableStateOf(code.key) }
    var changed by remember { mutableStateOf(code) }
    var period by remember { mutableStateOf(code.period.toString()) }
    val seconds = period.toUIntOrNull()?.takeIf { it in 1u..3600u }
    val kinds = listOf(6u to false, 7u to false, 8u to false, 5u to true)
        .let { if (code.digits to code.steam in it) it else it + (code.digits to code.steam) }
    AlertDialog(
        onDismiss,
        title = { Text(stringResource(R.string.code_change)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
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
private fun CustomFields(page: EditPage, draft: EntryDraft) {
    Section(stringResource(R.string.custom_fields))
    draft.fields.forEach { field ->
        key(field.key) {
            val problem = draft.problem(field)
            Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 12.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(
                        field.name, { page.nameField(field, it) }, Modifier.weight(1f),
                        label = { Text(stringResource(R.string.field_name)) }, singleLine = true,
                        isError = problem != null,
                        supportingText = problem?.let { { Text(stringResource(it.words())) } },
                    )
                    IconAction(R.drawable.ic_delete, stringResource(R.string.remove_field, field.name)) { page.removeField(field) }
                }
                if (field.isProtected) {
                    SecretField(field.value, stringResource(R.string.field_value)) { page.setField(field.copy(value = it)) }
                } else {
                    OutlinedTextField(
                        field.value, { page.setField(field.copy(value = it)) }, Modifier.fillMaxWidth().padding(vertical = 4.dp),
                        label = { Text(stringResource(R.string.field_value)) },
                    )
                }
            }
            SwitchLine(stringResource(R.string.field_protect), field.isProtected) {
                page.setField(field.copy(isProtected = it, isProtectionChosen = true))
            }
        }
    }
    TextButton(page::addField, Modifier.padding(horizontal = 8.dp)) { Text(stringResource(R.string.add_field)) }
}

private fun FieldProblem.words() = when (this) {
    FieldProblem.NO_NAME -> R.string.field_no_name
    FieldProblem.SAME_NAME -> R.string.field_same_name
    FieldProblem.RESERVED_NAME -> R.string.field_reserved_name
}

@Composable
private fun Files(page: EditPage, draft: EntryDraft) {
    val context = LocalContext.current
    val add = rememberOpenFile(page.app) { page.addFile(context, it) }
    Section(stringResource(R.string.attachments))
    draft.files.forEach { file ->
        Line(
            file.name, subtitle = file.size?.let { size(it) }, icon = R.drawable.ic_attach,
            trailing = {
                IconAction(R.drawable.ic_close, stringResource(R.string.remove_file, file.name)) {
                    page.update { d -> d.copy(files = d.files.filter { it !== file }) }
                }
            },
        )
    }
    TextButton(add, Modifier.padding(horizontal = 8.dp)) { Text(stringResource(R.string.add_file)) }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun Expiry(page: EditPage, draft: EntryDraft) {
    var picks by remember { mutableStateOf(false) }
    val expires = draft.expiresAt
    Section(stringResource(R.string.expiry))
    Line(
        if (expires == null) stringResource(R.string.never_expires) else dateTime(expires),
        Modifier.clickable { picks = true }, stringResource(R.string.expiry_hint), icon = R.drawable.ic_clock,
        trailing = {
            if (expires != null) IconAction(R.drawable.ic_close, stringResource(R.string.expiry_remove)) {
                page.update { it.copy(expiresAt = null) }
            }
        },
    )
    if (!picks) return
    val zone = ZoneId.systemDefault()
    // The picker speaks UTC days; the entry expires at the end of that day here.
    val state = rememberDatePickerState(
        (expires?.let { Instant.ofEpochSecond(it).atZone(zone).toLocalDate() } ?: LocalDate.now().plusYears(1))
            .atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
    )
    DatePickerDialog(
        { picks = false },
        confirmButton = {
            TextButton({
                picks = false
                state.selectedDateMillis?.let { day ->
                    val end = Instant.ofEpochMilli(day).atZone(ZoneOffset.UTC).toLocalDate().atTime(LocalTime.of(23, 59)).atZone(zone)
                    page.update { it.copy(expiresAt = end.toEpochSecond()) }
                }
            }) { Text(stringResource(R.string.choose)) }
        },
        dismissButton = { TextButton({ picks = false }) { Text(stringResource(R.string.cancel)) } },
    ) { DatePicker(state) }
}
