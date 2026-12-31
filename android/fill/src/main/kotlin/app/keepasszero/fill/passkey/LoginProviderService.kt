// Android stores this component name on the device. Keep it across upgrades.
package app.keepasszero.fill.passkey

import android.os.CancellationSignal
import android.os.OutcomeReceiver
import androidx.annotation.RequiresApi
import androidx.credentials.exceptions.ClearCredentialException
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.CreateCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialException
import androidx.credentials.provider.Action
import androidx.credentials.provider.AuthenticationAction
import androidx.credentials.provider.BeginCreateCredentialRequest
import androidx.credentials.provider.BeginCreateCredentialResponse
import androidx.credentials.provider.BeginCreatePasswordCredentialRequest
import androidx.credentials.provider.BeginCreatePublicKeyCredentialRequest
import androidx.credentials.provider.BeginGetCredentialRequest
import androidx.credentials.provider.BeginGetCredentialResponse
import androidx.credentials.provider.BeginGetPasswordOption
import androidx.credentials.provider.BeginGetPublicKeyCredentialOption
import androidx.credentials.provider.CreateEntry
import androidx.credentials.provider.CredentialEntry
import androidx.credentials.provider.CredentialProviderService
import androidx.credentials.provider.PasswordCredentialEntry
import androidx.credentials.provider.ProviderClearCredentialStateRequest
import androidx.credentials.provider.PublicKeyCredentialEntry
import android.content.Context
import app.vaultbadger.core.Session
import app.vaultbadger.core.SessionState
import app.vaultbadger.ffi.VaultException
import app.vaultbadger.fill.Fill
import app.vaultbadger.fill.PageIntents
import app.vaultbadger.fill.R
import app.vaultbadger.fill.passkey.Caller
import app.vaultbadger.fill.passkey.SaveCredentialActivity
import app.vaultbadger.fill.passkey.SignInActivity
import app.vaultbadger.fill.passkey.SignInRequest
import app.vaultbadger.fill.passkey.UnlockForSignInActivity
import kotlinx.coroutines.launch

/**
 * Offers passkeys and passwords to Android's Credential Manager (Android 14 and later). The
 * system shows our entries in its own sheet and opens one of our pages for the chosen one.
 * No entry carries BiometricPromptData: it crashes the sheet on some Xiaomi phones, and our
 * pages ask for the fingerprint themselves.
 */
@RequiresApi(34)
class LoginProviderService : CredentialProviderService() {
    override fun onBeginGetCredentialRequest(
        request: BeginGetCredentialRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<BeginGetCredentialResponse, GetCredentialException>,
    ) {
        val open = (Fill.services(this).sessions.state.value as? SessionState.Open)?.session
        val job = Fill.scope.launch {
            val response = try {
                when {
                    SignInRequest.of(this@LoginProviderService, request) == null -> BeginGetCredentialResponse()
                    open == null -> locked()
                    else -> signInEntries(this@LoginProviderService, open, request)
                }
            } catch (_: VaultException) {
                locked()
            }
            if (!cancellationSignal.isCanceled) callback.onResult(response)
        }
        cancellationSignal.setOnCancelListener { job.cancel() }
    }

    private fun locked() = BeginGetCredentialResponse(
        authenticationActions = listOf(
            AuthenticationAction(
                getString(R.string.fill_unlock_app, getString(R.string.fill_app_name)),
                PageIntents.of(this, UnlockForSignInActivity::class.java),
            ),
        ),
    )

    override fun onBeginCreateCredentialRequest(
        request: BeginCreateCredentialRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<BeginCreateCredentialResponse, CreateCredentialException>,
    ) {
        val known = request is BeginCreatePublicKeyCredentialRequest || request is BeginCreatePasswordCredentialRequest
        // An app that claims to speak for a site and is no trusted browser is refused here too.
        if (!known || request.callingAppInfo?.let { Caller.of(this, it) } == null) {
            callback.onError(CreateCredentialUnknownException())
            return
        }
        val databases = Fill.services(this).recents.items.value.filter { it.lastOpened > 0 }
        val entries = databases.map { database ->
            CreateEntry.Builder(
                database.title.ifEmpty { getString(R.string.fill_app_name) },
                PageIntents.of(this, SaveCredentialActivity::class.java) { putExtra(PageIntents.DATABASE, database.id) },
            ).setLastUsedTime(java.time.Instant.ofEpochMilli(database.lastOpened)).build()
        }.ifEmpty {
            // Its page says that a database has to be opened first.
            listOf(
                CreateEntry.Builder(
                    getString(R.string.fill_app_name),
                    PageIntents.of(this, SaveCredentialActivity::class.java),
                ).build(),
            )
        }
        callback.onResult(BeginCreateCredentialResponse(entries))
    }

    /** We keep no state for a signed-in account. */
    override fun onClearCredentialStateRequest(
        request: ProviderClearCredentialStateRequest,
        cancellationSignal: CancellationSignal,
        callback: OutcomeReceiver<Void?, ClearCredentialException>,
    ) = callback.onResult(null)
}

/** The open database's entries for a request, and the way to all others. */
@RequiresApi(34)
internal suspend fun signInEntries(
    context: Context,
    session: Session,
    request: BeginGetCredentialRequest,
): BeginGetCredentialResponse {
    val wanted = SignInRequest.of(context, request) ?: return BeginGetCredentialResponse()
    val options = request.beginGetCredentialOptions
    val passkeyOption = options.filterIsInstance<BeginGetPublicKeyCredentialOption>().firstOrNull()
    val passwordOption = options.filterIsInstance<BeginGetPasswordOption>().firstOrNull()
    fun page(kind: String, entryId: String) = PageIntents.of(context, SignInActivity::class.java) {
        putExtra(PageIntents.DATABASE, session.database.id)
        putExtra(PageIntents.ENTRY, entryId)
        putExtra(SignInActivity.KIND, kind)
    }
    val unnamed = context.getString(R.string.fill_no_user_name)
    val entries = session.read { vault ->
        buildList<CredentialEntry> {
            if (passkeyOption != null) {
                wanted.passkey?.passkeys(vault).orEmpty().forEach {
                    add(
                        PublicKeyCredentialEntry.Builder(
                            context, it.userName.ifEmpty { unnamed }, page(SignInActivity.PASSKEY, it.entryId), passkeyOption,
                        ).setAutoSelectAllowed(false).build(),
                    )
                }
            }
            if (passwordOption != null) {
                wanted.passwords(vault).forEach {
                    add(
                        PasswordCredentialEntry.Builder(
                            context, it.userName.ifEmpty { unnamed }, page(SignInActivity.PASSWORD, it.id), passwordOption,
                        ).setDisplayName(it.title).setAutoSelectAllowed(false).build(),
                    )
                }
            }
        }
    }
    val search = Action(
        context.getString(R.string.fill_search_app, context.getString(R.string.fill_app_name)),
        PageIntents.of(context, SignInActivity::class.java),
        null,
    )
    return BeginGetCredentialResponse(credentialEntries = entries, actions = listOf(search))
}
