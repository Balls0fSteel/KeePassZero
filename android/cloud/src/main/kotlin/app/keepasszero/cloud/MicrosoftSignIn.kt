package app.keepasszero.cloud

import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import java.net.URLEncoder
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import org.json.JSONObject

internal class Tokens(val access: String, val validMs: Long, val refresh: String?)

internal fun encoded(text: String): String = URLEncoder.encode(text, "UTF-8").replace("+", "%20")

private fun form(vararg fields: Pair<String, String>) =
    fields.joinToString("&") { (name, value) -> "$name=${encoded(value)}" }

/**
 * OAuth 2.0 authorization code flow with PKCE for an app without a secret, in the browser. The
 * code that comes back is worthless to another app: only we have the verifier.
 */
internal class MicrosoftSignIn(
    private val http: Http, private val clientId: String, private val redirect: String,
    private val base: String = "https://login.microsoftonline.com/common/oauth2/v2.0",
) {
    private class Question(val state: String, val verifier: String)

    private var question: Question? = null

    /** A new question replaces one that was never answered. */
    @Synchronized
    fun start(): String {
        val asked = Question(random(), random())
        question = asked
        val challenge = MessageDigest.getInstance("SHA-256").digest(asked.verifier.toByteArray(Charsets.US_ASCII))
        return "$base/authorize?" + form(
            "client_id" to clientId, "response_type" to "code", "redirect_uri" to redirect,
            "response_mode" to "query", "scope" to SCOPE, "state" to asked.state,
            "code_challenge" to base64(challenge), "code_challenge_method" to "S256",
            "prompt" to "select_account",
        )
    }

    /** Whether this answers the open question; it can be answered once. */
    @Synchronized
    private fun take(state: String?): Question? {
        val asked = question ?: return null
        if (state == null || !MessageDigest.isEqual(state.toByteArray(), asked.state.toByteArray())) return null
        question = null
        return asked
    }

    /** Null when nobody asked; false in the pair when the user turned back. */
    fun answer(state: String?, code: String?, error: String?): Tokens? {
        val asked = take(state) ?: return null
        if (code == null) throw StorageException(if (error == "access_denied") Failure.CANCELLED else Failure.SIGN_IN)
        return request(
            "client_id" to clientId, "grant_type" to "authorization_code", "code" to code,
            "redirect_uri" to redirect, "code_verifier" to asked.verifier, "scope" to SCOPE,
        )
    }

    fun refresh(token: String): Tokens =
        request("client_id" to clientId, "grant_type" to "refresh_token", "refresh_token" to token, "scope" to SCOPE)

    private fun request(vararg fields: Pair<String, String>): Tokens {
        val headers = mapOf("Content-Type" to "application/x-www-form-urlencoded", "Accept" to "application/json")
        val response = http.send(Request("POST", "$base/token", headers, form(*fields).toByteArray()), null)
        val json = runCatching { JSONObject(response.text) }.getOrNull()
        if (response.code != 200 || json == null) {
            // Only a clear no ends the sign-in; a service in trouble is like no connection.
            val refused = response.code in 400..401 && json?.optString("error") != "temporarily_unavailable"
            throw StorageException(if (refused) Failure.SIGN_IN else Failure.OFFLINE)
        }
        val access = json.optString("access_token").ifEmpty { throw StorageException(Failure.SIGN_IN) }
        return Tokens(access, json.optLong("expires_in", 300) * 1000, json.optString("refresh_token").ifEmpty { null })
    }

    private fun random() = base64(ByteArray(32).also(SecureRandom()::nextBytes))
    private fun base64(bytes: ByteArray) = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

    private companion object {
        const val SCOPE = "https://graph.microsoft.com/Files.ReadWrite offline_access"
    }
}
