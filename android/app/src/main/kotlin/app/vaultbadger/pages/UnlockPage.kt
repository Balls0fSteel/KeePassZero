package app.vaultbadger.pages

import android.app.Activity
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import androidx.lifecycle.viewModelScope
import app.vaultbadger.AppModel
import app.vaultbadger.FileWindow
import app.vaultbadger.Page
import app.vaultbadger.R
import app.vaultbadger.core.DatabaseRef
import app.vaultbadger.core.Failure
import app.vaultbadger.core.UnlockInput
import app.vaultbadger.core.UnlockOutcome
import app.vaultbadger.ui.ButtonLabel
import app.vaultbadger.ui.ConfirmDialog
import app.vaultbadger.ui.FormFrame
import app.vaultbadger.ui.IconAction
import app.vaultbadger.ui.KeyFileLine
import app.vaultbadger.ui.LinkBanner
import app.vaultbadger.ui.MasterPasswordField
import app.vaultbadger.ui.MenuLine
import app.vaultbadger.ui.Panel
import app.vaultbadger.ui.SwitchLine
import app.vaultbadger.ui.Warning
import app.vaultbadger.ui.Words
import app.vaultbadger.ui.place
import app.vaultbadger.ui.rememberOpenFile
import app.vaultbadger.ui.utf8
import app.vaultbadger.ui.wipe
import app.vaultbadger.ui.words
import kotlinx.coroutines.launch

class UnlockPage(app: AppModel, val database: DatabaseRef) : Page(app) {
    private val password = TextFieldState()
    private var keyFile by mutableStateOf(database.keyFile)
    private var remembers by mutableStateOf(true)
    private var problem by mutableStateOf<Words?>(null)
    private var reason by mutableStateOf<Failure?>(null)
    private var working by mutableStateOf(false)
    private var hasQuick by mutableStateOf(canUseQuick())

    /** Without a fingerprint or face on the phone the prompt could only fail. */
    private fun canUseQuick() = app.core.quickUnlock.run { isAvailable() && isReady(database.id) }

    /** Set while the user is asked whether to go on in spite of the cost; nothing was derived yet. */
    private var unusual by mutableStateOf<(() -> Unit)?>(null)

    override fun close() {
        if (working && app.session == null) app.core.sessions.cancelUnlock()
        password.wipe()
        super.close()
    }

    private fun unlock(allowUnusualCost: Boolean = false) {
        if (working || (password.text.isEmpty() && keyFile == null)) return
        val typed = password.text.takeIf { it.isNotEmpty() }?.let(::utf8)
        val file = keyFile
        run({ unlock(allowUnusualCost = true) }) {
            val outcome = app.core.sessions.unlock(database, UnlockInput(typed, file, allowUnusualCost))
            // A wrong choice must not replace the one that is known to work.
            if (outcome is UnlockOutcome.Opened) app.core.recents.setKeyFile(database.id, file.takeIf { remembers })
            outcome
        }
    }

    private fun quick(activity: Activity, allowUnusualCost: Boolean = false) {
        if (working) return
        run({ quick(activity, allowUnusualCost = true) }) {
            val material = app.core.quickUnlock.unwrap(activity, database.id)
            hasQuick = canUseQuick()
            // More than a cancelled prompt: the key is gone.
            if (material == null && !hasQuick) problem = Words(R.string.quick_gone)
            if (material == null) null else app.core.sessions.unlock(database, material, allowUnusualCost)
        }
    }

    /** [again] repeats the unlock after a yes to an unusual cost. */
    private fun run(again: () -> Unit, action: suspend () -> UnlockOutcome?) {
        working = true
        problem = null
        // Not this page's scope: the page closes as soon as the database opens.
        app.viewModelScope.launch {
            when (val outcome = action()) {
                // The open session brings its own pages; the note lands above them.
                is UnlockOutcome.Opened -> if (outcome.recovered) app.note = Words(R.string.recovered)
                is UnlockOutcome.Failed -> if (outcome.reason == Failure.UNUSUAL_COST) {
                    unusual = again
                } else if (outcome.reason != Failure.CANCELLED) {
                    reason = outcome.reason
                    problem = outcome.reason.words()
                    if (outcome.reason == Failure.WRONG_CREDENTIALS) password.wipe()
                }
                null -> Unit
            }
            working = false
        }
    }

    @Composable
    override fun Content() {
        val context = LocalContext.current
        val activity = LocalActivity.current
        val lifecycle = LocalLifecycleOwner.current.lifecycle
        LaunchedEffect(app.offersQuickUnlock) {
            if (app.offersQuickUnlock) lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                // Taken before the prompt: the prompt itself pauses and resumes the page.
                if (app.offersQuickUnlock) {
                    app.offersQuickUnlock = false
                    if (hasQuick && activity != null) quick(activity)
                }
            }
        }
        unusual?.let { goOn ->
            ConfirmDialog(
                stringResource(R.string.unusual_title), stringResource(R.string.failure_unusual_cost), stringResource(R.string.unusual_go_on),
                { unusual = null }, onConfirm = goOn,
            )
        }
        val again = rememberOpenFile(app, FileWindow.Kind.OPEN) { app.open(it) }
        val isWrong = problem != null && reason == Failure.WRONG_CREDENTIALS
        FormFrame(stringResource(R.string.unlock_title, database.title), app::back, actions = { Menu() }, showsTitle = false) {
            LinkBanner(app)
            Column(
                Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 8.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Image(painterResource(R.drawable.ic_badger), null, Modifier.size(88.dp))
                Spacer(Modifier.height(16.dp))
                Text(database.title, style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center)
                database.place()?.let {
                    Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
                }
                Spacer(Modifier.height(24.dp))
                val focus = remember { FocusRequester() }
                // With quick unlock the keyboard would only be in the way.
                LaunchedEffect(Unit) { if (!hasQuick) focus.requestFocus() }
                // The field was off during the attempt and lost the keyboard.
                LaunchedEffect(working) { if (!working && isWrong) focus.requestFocus() }
                MasterPasswordField(
                    password, stringResource(R.string.master_password), Modifier.focusRequester(focus), enabled = !working,
                    // The line is there before it is needed, so that nothing moves when the error comes.
                    error = when {
                        !isWrong -> null
                        keyFile == null -> stringResource(R.string.failure_wrong_password)
                        else -> problem?.text()
                    },
                    keepsLine = true,
                    imeAction = ImeAction.Go, onAction = { unlock() },
                )
                Go(activity)
            }
            if (!isWrong) problem?.let { Warning(it.text(), Modifier.padding(top = 8.dp)) }
            if (reason == Failure.NO_ACCESS || reason == Failure.FILE_MISSING) {
                TextButton(again, Modifier.padding(horizontal = 16.dp)) { Text(stringResource(R.string.pick_again)) }
            }
            val cloud = app.cloudOf(database)
            if (cloud != null && reason == Failure.SIGN_IN) {
                TextButton({ app.signIn(context, cloud) }, Modifier.padding(horizontal = 16.dp)) {
                    Text(stringResource(R.string.sign_in))
                }
            }
            // Said before any change is made that could not be saved.
            if (remember { app.core.recents.isLent(database) }) {
                Warning(
                    database.provider?.let { stringResource(R.string.lent_file, it) } ?: stringResource(R.string.lent_file_unnamed),
                )
                TextButton(again, Modifier.padding(horizontal = 16.dp)) { Text(stringResource(R.string.lent_pick)) }
            }
            // Below the button: most databases have none.
            Panel(modifier = Modifier.padding(top = 24.dp)) {
                row { KeyFileLine(app, keyFile, !working) { keyFile = it } }
                if (keyFile != null) row {
                    SwitchLine(stringResource(R.string.key_file_remember), remembers, enabled = !working) { remembers = it }
                }
            }
        }
    }

    /** The way in, and in the same place the way to stop. */
    @Composable
    private fun Go(activity: Activity?) = Column(Modifier.fillMaxWidth().padding(top = 8.dp)) {
        if (working) Row(Modifier.fillMaxWidth().heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically) {
            CircularProgressIndicator(Modifier.padding(start = 16.dp).size(24.dp))
            Spacer(Modifier.width(16.dp))
            Text(stringResource(R.string.unlocking), Modifier.weight(1f))
            TextButton(app.core.sessions::cancelUnlock) { Text(stringResource(R.string.cancel)) }
        } else Button(
            { unlock() }, Modifier.fillMaxWidth().heightIn(min = 52.dp), enabled = password.text.isNotEmpty() || keyFile != null,
        ) { Text(stringResource(R.string.unlock)) }
        if (hasQuick) FilledTonalButton(
            { activity?.let { quick(it) } }, Modifier.fillMaxWidth().padding(top = 8.dp).heightIn(min = 52.dp), enabled = !working,
        ) { ButtonLabel(R.drawable.ic_fingerprint, R.string.unlock_quick) }
    }

    @Composable
    private fun Menu() = Box {
        var open by remember { mutableStateOf(false) }
        IconAction(R.drawable.ic_more, stringResource(R.string.more)) { open = true }
        DropdownMenu(open, { open = false }) {
            MenuLine(stringResource(R.string.backups), R.drawable.ic_history) {
                open = false
                app.push(BackupsPage(app, database))
            }
            MenuLine(stringResource(R.string.settings), R.drawable.ic_settings) {
                open = false
                app.push(SettingsPage(app))
            }
        }
    }
}
