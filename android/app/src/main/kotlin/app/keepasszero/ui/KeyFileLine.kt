package app.keepasszero.ui

import android.net.Uri
import androidx.compose.foundation.clickable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.keepasszero.AppModel
import app.keepasszero.R
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Picks, shows and removes a key file. */
@Composable
fun KeyFileLine(app: AppModel, chosen: Uri?, enabled: Boolean = true, onChange: (Uri?) -> Unit) {
    val context = LocalContext.current
    val pick = rememberOpenFile(app, onChange)
    val name by produceState("", chosen) {
        value = if (chosen == null) "" else withContext(Dispatchers.IO) { fileName(context, chosen) }
    }
    Line(
        stringResource(R.string.key_file),
        Modifier.clickable(enabled, onClick = pick),
        if (chosen == null) stringResource(R.string.key_file_none) else name.ifEmpty { stringResource(R.string.key_file_chosen) },
        icon = R.drawable.ic_key,
        trailing = {
            if (chosen != null) {
                IconAction(R.drawable.ic_close, stringResource(R.string.key_file_remove), enabled = enabled) { onChange(null) }
            }
        },
    )
}
