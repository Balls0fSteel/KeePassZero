package app.vaultbadger.ui

import android.content.Context
import android.net.Uri
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.vaultbadger.AppModel
import app.vaultbadger.R
import app.vaultbadger.ffi.VaultException
import app.vaultbadger.ffi.newKeyFile
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Picks, shows and removes a key file. */
@Composable
fun KeyFileLine(app: AppModel, chosen: Uri?, enabled: Boolean = true, onChange: (Uri?) -> Unit) {
    val context = LocalContext.current
    val pick = rememberOpenFile(app, onPicked = onChange)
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

/** The key file of a form that sets the master key: one the user has, or a new one. */
class KeyFileChoice(private val app: AppModel, private val scope: CoroutineScope, first: Uri? = null) {
    var file by mutableStateOf(first)
        private set

    /** Made here, so the user must hear what it means. */
    var isNew by mutableStateOf(false)
        private set
    var working by mutableStateOf(false)
        private set

    /** The system lets the app read it for now; the core keeps that right once a database uses it. */
    fun choose(uri: Uri?) {
        file = uri
        isNew = false
    }

    /** The new key counts only once its file was read back; until then the choice stays as it was. */
    fun make(context: Context, to: Uri) {
        if (working) return
        working = true
        scope.launch {
            // Never cut off half way, also when a lock closes the page: then the file is of no use, but whole.
            val made = withContext(NonCancellable) {
                try {
                    val key = newKeyFile()
                    try {
                        writeNewFile(context, to, key)
                    } finally {
                        key.fill(0)
                    }
                } catch (_: VaultException) {
                    NewFile.FAILED
                }
            }
            ensureActive()
            working = false
            when (made) {
                NewFile.SAVED -> {
                    choose(to)
                    isNew = true
                }
                NewFile.NOT_EMPTY -> app.problem = Words(R.string.file_not_empty)
                NewFile.FAILED -> app.problem = Words(R.string.key_file_not_made)
            }
        }
    }
}

/** [newName] is what a new key file is called unless the user names it. */
@Composable
fun KeyFileForm(app: AppModel, choice: KeyFileChoice, newName: String, enabled: Boolean) {
    val context = LocalContext.current
    var asks by rememberSaveable { mutableStateOf(false) }
    val place = rememberNewFile(app) { choice.make(context.applicationContext, it) }
    val free = enabled && !choice.working
    Panel(modifier = Modifier.padding(top = 8.dp)) {
        row { KeyFileLine(app, choice.file, free) { choice.choose(it) } }
        if (!choice.isNew) row {
            Line(
                stringResource(R.string.key_file_new), Modifier.clickable(free) { asks = true },
                stringResource(if (choice.working) R.string.key_file_saving else R.string.key_file_new_hint), icon = R.drawable.ic_add,
            )
        }
    }
    if (choice.isNew) Warning(stringResource(R.string.key_file_made))
    if (asks) ConfirmDialog(
        stringResource(R.string.key_file_new_title), stringResource(R.string.key_file_new_text),
        stringResource(R.string.choose_place), { asks = false },
    ) { place(newName) }
}

/** The key file would be the whole key. */
@Composable
fun NoPasswordDialog(onDismiss: () -> Unit, onConfirm: () -> Unit) = ConfirmDialog(
    stringResource(R.string.no_password_title), stringResource(R.string.no_password_text),
    stringResource(R.string.no_password_go_on), onDismiss, onConfirm = onConfirm,
)
