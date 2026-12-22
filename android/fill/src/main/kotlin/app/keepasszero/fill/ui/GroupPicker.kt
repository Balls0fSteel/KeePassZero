package app.keepasszero.fill.ui

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuAnchorType
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.keepasszero.ffi.Vault
import app.keepasszero.fill.R

internal data class GroupChoice(val id: String, val path: String)

/** Groups a new entry can go to, the root group first. */
internal fun groupChoices(vault: Vault): List<GroupChoice> =
    vault.groups().filter { !it.isRecycleBin && !it.inRecycleBin }
        .map { GroupChoice(it.id, it.path.joinToString(" › ")) }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun GroupPicker(
    groups: List<GroupChoice>,
    selected: GroupChoice?,
    enabled: Boolean,
    onSelect: (GroupChoice) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(open, { open = it && enabled }) {
        OutlinedTextField(
            selected?.path ?: "",
            {},
            Modifier.fillMaxWidth().menuAnchor(ExposedDropdownMenuAnchorType.PrimaryNotEditable, enabled),
            enabled = enabled,
            readOnly = true,
            singleLine = true,
            label = { Text(stringResource(R.string.fill_group)) },
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(open) },
        )
        ExposedDropdownMenu(open, { open = false }) {
            groups.forEach { group ->
                DropdownMenuItem({ Text(group.path) }, {
                    open = false
                    onSelect(group)
                })
            }
        }
    }
}
