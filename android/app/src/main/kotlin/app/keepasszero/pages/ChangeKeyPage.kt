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
import app.keepasszero.core.MAX_KEY_FILE
import app.keepasszero.core.Session
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.Credentials
import app.keepasszero.ui.ConfirmDialog
import app.keepasszero.ui.FormFrame
import app.keepasszero.ui.Hint
import app.keepasszero.ui.KeyFileChoice
import app.keepasszero.ui.KeyFileForm
import app.keepasszero.ui.MasterPasswordField
import app.keepasszero.ui.NoPasswordDialog
import app.keepasszero.ui.StrengthLine
import app.keepasszero.ui.Words
import app.keepasszero.ui.readFile
import app.keepasszero.ui.utf8
import app.keepasszero.ui.wipe
import app.keepasszero.core.Failure
import app.keepasszero.core.SaveState
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** A new master password, a new key file, or both. */
class ChangeKeyPage(app: AppModel, session: Session) : VaultPage(app, session) {
    private val password = TextFieldState()
    private val repeat = TextFieldState()
    private val keyFile = KeyFileChoice(app, scope, session.keyFile)
    private var working by mutableStateOf(false)

    override fun close() {
        super.close()
        password.wipe()
        repeat.wipe()
    }

    private enum class Asking { UPGRADE, UNKNOWN_KEY_FILE, NO_KEY_FILE, NO_PASSWORD }

    private var asking by mutableStateOf<Asking?>(null)

    /** What the new key lacks, when the user may not have meant that. */
    private fun question() = when {
        password.text.isEmpty() -> Asking.NO_PASSWORD
        keyFile.file != null -> null
        !session.knowsKeyFile -> Asking.UNKNOWN_KEY_FILE
        session.keyFile != null -> Asking.NO_KEY_FILE
        else -> null
    }

    /** Whoever changes the key must learn whether the file has it; [SAVE_WAIT_MS] at most. */
    override val interceptsBack get() = changing
    private var changing by mutableStateOf(false)

    private fun save(context: Context, confirmed: Boolean = false) {
        if (!confirmed) question()?.let {
            asking = it
            return
        }
        working = true
        scope.launch {
            // Asked first: refused later, the key would be changed here and not in the file.
            if (!session.allowUpgrade && read { it.info().needsUpgrade } == true) {
                asking = Asking.UPGRADE
                working = false
                return@launch
            }
            val file: Uri? = keyFile.file
            val key = file?.let { readFile(context, it, MAX_KEY_FILE) }
            if (file != null && key == null) {
                app.problem = Words(R.string.key_file_refused)
                working = false
                return@launch
            }
            val typed = password.text.takeIf { it.isNotEmpty() }?.let(::utf8)
            changing = true
            val hadQuick = app.core.quickUnlock.isEnabled(session.database.id)
            var refused: Failure? = null
            // A lock closes this page, but a change that has begun goes on: so must what follows it.
            val done = withContext(NonCancellable) {
                val done = app.change({ refused = it }) { listOf(Command.ChangeCredentials(Credentials(typed, key))) }
                typed?.fill(0)
                key?.fill(0)
                if (done) {
                    // The same file stays remembered, or not, as the user chose.
                    if (file != session.keyFile || !session.knowsKeyFile) app.core.recents.setKeyFile(session.database.id, file)
                    session.usesKeyFile(file)
                    // Its stored material opens the old key only.
                    app.core.quickUnlock.disable(session.database.id)
                }
                done
            }
            if (!done) {
                changing = false
                working = false
                app.problem = Words(if (refused == Failure.BAD_KEY_FILE) R.string.key_file_refused else R.string.change_refused)
                return@launch
            }
            // The new key counts elsewhere only once the file has it. Some providers never answer.
            val saved = withTimeoutOrNull(SAVE_WAIT_MS) { session.saveState.first { it != SaveState.Saving } }
            if (saved == SaveState.Clean) app.note = Words(if (hadQuick) R.string.key_changed_quick else R.string.key_changed)
            else app.problem = Words(if (hadQuick) R.string.key_changed_waiting_quick else R.string.key_changed_waiting)
            app.remove(this@ChangeKeyPage)
        }
    }

    @Composable
    override fun Content() {
        val context = LocalContext.current
        val done = { asking = null }
        val goOn = { save(context, confirmed = true) }
        when (asking) {
            null -> Unit
            Asking.UPGRADE -> ConfirmDialog(
                stringResource(R.string.upgrade_title), stringResource(R.string.upgrade_text), stringResource(R.string.upgrade),
                done, dismiss = stringResource(R.string.not_now),
            ) {
                session.allowUpgrade = true
                goOn()
            }
            Asking.UNKNOWN_KEY_FILE -> ConfirmDialog(
                stringResource(R.string.no_key_file_title), stringResource(R.string.no_key_file_text), stringResource(R.string.no_key_file_go_on),
                done, onConfirm = goOn,
            )
            Asking.NO_KEY_FILE -> ConfirmDialog(
                stringResource(R.string.stop_key_file_title), stringResource(R.string.stop_key_file_text),
                stringResource(R.string.stop_key_file_go_on), done, onConfirm = goOn,
            )
            Asking.NO_PASSWORD -> NoPasswordDialog(done, goOn)
        }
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
            KeyFileForm(app, keyFile, session.database.name.substringBeforeLast('.') + ".keyx", !working)
            Hint(stringResource(R.string.change_key_text))
            Button(
                { save(context) }, Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 52.dp),
                enabled = !working && !keyFile.working && same && (password.text.isNotEmpty() || keyFile.file != null),
            ) { if (working) CircularProgressIndicator() else Text(stringResource(R.string.change_key)) }
        }
    }

    private companion object {
        const val SAVE_WAIT_MS = 30_000L
    }
}
