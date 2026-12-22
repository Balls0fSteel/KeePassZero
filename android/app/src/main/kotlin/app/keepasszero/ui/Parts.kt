// The building blocks the pages share.

package app.keepasszero.ui

import androidx.annotation.DrawableRes
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.keepasszero.R

@Composable
fun Glyph(@DrawableRes id: Int, modifier: Modifier = Modifier, tint: Color = MaterialTheme.colorScheme.onSurfaceVariant) =
    Icon(painterResource(id), null, modifier.size(24.dp), tint)

/** A button that is only a picture; [label] is what TalkBack says. */
@Composable
fun IconAction(@DrawableRes id: Int, label: String, modifier: Modifier = Modifier, enabled: Boolean = true, onClick: () -> Unit) =
    IconButton(onClick, modifier, enabled) { Icon(painterResource(id), label) }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PageFrame(
    title: String,
    onBack: (() -> Unit)?,
    actions: @Composable RowScope.() -> Unit = {},
    backIcon: Int = R.drawable.ic_arrow_back,
    backLabel: String = stringResource(R.string.back),
    bottom: @Composable () -> Unit = {},
    floating: @Composable () -> Unit = {},
    content: @Composable (PaddingValues) -> Unit,
) = Scaffold(
    modifier = Modifier.semantics { paneTitle = title }.imePadding(),
    topBar = {
        TopAppBar(
            title = { Text(title, Modifier.semantics { heading() }, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            navigationIcon = { if (onBack != null) IconAction(backIcon, backLabel, onClick = onBack) },
            actions = actions,
        )
    },
    bottomBar = bottom,
    floatingActionButton = floating,
    content = content,
)

/** A page that is one scrolling column. */
@Composable
fun FormFrame(
    title: String,
    onBack: () -> Unit,
    actions: @Composable RowScope.() -> Unit = {},
    backIcon: Int = R.drawable.ic_arrow_back,
    backLabel: String = stringResource(R.string.back),
    bottom: @Composable () -> Unit = {},
    scroll: ScrollState = rememberScrollState(),
    content: @Composable ColumnScope.() -> Unit,
) = PageFrame(title, onBack, actions, backIcon, backLabel, bottom) { inner ->
    Column(
        Modifier.padding(inner).fillMaxWidth().verticalScroll(scroll).padding(bottom = 32.dp),
        content = content,
    )
}

@Composable
fun Section(text: String) = Text(
    text,
    Modifier.padding(start = 16.dp, end = 16.dp, top = 24.dp, bottom = 8.dp).semantics { heading() },
    color = MaterialTheme.colorScheme.primary,
    style = MaterialTheme.typography.titleSmall,
)

@Composable
fun Hint(text: String, modifier: Modifier = Modifier) = Text(
    text,
    modifier.padding(horizontal = 16.dp, vertical = 4.dp),
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    style = MaterialTheme.typography.bodyMedium,
)

@Composable
fun Warning(text: String, modifier: Modifier = Modifier) = Row(
    modifier.padding(horizontal = 16.dp, vertical = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Glyph(R.drawable.ic_warning, tint = MaterialTheme.colorScheme.error)
    Spacer(Modifier.width(12.dp))
    Text(text, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
}

/** One line of a list: a picture, a title, a second line and something at the end. */
@Composable
fun Line(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    @DrawableRes icon: Int? = null,
    leading: (@Composable () -> Unit)? = icon?.let { { Glyph(it) } },
    trailing: (@Composable () -> Unit)? = null,
    maxLines: Int = Int.MAX_VALUE,
) = Row(
    modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 16.dp, vertical = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    if (leading != null) {
        leading()
        Spacer(Modifier.width(16.dp))
    }
    Column(Modifier.weight(1f)) {
        Text(title, style = MaterialTheme.typography.bodyLarge, maxLines = maxLines, overflow = TextOverflow.Ellipsis)
        if (!subtitle.isNullOrEmpty()) {
            Text(
                subtitle, color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium, maxLines = maxLines, overflow = TextOverflow.Ellipsis,
            )
        }
    }
    if (trailing != null) {
        Spacer(Modifier.width(8.dp))
        trailing()
    }
}

@Composable
fun SwitchLine(title: String, checked: Boolean, subtitle: String? = null, enabled: Boolean = true, onChange: (Boolean) -> Unit) =
    Line(
        title,
        Modifier.toggleable(checked, enabled = enabled, role = Role.Switch, onValueChange = onChange),
        subtitle,
        trailing = { Switch(checked, null, enabled = enabled) },
    )

/** Shows the chosen value; a tap opens the list. */
@Composable
fun <T> ChoiceLine(title: String, options: List<Pair<T, String>>, chosen: T, enabled: Boolean = true, onChoose: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Line(
        title,
        Modifier.clickable(enabled, role = Role.DropdownList) { open = true },
        options.firstOrNull { it.first == chosen }?.second ?: chosen.toString(),
    )
    if (open) {
        AlertDialog(
            onDismissRequest = { open = false },
            title = { Text(title) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    options.forEach { (value, label) ->
                        Row(
                            Modifier.fillMaxWidth().heightIn(min = 48.dp).selectable(value == chosen, role = Role.RadioButton) {
                                open = false
                                onChoose(value)
                            },
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RadioButton(value == chosen, null)
                            Spacer(Modifier.width(12.dp))
                            Text(label, style = MaterialTheme.typography.bodyLarge)
                        }
                    }
                }
            },
            confirmButton = { TextButton({ open = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

@Composable
fun MenuLine(text: String, @DrawableRes icon: Int? = null, enabled: Boolean = true, onClick: () -> Unit) =
    DropdownMenuItem(
        text = { Text(text) },
        onClick = onClick,
        enabled = enabled,
        leadingIcon = icon?.let { { Icon(painterResource(it), null) } },
    )

@Composable
fun ConfirmDialog(
    title: String, text: String, confirm: String, onDismiss: () -> Unit,
    dismiss: String = stringResource(R.string.cancel), dangerous: Boolean = false, onConfirm: () -> Unit,
) = AlertDialog(
    onDismissRequest = onDismiss,
    title = { Text(title) },
    text = { Text(text) },
    confirmButton = {
        TextButton({ onDismiss(); onConfirm() }) {
            Text(confirm, color = if (dangerous) MaterialTheme.colorScheme.error else Color.Unspecified)
        }
    },
    dismissButton = { TextButton(onDismiss) { Text(dismiss) } },
)

/** Asks for one line of text. */
@Composable
fun NameDialog(
    title: String, confirm: String, onDismiss: () -> Unit, initial: String = "",
    label: String = stringResource(R.string.name), hint: String? = null, onDone: (String) -> Unit,
) {
    var text by remember { mutableStateOf(initial) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column {
                if (hint != null) Text(hint, Modifier.padding(bottom = 12.dp))
                OutlinedTextField(text, { text = it }, Modifier.fillMaxWidth().focusRequester(focus), label = { Text(label) }, singleLine = true)
            }
        },
        confirmButton = {
            TextButton({ onDismiss(); onDone(text.trim()) }, enabled = text.isNotBlank()) { Text(confirm) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
