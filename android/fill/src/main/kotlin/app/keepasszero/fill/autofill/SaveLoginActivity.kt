package app.keepasszero.fill.autofill

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import app.keepasszero.fill.NewLogin
import app.keepasszero.fill.R
import app.keepasszero.fill.ui.SaveLoginPage
import app.keepasszero.fill.ui.Saver
import app.keepasszero.fill.ui.SecureActivity
import app.keepasszero.fill.ui.SessionGate

/** Saves a login the user just typed in another app, after they agreed to it there. */
internal class SaveLoginActivity : SecureActivity() {
    private lateinit var login: NewLogin
    private var saver by mutableStateOf<Saver?>(null)

    override fun prepare(): Boolean {
        // Gone when the process was stopped meanwhile: there is nothing left to save.
        login = PendingSave.take() ?: return false.also { finish() }
        return true
    }

    override fun onDestroy() {
        super.onDestroy()
        if (::login.isInitialized) login.wipe()
    }

    @Composable
    override fun Page() {
        SessionGate(
            services,
            stringResource(R.string.fill_save_login),
            null,
            null,
            ::close,
            canSwitch = saver?.let { !it.busy && !it.changed } ?: true,
        ) { session, modifier ->
            val current = remember(session) { Saver(session).also { saver = it } }
            SaveLoginPage(session, login, current, modifier) { finish() }
        }
    }
}
