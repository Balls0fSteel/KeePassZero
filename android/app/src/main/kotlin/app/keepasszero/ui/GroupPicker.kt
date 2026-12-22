package app.keepasszero.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.keepasszero.R
import app.keepasszero.ffi.GroupInfo

/** Every group as an indented list. [without] and its subgroups are left out. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GroupPicker(title: String, groups: List<GroupInfo>, without: GroupInfo? = null, onDismiss: () -> Unit, onPick: (String) -> Unit) {
    val offered = targets(groups, without)
    ModalBottomSheet(onDismiss) {
        Column {
            Section(title)
            LazyColumn {
                items(offered, { it.id }) { group ->
                    Line(
                        group.name.ifEmpty { "/" },
                        Modifier.clickable { onDismiss(); onPick(group.id) },
                        leading = {
                            Spacer(Modifier.width((group.depth.toInt().coerceAtMost(8) * 16).dp))
                            Glyph(R.drawable.ic_folder)
                        },
                    )
                }
            }
        }
    }
}

/** Where an entry or [moved] itself can go: not into the recycle bin, nor into itself. */
fun targets(groups: List<GroupInfo>, moved: GroupInfo? = null): List<GroupInfo> {
    val out = HashSet<String>()
    moved?.let { out += it.id }
    // Tree order: a parent comes before its children.
    groups.forEach { if (it.parentId in out) out += it.id }
    return groups.filter { it.id !in out && !it.isRecycleBin && !it.inRecycleBin }
}
