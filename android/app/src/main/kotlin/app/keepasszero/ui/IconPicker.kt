package app.keepasszero.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.ffi.CustomIconInfo

/** [onPick] gets a standard icon, or null and the id of one of the database's own. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun IconPicker(app: AppModel, custom: List<CustomIconInfo>, title: String, onDismiss: () -> Unit, onPick: (Int?, String?) -> Unit) =
    ModalBottomSheet(onDismiss) {
        LazyVerticalGrid(GridCells.Adaptive(64.dp), contentPadding = PaddingValues(16.dp)) {
            items(custom, { it.id }) { icon ->
                Choice(icon.name ?: stringResource(R.string.custom_icon), { onDismiss(); onPick(null, icon.id) }) {
                    EntryIcon(app, title, 0u, icon.id, 48.dp)
                }
            }
            items(standardIcons.indices.distinctBy { standardIcons[it] }) { id ->
                Choice(stringResource(R.string.icon_number, id), { onDismiss(); onPick(id, null) }) {
                    EntryIcon(app, title, id.toUInt(), null, 48.dp)
                }
            }
        }
    }

@Composable
private fun Choice(label: String, onClick: () -> Unit, content: @Composable () -> Unit) = Box(
    Modifier.clickable(onClick = onClick).semantics { contentDescription = label }.padding(8.dp),
    contentAlignment = Alignment.Center,
) { content() }
