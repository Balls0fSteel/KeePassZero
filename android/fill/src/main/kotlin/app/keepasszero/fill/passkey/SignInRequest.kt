package app.keepasszero.fill.passkey

import android.content.Context
import android.content.Intent
import androidx.annotation.RequiresApi
import androidx.credentials.GetPasswordOption
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.provider.BeginGetCredentialRequest
import androidx.credentials.provider.BeginGetPasswordOption
import androidx.credentials.provider.BeginGetPublicKeyCredentialOption
import androidx.credentials.provider.CallingAppInfo
import androidx.credentials.provider.PendingIntentHandler
import app.keepasszero.ffi.PasskeyInfo
import app.keepasszero.ffi.Vault
import app.keepasszero.fill.FillTarget
import app.keepasszero.fill.Login
import app.keepasszero.fill.Logins
import app.keepasszero.fill.Wanted

/** One way to sign in with a passkey, as the caller asks for it. */
internal class PasskeyQuestion(val rpId: String, val options: PasskeySignIn, private val suppliedHash: ByteArray?) {
    fun passkeys(vault: Vault): List<PasskeyInfo> =
        vault.passkeys(rpId).filter { options.allows(it.credentialId) }

    /** The answer for the site, or null when this entry's passkey is not one it takes. */
    fun sign(vault: Vault, entryId: String, caller: Caller, now: Long): String? {
        if (passkeys(vault).none { it.entryId == entryId }) return null
        val data = ClientData.of(ClientData.GET, options.challenge, caller, suppliedHash)
        val signed = vault.passkeyAssert(entryId, data.hash, now)
        return Answer.assertion(
            signed.credentialId, signed.authenticatorData, signed.signature, signed.userHandle, data.json,
        )
    }
}

/** What a site or app takes to sign in. */
internal class SignInRequest(
    val caller: Caller,
    val passkey: PasskeyQuestion?,
    val wantsPassword: Boolean,
    /** Empty: any user. */
    private val allowedUsers: Set<String>,
) {
    /** The site a browser speaks for, or the app itself. */
    val target: FillTarget = when (caller) {
        is Caller.Browser -> FillTarget.Site(caller.origin)
        is Caller.App -> FillTarget.App(caller.packageName)
    }

    fun passwords(vault: Vault): List<Login> =
        if (!wantsPassword) {
            emptyList()
        } else {
            Logins.matching(vault, target, Wanted.PASSWORD)
                .filter { allowedUsers.isEmpty() || it.userName in allowedUsers }
        }

    @RequiresApi(34)
    companion object {
        /** Null: refuse, or nothing in it is for us. */
        fun of(context: Context, request: BeginGetCredentialRequest): SignInRequest? {
            val passwords = request.beginGetCredentialOptions.filterIsInstance<BeginGetPasswordOption>()
            return of(
                context,
                request.callingAppInfo,
                request.beginGetCredentialOptions.filterIsInstance<BeginGetPublicKeyCredentialOption>()
                    .map { it.requestJson to it.clientDataHash },
                passwords.isNotEmpty(),
                passwords.flatMap { it.allowedUserIds }.toSet(),
            )
        }

        /** From one of our pages: the user picked an entry, or opened the search. */
        fun of(context: Context, intent: Intent): SignInRequest? {
            val request = PendingIntentHandler.retrieveProviderGetCredentialRequest(intent)
                ?: return PendingIntentHandler.retrieveBeginGetCredentialRequest(intent)?.let { of(context, it) }
            val passwords = request.credentialOptions.filterIsInstance<GetPasswordOption>()
            return of(
                context,
                request.callingAppInfo,
                request.credentialOptions.filterIsInstance<GetPublicKeyCredentialOption>()
                    .map { it.requestJson to it.clientDataHash },
                passwords.isNotEmpty(),
                passwords.flatMap { it.allowedUserIds }.toSet(),
            )
        }

        private fun of(
            context: Context,
            app: CallingAppInfo?,
            passkeys: List<Pair<String, ByteArray?>>,
            wantsPassword: Boolean,
            allowedUsers: Set<String>,
        ): SignInRequest? {
            val caller = app?.let { Caller.of(context, it) } ?: return null
            val question = passkeys.firstNotNullOfOrNull { (json, hash) ->
                try {
                    val options = PasskeySignIn.parse(json)
                    RelyingParty.of(options.rpId, caller)?.let { PasskeyQuestion(it, options, hash) }
                } catch (_: BadRequest) {
                    null
                }
            }
            if (question == null && !wantsPassword) return null
            return SignInRequest(caller, question, wantsPassword, allowedUsers)
        }
    }
}
