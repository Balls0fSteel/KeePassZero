package app.vaultbadger.fill.passkey

import app.keepasszero.fill.passkey.signInEntries
import android.content.Intent
import androidx.annotation.RequiresApi
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.res.stringResource
import androidx.credentials.provider.BeginGetCredentialRequest
import androidx.credentials.provider.PendingIntentHandler
import app.vaultbadger.core.Session
import app.vaultbadger.ffi.VaultException
import app.vaultbadger.fill.R
import app.vaultbadger.fill.ui.Busy
import app.vaultbadger.fill.ui.FormColumn
import app.vaultbadger.fill.ui.SecureActivity
import app.vaultbadger.fill.ui.SessionGate

/** Opened from the system's sheet while locked: unlocks, then gives the sheet our entries. */
@RequiresApi(34)
internal class UnlockForSignInActivity : SecureActivity() {
    private lateinit var request: BeginGetCredentialRequest

    override fun prepare(): Boolean {
        request = PendingIntentHandler.retrieveBeginGetCredentialRequest(intent) ?: return false.also { finish() }
        return true
    }

    @Composable
    override fun Page() {
        val title = stringResource(R.string.fill_unlock_app, stringResource(R.string.fill_app_name))
        SessionGate(services, title, null, null, ::close) { session, modifier ->
            LaunchedEffect(session) { answer(session) }
            FormColumn(modifier) { Busy(stringResource(R.string.fill_looking)) }
        }
    }

    private suspend fun answer(session: Session) {
        val entries = try {
            signInEntries(this, session, request)
        } catch (_: VaultException) {
            return // locked again: the form is back
        }
        val result = Intent()
        PendingIntentHandler.setBeginGetCredentialResponse(result, entries)
        setResult(RESULT_OK, result)
        // The user picks in the system's list next: also "lock at once" waits for that.
        services.sessions.expectReturn()
        finish()
    }
}
