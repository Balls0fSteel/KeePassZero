package app.vaultbadger.fill.autofill

import android.content.Intent
import android.os.Build
import android.view.autofill.AutofillManager
import android.view.inputmethod.InlineSuggestionsRequest
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.res.stringResource
import app.vaultbadger.core.Session
import app.vaultbadger.ffi.VaultException
import app.vaultbadger.fill.R
import app.vaultbadger.fill.ui.Busy
import app.vaultbadger.fill.ui.FormColumn
import app.vaultbadger.fill.ui.SecureActivity
import app.vaultbadger.fill.ui.SessionGate

/** Opened from the "Unlock" suggestion: unlocks, then gives the form its suggestions. */
internal class UnlockForFillActivity : SecureActivity() {
    private lateinit var fields: FillFields

    override fun prepare(): Boolean {
        fields = FillFields.from(intent) ?: return false.also { finish() }
        return true
    }

    @Composable
    override fun Page() {
        val title = stringResource(R.string.fill_unlock_app, stringResource(R.string.fill_app_name))
        SessionGate(services, title, fields.target.request(), null, ::close) { session, modifier ->
            LaunchedEffect(session) { answer(session) }
            FormColumn(modifier) { Busy(stringResource(R.string.fill_looking)) }
        }
    }

    private suspend fun answer(session: Session) {
        val response = try {
            session.read { Suggestions(this, fields, inlineRequest()).open(it, session.database.id) }
        } catch (_: VaultException) {
            return // locked again: the form is back
        }
        setResult(RESULT_OK, Intent().putExtra(AutofillManager.EXTRA_AUTHENTICATION_RESULT, response))
        // The user picks in the system's list next: also "lock at once" waits for that.
        services.sessions.expectReturn()
        finish()
    }

    // Not a local of [answer]: Android 9 and 10 do not have the class, and a suspend function would look it up.
    private fun inlineRequest(): InlineSuggestionsRequest? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            FillFields.parcelable(intent, INLINE, InlineSuggestionsRequest::class.java)
        } else {
            null
        }

    companion object {
        const val INLINE = "inline"
    }
}
