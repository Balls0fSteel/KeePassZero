package app.keepasszero.pages

import android.content.Context
import android.net.Uri
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.VaultPage
import app.keepasszero.core.Session
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.Credentials
import app.keepasszero.ui.FormFrame
import app.keepasszero.ui.Hint
import app.keepasszero.ui.KeyFileLine
import app.keepasszero.ui.MasterPasswordField
import app.keepasszero.ui.StrengthLine
import app.keepasszero.ui.Words
import app.keepasszero.ui.keepAccess
import app.keepasszero.ui.readFile
import app.keepasszero.ui.utf8
import app.keepasszero.ui.wipe
import app.keepasszero.ui.words
import app.keepasszero.core.Failure
import kotlinx.coroutines.launch

/** A new master password, a new key file, or both. */
class ChangeKeyPage(app: AppModel, session: Session) : VaultPage(app, session) {
    private val password = TextFieldState()
    private val repeat = TextFieldState()
    private var keyFile by mutableStateOf(session.database.keyFile)
    private var working by mutableStateOf(false)

    override fun close() {
        super.close()
        password.wipe()
        repeat.wipe()
    }

    private fun save(context: Context) {
        working = true
        scope.launch {
            val file: Uri? = keyFile
            val key = file?.let { readFile(context, it, MAX_KEY_FILE) }
            if (file != null && key == null) {
                app.problem = Failure.BAD_KEY_FILE.words()
                working = false
                return@launch
            }
            val typed = password.text.takeIf { it.isNotEmpty() }?.let(::utf8)
            val done = app.change { listOf(Command.ChangeCredentials(Credentials(typed, key))) }
            typed?.fill(0)
            key?.fill(0)
            working = false
            if (!done) {
                app.problem = Words(R.string.change_refused)
                return@launch
            }
            app.core.recents.setKeyFile(session.database.id, file)
            // Its stored material opens the old key only.
            val hadQuick = app.core.quickUnlock.isEnabled(session.database.id)
            app.core.quickUnlock.disable(session.database.id)
            app.note = Words(if (hadQuick) R.string.key_changed_quick else R.string.key_changed)
            app.remove(this@ChangeKeyPage)
        }
    }

    @Composable
    override fun Content() {
        val context = LocalContext.current
        val same = password.text.contentEquals(repeat.text)
        FormFrame(stringResource(R.string.change_key), app::back) {
            Column(Modifier.padding(horizontal = 16.dp)) {
                MasterPasswordField(password, stringResource(R.string.new_master_password), enabled = !working)
                StrengthLine(password.text)
                MasterPasswordField(
                    repeat, stringResource(R.string.repeat_password), Modifier.padding(top = 8.dp), !working, imeAction = ImeAction.Done,
                    error = if (!same && repeat.text.isNotEmpty()) stringResource(R.string.passwords_differ) else null,
                )
            }
            KeyFileLine(app, keyFile, !working) {
                if (it != null) keepAccess(context, it)
                keyFile = it
            }
            Hint(stringResource(R.string.change_key_text))
            Button(
                { save(context) }, Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 52.dp),
                enabled = !working && same && (password.text.isNotEmpty() || keyFile != null),
            ) { if (working) CircularProgressIndicator() else Text(stringResource(R.string.change_key)) }
        }
    }

    private companion object {
        const val MAX_KEY_FILE = 1024 * 1024
    }
}
