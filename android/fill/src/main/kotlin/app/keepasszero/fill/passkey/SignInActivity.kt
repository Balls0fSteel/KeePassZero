package app.keepasszero.fill.passkey

import android.content.Intent
import androidx.annotation.RequiresApi
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.credentials.Credential
import androidx.credentials.GetCredentialResponse
import androidx.credentials.PasswordCredential
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.exceptions.GetCredentialUnknownException
import androidx.credentials.provider.PendingIntentHandler
import app.keepasszero.core.Session
import app.keepasszero.core.now
import app.keepasszero.ffi.VaultException
import app.keepasszero.fill.FillTarget
import app.keepasszero.fill.Logins
import app.keepasszero.fill.PageIntents
import app.keepasszero.fill.R
import app.keepasszero.fill.Wanted
import app.keepasszero.fill.hostOf
import app.keepasszero.fill.ui.Busy
import app.keepasszero.fill.ui.EntryPicker
import app.keepasszero.fill.ui.Fact
import app.keepasszero.fill.ui.FormColumn
import app.keepasszero.fill.ui.Message
import app.keepasszero.fill.ui.SecureActivity
import app.keepasszero.fill.ui.SessionGate

/**
 * Answers a sign-in: with the entry picked in the system's sheet, or, opened from "Search"
 * there, with one picked here. An app that is not a trusted browser gets a passkey's answer
 * only after a page that names the app and the site.
 */
@RequiresApi(34)
internal class SignInActivity : SecureActivity() {
    private class Pick(val kind: String, val entryId: String)

    private lateinit var request: SignInRequest
    private var picked by mutableStateOf<Pick?>(null)
    private var confirmed by mutableStateOf(false)
    private var gone by mutableStateOf(false)

    override fun prepare(): Boolean {
        request = SignInRequest.of(this, intent)
            ?: return false.also { fail(GetCredentialUnknownException()) }
        val entry = intent.getStringExtra(PageIntents.ENTRY)
        val kind = intent.getStringExtra(KIND)
        if (entry != null && kind != null) picked = Pick(kind, entry)
        return true
    }

    override fun close() = fail(GetCredentialCancellationException())

    @Composable
    override fun Page() {
        val site = when (val caller = request.caller) {
            is Caller.Browser -> hostOf(caller.origin) ?: caller.origin
            is Caller.App -> caller.label
        }
        SessionGate(
            services,
            stringResource(R.string.fill_sign_in),
            stringResource(R.string.fill_sign_in_to, site),
            intent.getStringExtra(PageIntents.DATABASE),
            ::close,
        ) { session, modifier ->
            val pick = picked
            val app = request.caller as? Caller.App
            when {
                gone -> Message(
                    stringResource(R.string.fill_cannot_sign_in), stringResource(R.string.fill_entry_gone), modifier,
                )
                pick == null -> EntryPicker(
                    session,
                    request.target,
                    Wanted.PASSWORD.takeIf { request.wantsPassword },
                    stringResource(
                        if (request.target is FillTarget.Site) R.string.fill_other_site_warning else R.string.fill_other_app_warning,
                        site,
                    ),
                    modifier,
                    passkeys = { request.passkey?.passkeys(it).orEmpty() },
                    onPasskey = { picked = Pick(PASSKEY, it.entryId) },
                    onLogin = { picked = Pick(PASSWORD, it.id) },
                )
                pick.kind == PASSKEY && app != null && !confirmed -> ConfirmPasskeyUse(app, request.passkey?.rpId ?: "", modifier)
                else -> {
                    LaunchedEffect(session, pick) { answer(session, pick) }
                    FormColumn(modifier) { Busy(stringResource(R.string.fill_signing_in)) }
                }
            }
        }
    }

    @Composable
    private fun ConfirmPasskeyUse(app: Caller.App, site: String, modifier: Modifier) {
        FormColumn(modifier) {
            Text(stringResource(R.string.fill_confirm_passkey, app.label, site))
            Fact(stringResource(R.string.fill_app), app.label)
            Fact(stringResource(R.string.fill_app_id), app.packageName)
            Fact(stringResource(R.string.fill_site), site)
            Button({ confirmed = true }, Modifier.fillMaxWidth()) { Text(stringResource(R.string.fill_sign_in)) }
        }
    }

    private suspend fun answer(session: Session, pick: Pick) {
        val credential: Credential? = try {
            session.read { vault ->
                if (pick.kind == PASSKEY) {
                    request.passkey?.sign(vault, pick.entryId, request.caller, now())?.let(::PublicKeyCredential)
                } else {
                    Logins.password(vault, pick.entryId).takeIf { it.isNotEmpty() && request.wantsPassword }
                        ?.let { PasswordCredential(Logins.userName(vault, pick.entryId), it) }
                }
            }
        } catch (_: VaultException.Locked) {
            return // the unlock form is back
        } catch (_: VaultException) {
            null
        } catch (_: BadRequest) {
            null
        }
        if (credential == null) {
            gone = true
            return
        }
        val result = Intent()
        PendingIntentHandler.setGetCredentialResponse(result, GetCredentialResponse(credential))
        setResult(RESULT_OK, result)
        finish()
    }

    private fun fail(reason: GetCredentialException) {
        val result = Intent()
        PendingIntentHandler.setGetCredentialException(result, reason)
        setResult(RESULT_OK, result)
        finish()
    }

    companion object {
        const val KIND = "kind"
        const val PASSKEY = "passkey"
        const val PASSWORD = "password"
    }
}
