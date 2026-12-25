package app.keepasszero.pages

import android.net.Uri
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewModelScope
import app.keepasszero.AppModel
import app.keepasszero.Page
import app.keepasszero.R
import app.keepasszero.core.Failure
import app.keepasszero.core.UnlockInput
import app.keepasszero.core.UnlockOutcome
import app.keepasszero.ui.FormFrame
import app.keepasszero.ui.Hint
import app.keepasszero.ui.KeyFileChoice
import app.keepasszero.ui.KeyFileForm
import app.keepasszero.ui.MasterPasswordField
import app.keepasszero.ui.NoPasswordDialog
import app.keepasszero.ui.StrengthLine
import app.keepasszero.ui.Warning
import app.keepasszero.ui.Words
import app.keepasszero.ui.rememberNewFile
import app.keepasszero.ui.utf8
import app.keepasszero.ui.wipe
import app.keepasszero.ui.words
import kotlinx.coroutines.launch

class NewDatabasePage(app: AppModel) : Page(app) {
    private val password = TextFieldState()
    private val repeat = TextFieldState()
    private var name by mutableStateOf("")
    private val keyFile = KeyFileChoice(app, scope)
    private var problem by mutableStateOf<Words?>(null)
    private var asksNoPassword by mutableStateOf(false)
    private var working by mutableStateOf(false)

    override fun close() {
        password.wipe()
        repeat.wipe()
        super.close()
    }

    private fun create(uri: Uri, title: String) {
        working = true
        problem = null
        val chosen = keyFile.file
        // Not this page's scope: the page closes as soon as the database opens.
        app.viewModelScope.launch {
            val input = UnlockInput(password.text.takeIf { it.isNotEmpty() }?.let(::utf8), chosen)
            when (val outcome = app.core.sessions.create(uri, title, input)) {
                is UnlockOutcome.Opened -> Unit
                is UnlockOutcome.Failed -> problem = when (outcome.reason) {
                    Failure.CONFLICT -> Words(R.string.file_not_empty)
                    Failure.BAD_KEY_FILE -> Words(R.string.key_file_refused)
                    else -> outcome.reason.words()
                }
            }
            working = false
        }
    }

    @Composable
    override fun Content() {
        val title = name.trim().ifEmpty { stringResource(R.string.new_name_default) }
        val pick = rememberNewFile(app) { create(it, title) }
        val place = { file: String ->
            if (app.core.clouds.isEmpty()) pick(file)
            else app.push(PlacesPage(app, file) { app.backTo(this); create(it, title) })
        }
        if (asksNoPassword) NoPasswordDialog({ asksNoPassword = false }) { place(fileName(title) + ".kdbx") }
        val same = password.text.contentEquals(repeat.text)
        FormFrame(stringResource(R.string.new_database), app::back) {
            Column(Modifier.padding(horizontal = 16.dp)) {
                OutlinedTextField(
                    name, { name = it }, Modifier.fillMaxWidth().padding(bottom = 8.dp), enabled = !working,
                    label = { Text(stringResource(R.string.name)) },
                    placeholder = { Text(stringResource(R.string.new_name_default)) }, singleLine = true,
                )
                MasterPasswordField(password, stringResource(R.string.master_password), enabled = !working)
                StrengthLine(password.text)
                Spacer(Modifier.height(8.dp))
                MasterPasswordField(
                    repeat, stringResource(R.string.repeat_password), enabled = !working, imeAction = ImeAction.Done,
                    error = if (!same && repeat.text.isNotEmpty()) stringResource(R.string.passwords_differ) else null,
                )
            }
            Hint(stringResource(R.string.master_password_hint))
            KeyFileForm(app, keyFile, fileName(title) + ".keyx", !working)
            Hint(stringResource(R.string.key_file_hint))
            problem?.let { Warning(it.text()) }
            Button(
                { if (password.text.isEmpty()) asksNoPassword = true else place(fileName(title) + ".kdbx") },
                Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 52.dp),
                enabled = !working && !keyFile.working && same && (password.text.isNotEmpty() || keyFile.file != null),
            ) {
                if (working) CircularProgressIndicator(Modifier.height(20.dp)) else Text(stringResource(R.string.choose_place))
            }
            Hint(stringResource(R.string.new_database_hint))
        }
    }
}

private fun fileName(title: String) = title.replace(NOT_IN_NAMES, "-")

/** What Windows, OneDrive or Dropbox refuse in a file name, or take for a folder. */
private val NOT_IN_NAMES = Regex("[\\\\/:*?\"<>|\\p{Cntrl}]")
