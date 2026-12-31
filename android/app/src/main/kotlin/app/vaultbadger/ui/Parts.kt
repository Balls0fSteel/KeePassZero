// The building blocks the pages share.

package app.vaultbadger.ui

import app.vaultbadger.fill.ui.ownDirection
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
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
import androidx.compose.runtime.MutableState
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.vaultbadger.R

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
    /** False while the page itself shows its title; screen readers hear it in any case. */
    showsTitle: Boolean = true,
    content: @Composable (PaddingValues) -> Unit,
) = Scaffold(
    modifier = Modifier.semantics { paneTitle = title }.imePadding(),
    topBar = {
        TopAppBar(
            title = {
                AnimatedVisibility(showsTitle, enter = fadeIn(), exit = fadeOut()) {
                    Text(title, Modifier.semantics { heading() }, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            },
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
    showsTitle: Boolean = true,
    content: @Composable ColumnScope.() -> Unit,
) = PageFrame(title, onBack, actions, backIcon, backLabel, bottom, showsTitle = showsTitle) { inner ->
    Column(
        Modifier.padding(inner).fillMaxWidth().verticalScroll(scroll).padding(bottom = 32.dp),
        content = content,
    )
}

@Composable
fun Section(text: String) = Text(
    text,
    Modifier.padding(start = 20.dp, end = 16.dp, top = 24.dp, bottom = 8.dp).semantics { heading() },
    color = MaterialTheme.colorScheme.primary,
    style = MaterialTheme.typography.titleSmall,
)

/** In the middle of a page that has nothing to show. */
@Composable
fun NothingHere(@DrawableRes icon: Int, text: String, modifier: Modifier = Modifier) = Column(
    modifier.fillMaxWidth().padding(32.dp), horizontalAlignment = Alignment.CenterHorizontally,
) {
    Box(
        Modifier.size(72.dp).clip(CircleShape).background(MaterialTheme.colorScheme.surfaceContainer), contentAlignment = Alignment.Center,
    ) { Glyph(icon, Modifier.size(32.dp)) }
    Spacer(Modifier.height(16.dp))
    Text(
        text, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyLarge,
    )
}

@Composable
fun Hint(text: String, modifier: Modifier = Modifier) = Text(
    text,
    modifier.padding(horizontal = 20.dp, vertical = 8.dp),
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    style = MaterialTheme.typography.bodyMedium,
)

@Composable
fun Warning(text: String, modifier: Modifier = Modifier) = Row(
    modifier.padding(horizontal = 16.dp, vertical = 8.dp).fillMaxWidth().clip(RoundedCornerShape(OUTER))
        .background(MaterialTheme.colorScheme.errorContainer).padding(16.dp).semantics { liveRegion = LiveRegionMode.Polite },
    verticalAlignment = Alignment.CenterVertically,
) {
    val ink = MaterialTheme.colorScheme.onErrorContainer
    Glyph(R.drawable.ic_warning, tint = ink)
    Spacer(Modifier.width(12.dp))
    Text(text, color = ink, style = MaterialTheme.typography.bodyMedium)
}

private val OUTER = 20.dp
private val INNER = 4.dp

/** One row of a quiet block; its neighbours sit close to it and the outer corners are round. */
@Composable
fun PanelRow(isFirst: Boolean, isLast: Boolean, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val top = if (isFirst) OUTER else INNER
    val bottom = if (isLast) OUTER else INNER
    Box(
        modifier.padding(start = 16.dp, end = 16.dp, top = if (isFirst) 0.dp else 2.dp).fillMaxWidth()
            .clip(RoundedCornerShape(top, top, bottom, bottom)).background(MaterialTheme.colorScheme.surfaceContainer),
    ) { content() }
}

class PanelRows {
    internal val all = mutableListOf<@Composable () -> Unit>()

    fun row(content: @Composable () -> Unit) {
        all += content
    }
}

/** What belongs together, as one block. Without rows there is nothing, not even the title. */
@Composable
fun Panel(modifier: Modifier = Modifier, title: String? = null, build: PanelRows.() -> Unit) {
    val rows = PanelRows().apply(build).all
    if (rows.isEmpty()) return
    if (title != null) Section(title)
    Column(modifier) {
        rows.forEachIndexed { index, row -> PanelRow(index == 0, index == rows.lastIndex, content = row) }
    }
}

/** The same block inside a long list. */
fun <T> LazyListScope.panel(all: List<T>, key: (T) -> Any, type: Any? = null, row: @Composable (T) -> Unit) =
    itemsIndexed(all, { _, one -> key(one) }, { _, _ -> type }) { index, one ->
        PanelRow(index == 0, index == all.lastIndex) { row(one) }
    }

/** What a button says, after its picture. */
@Composable
fun ButtonLabel(@DrawableRes icon: Int, @StringRes text: Int) {
    Glyph(icon, Modifier.size(20.dp), LocalContentColor.current)
    Spacer(Modifier.width(8.dp))
    Text(stringResource(text))
}

/** Leads to another page. */
@Composable
fun Onward() = Glyph(R.drawable.ic_chevron_right)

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
    strong: Boolean = false,
) = Row(
    modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 16.dp, vertical = 8.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    if (leading != null) {
        leading()
        Spacer(Modifier.width(16.dp))
    }
    Column(Modifier.weight(1f)) {
        Text(
            title, style = MaterialTheme.typography.bodyLarge, fontWeight = if (strong) FontWeight.Medium else null,
            maxLines = maxLines, overflow = TextOverflow.Ellipsis,
        )
        if (!subtitle.isNullOrEmpty()) {
            Text(
                subtitle, color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium.ownDirection(), maxLines = maxLines, overflow = TextOverflow.Ellipsis,
            )
        }
    }
    if (trailing != null) {
        Spacer(Modifier.width(8.dp))
        trailing()
    }
}

@Composable
fun SwitchLine(
    title: String, checked: Boolean, subtitle: String? = null, enabled: Boolean = true, @DrawableRes icon: Int? = null,
    onChange: (Boolean) -> Unit,
) =
    Line(
        title,
        Modifier.toggleable(checked, enabled = enabled, role = Role.Switch, onValueChange = onChange),
        subtitle, icon,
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
    label: String = stringResource(R.string.name), hint: String? = null,
    // For a secret: a state the page holds, which is not written into what Android saves.
    typed: MutableState<String> = rememberSaveable { mutableStateOf(initial) }, onDone: (String) -> Unit,
) {
    var text by typed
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
