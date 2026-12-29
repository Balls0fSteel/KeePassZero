package app.keepasszero.fill.ui

import androidx.compose.material3.LocalTextStyle
import android.net.Uri
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.keepasszero.core.CoreServices
import app.keepasszero.core.DatabaseRef
import app.keepasszero.core.Failure
import app.keepasszero.core.UnlockInput
import app.keepasszero.core.UnlockOutcome
import app.keepasszero.fill.R
import java.nio.CharBuffer
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Password, key file and quick unlock for one database. Quick unlock starts by itself once.
 * [request] says what the unlock is for. When it worked, `Sessions.state` is open: show the
 * next page on that.
 */
@Composable
fun UnlockForm(
    services: CoreServices,
    database: DatabaseRef,
    modifier: Modifier = Modifier,
    request: String? = null,
) {
    val activity = LocalActivity.current
    val scope = rememberCoroutineScope()
    // Plain remember: a password must not reach the saved instance state.
    val password = remember(database.id) { TextFieldState() }
    val focus = remember { FocusRequester() }
    var keyFile by remember(database.id) { mutableStateOf(database.keyFile) }
    var busy by remember { mutableStateOf(false) }
    var failure by remember(database.id) { mutableStateOf<Failure?>(null) }
    var quickOffered by rememberSaveable(database.id) { mutableStateOf(false) }
    val quick = services.quickUnlock.isReady(database.id)

    fun run(unlock: suspend () -> UnlockOutcome?) {
        if (busy) return
        busy = true
        failure = null
        scope.launch {
            // This form leaves the screen as soon as the database is open.
            val outcome = withContext(NonCancellable) { unlock() }
            busy = false
            failure = (outcome as? UnlockOutcome.Failed)?.reason?.takeIf { it != Failure.CANCELLED }
        }
    }

    fun withPassword() {
        if (busy) return
        val typed = password.takeUtf8()
        val key = keyFile
        run {
            val input = UnlockInput(typed.takeIf { it.isNotEmpty() || key == null }, key)
            services.sessions.unlock(database, input).also { outcome ->
                if (outcome is UnlockOutcome.Opened && key != database.keyFile) {
                    services.recents.setKeyFile(database.id, key)
                }
            }
        }
    }

    fun withQuickUnlock() {
        if (activity == null) return
        run {
            services.quickUnlock.unwrap(activity, database.id)?.let { services.sessions.unlock(database, it) }
        }
    }

    val pickKeyFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri: Uri? ->
        if (uri != null) keyFile = uri
    }

    DisposableEffect(database.id) {
        onDispose { if (busy) services.sessions.cancelUnlock() }
    }
    LaunchedEffect(database.id) {
        if (quick && !quickOffered) {
            quickOffered = true
            withQuickUnlock()
        } else {
            focus.requestFocus()
        }
    }
    // The field was off during the attempt and lost the keyboard.
    LaunchedEffect(busy, failure) {
        if (!busy && failure == Failure.WRONG_CREDENTIALS) focus.requestFocus()
    }

    FormColumn(modifier) {
        Text(database.title, Modifier.semantics { heading() }, style = MaterialTheme.typography.headlineSmall)
        request?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        OutlinedSecureTextField(
            state = password,
            modifier = Modifier.fillMaxWidth().focusRequester(focus).concealed(password),
            enabled = !busy,
            label = { Text(stringResource(R.string.fill_password)) },
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
            textStyle = LocalTextStyle.current.leftToRight(),
            onKeyboardAction = { withPassword() },
        )
        if (busy) {
            Busy(stringResource(R.string.fill_unlocking))
            OutlinedButton({ services.sessions.cancelUnlock() }, Modifier.fillMaxWidth()) {
                Text(stringResource(R.string.fill_stop))
            }
        } else {
            Button({ withPassword() }, Modifier.fillMaxWidth().heightIn(min = 52.dp)) { Text(stringResource(R.string.fill_unlock)) }
            if (quick) {
                OutlinedButton({ withQuickUnlock() }, Modifier.fillMaxWidth()) {
                    Text(stringResource(R.string.fill_quick_unlock))
                }
            }
        }
        failure?.let { ErrorText(stringResource(unlockText(it))) }
        // Quieter, and below: most databases have none.
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(if (keyFile == null) R.string.fill_no_key_file else R.string.fill_key_file_set),
                color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium,
            )
            TextButton(
                {
                    services.sessions.expectReturn()
                    pickKeyFile.launch(arrayOf("*/*"))
                },
                enabled = !busy,
            ) { Text(stringResource(R.string.fill_choose_key_file)) }
            if (keyFile != null) {
                TextButton({ keyFile = null }, enabled = !busy) { Text(stringResource(R.string.fill_remove_key_file)) }
            }
        }
    }
}

/** The typed text as UTF-8, without a String on the way; the field is empty afterwards. */
private fun TextFieldState.takeUtf8(): ByteArray {
    val chars = CharArray(text.length) { text[it] }
    val encoded = Charsets.UTF_8.encode(CharBuffer.wrap(chars))
    val bytes = ByteArray(encoded.remaining()).also { encoded.get(it) }
    chars.fill('\u0000')
    encoded.array().fill(0)
    clearText()
    return bytes
}
