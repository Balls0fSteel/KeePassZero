package app.keepasszero.fill.passkey

import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.security.MessageDigest
import java.util.Base64

// The WebAuthn JSON that Android's Credential Manager passes between a site and us
// (WebAuthn level 3, "JSON serialization"). Public data, but it names sites and accounts:
// never logged, and never part of an exception.

/** The request is not valid WebAuthn JSON. Says nothing more on purpose. */
internal class BadRequest : Exception("bad request")

internal fun base64Url(bytes: ByteArray): String =
    Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

internal fun fromBase64Url(text: String): ByteArray = try {
    Base64.getUrlDecoder().decode(text.trimEnd('='))
} catch (_: IllegalArgumentException) {
    throw BadRequest()
}

internal fun sha256(bytes: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").digest(bytes)

/** A site asks for a new passkey. */
internal class PasskeyCreation(
    /** Null: the site left it out, and its own domain counts. */
    val rpId: String?,
    val userName: String,
    val userHandle: ByteArray,
    val challenge: ByteArray,
    /** The site takes ES256 keys, the only kind the core makes. */
    val acceptsEs256: Boolean,
    /** Credentials the site already has for this account. */
    val excluded: List<ByteArray>,
    val wantsCredProps: Boolean,
) {
    companion object {
        private const val ES256 = -7

        fun parse(json: String): PasskeyCreation = parsing(json) { options ->
            val user = options.getJSONObject("user")
            val algorithms = options.optJSONArray("pubKeyCredParams").objects()
            val handle = fromBase64Url(user.getString("id"))
            if (handle.size !in 1..64) throw BadRequest()
            PasskeyCreation(
                rpId = options.optJSONObject("rp")?.text("id"),
                userName = user.text("name") ?: user.text("displayName") ?: "",
                userHandle = handle,
                challenge = fromBase64Url(options.getString("challenge")),
                // An empty list means the site left it out: the default has ES256.
                acceptsEs256 = algorithms.isEmpty() ||
                    algorithms.any { it.optString("type") == PUBLIC_KEY && it.optInt("alg") == ES256 },
                excluded = options.credentialIds("excludeCredentials"),
                wantsCredProps = options.optJSONObject("extensions")?.optBoolean("credProps") == true,
            )
        }
    }
}

/** A site asks to sign in with a passkey. */
internal class PasskeySignIn(
    val rpId: String?,
    val challenge: ByteArray,
    /** Empty: any passkey of the site. */
    val allowed: List<ByteArray>,
) {
    fun allows(credentialId: ByteArray): Boolean =
        allowed.isEmpty() || allowed.any { it.contentEquals(credentialId) }

    companion object {
        fun parse(json: String): PasskeySignIn = parsing(json) { options ->
            PasskeySignIn(
                rpId = options.text("rpId"),
                challenge = fromBase64Url(options.getString("challenge")),
                allowed = options.credentialIds("allowCredentials"),
            )
        }
    }
}

private const val PUBLIC_KEY = "public-key"

private fun <T> parsing(json: String, read: (JSONObject) -> T): T = try {
    read(JSONObject(json))
} catch (_: JSONException) {
    throw BadRequest()
}

private fun JSONObject.text(name: String): String? =
    if (isNull(name)) null else optString(name).takeIf { it.isNotEmpty() }

private fun JSONArray?.objects(): List<JSONObject> =
    if (this == null) emptyList() else (0 until length()).mapNotNull { optJSONObject(it) }

/** Entries of a kind we do not know are left out, as the standard asks. */
private fun JSONObject.credentialIds(name: String): List<ByteArray> {
    val listed = optJSONArray(name).objects()
    val ids = listed.filter { it.optString("type") == PUBLIC_KEY }.map { fromBase64Url(it.getString("id")) }
    // Only unknown kinds must not turn into "any passkey".
    if (listed.isNotEmpty() && ids.isEmpty()) return listOf(ByteArray(0))
    return ids
}

/** The client data, and the hash that gets signed. */
internal class ClientData(val json: ByteArray, val hash: ByteArray) {
    companion object {
        const val CREATE = "webauthn.create"
        const val GET = "webauthn.get"

        /**
         * A trusted browser ([Caller.Browser]) makes its own client data and gives only its
         * hash; ours is then a stand-in it replaces. For anything else we make it, and a
         * hash the caller gave is ignored: signing it would let any app act as any site.
         */
        fun of(type: String, challenge: ByteArray, caller: Caller, suppliedHash: ByteArray?): ClientData {
            val json = json(type, challenge, caller).toByteArray()
            val hash = suppliedHash?.takeIf { caller is Caller.Browser } ?: sha256(json)
            if (hash.size != 32) throw BadRequest()
            return ClientData(json, hash)
        }

        /** In the member order of the standard's "limited verification algorithm". */
        private fun json(type: String, challenge: ByteArray, caller: Caller): String {
            val app = (caller as? Caller.App)?.let { ",\"androidPackageName\":${quoted(it.packageName)}" } ?: ""
            return "{\"type\":${quoted(type)},\"challenge\":\"${base64Url(challenge)}\"," +
                "\"origin\":${quoted(caller.origin)},\"crossOrigin\":false$app}"
        }

        private fun quoted(text: String): String = buildString {
            append('"')
            for (c in text) {
                when {
                    c == '"' || c == '\\' -> append('\\').append(c)
                    c < ' ' -> append("\\u%04x".format(c.code))
                    else -> append(c)
                }
            }
            append('"')
        }
    }
}

/** Reads the public key out of authenticator data the core made for a new passkey. */
internal object AttestedKey {
    // A P-256 SubjectPublicKeyInfo (RFC 5480) up to the point's coordinates.
    private val SPKI_PREFIX = bytes(
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01, 0x06, 0x08,
        0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00, 0x04,
    )

    // COSE_Key in canonical CBOR: {1: 2, 3: -7, -1: 1, -2: x, -3: y}.
    private val COSE_X = bytes(0xA5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20)
    private val COSE_Y = bytes(0x22, 0x58, 0x20)

    /** RP id hash, flags, counter and AAGUID come before the credential id's length. */
    private const val ID_LENGTH_AT = 32 + 1 + 4 + 16

    /** The key as DER, as `getPublicKey()` gives it in a browser. */
    fun spki(authenticatorData: ByteArray): ByteArray {
        if (authenticatorData.size < ID_LENGTH_AT + 2) throw BadRequest()
        val idLength = (authenticatorData[ID_LENGTH_AT].toInt() and 0xFF shl 8) or
            (authenticatorData[ID_LENGTH_AT + 1].toInt() and 0xFF)
        val key = ID_LENGTH_AT + 2 + idLength
        val x = key + COSE_X.size
        val y = x + 32 + COSE_Y.size
        if (authenticatorData.size < y + 32 ||
            !authenticatorData.copyOfRange(key, x).contentEquals(COSE_X) ||
            !authenticatorData.copyOfRange(x + 32, y).contentEquals(COSE_Y)
        ) {
            throw BadRequest()
        }
        return SPKI_PREFIX + authenticatorData.copyOfRange(x, x + 32) + authenticatorData.copyOfRange(y, y + 32)
    }

    private fun bytes(vararg values: Int) = ByteArray(values.size) { values[it].toByte() }
}

internal object Answer {
    fun registration(
        credentialId: ByteArray,
        authenticatorData: ByteArray,
        attestationObject: ByteArray,
        clientDataJson: ByteArray,
        credProps: Boolean,
    ): String = credential(
        credentialId,
        JSONObject()
            .put("clientDataJSON", base64Url(clientDataJson))
            .put("authenticatorData", base64Url(authenticatorData))
            .put("transports", JSONArray(listOf("internal", "hybrid")))
            .put("publicKeyAlgorithm", -7)
            .put("publicKey", base64Url(AttestedKey.spki(authenticatorData)))
            .put("attestationObject", base64Url(attestationObject)),
        JSONObject().apply { if (credProps) put("credProps", JSONObject().put("rk", true)) },
    )

    fun assertion(
        credentialId: ByteArray,
        authenticatorData: ByteArray,
        signature: ByteArray,
        userHandle: ByteArray,
        clientDataJson: ByteArray,
    ): String = credential(
        credentialId,
        JSONObject()
            .put("clientDataJSON", base64Url(clientDataJson))
            .put("authenticatorData", base64Url(authenticatorData))
            .put("signature", base64Url(signature))
            .apply { if (userHandle.isNotEmpty()) put("userHandle", base64Url(userHandle)) },
        JSONObject(),
    )

    private fun credential(id: ByteArray, response: JSONObject, extensions: JSONObject): String =
        JSONObject()
            .put("id", base64Url(id))
            .put("rawId", base64Url(id))
            .put("type", PUBLIC_KEY)
            .put("authenticatorAttachment", "platform")
            .put("response", response)
            .put("clientExtensionResults", extensions)
            .toString()
}
