package app.keepasszero.fill

import app.keepasszero.fill.passkey.Answer
import app.keepasszero.fill.passkey.AttestedKey
import app.keepasszero.fill.passkey.BadRequest
import app.keepasszero.fill.passkey.Caller
import app.keepasszero.fill.passkey.ClientData
import app.keepasszero.fill.passkey.PasskeyCreation
import app.keepasszero.fill.passkey.PasskeySignIn
import app.keepasszero.fill.passkey.RelyingParty
import app.keepasszero.fill.passkey.base64Url
import app.keepasszero.fill.passkey.fromBase64Url
import app.keepasszero.fill.passkey.sha256
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.math.BigInteger
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.Signature
import java.security.interfaces.ECPublicKey
import java.security.spec.ECGenParameterSpec
import java.security.spec.X509EncodedKeySpec

class WebAuthnTest {
    private val creation = """{"rp":{"id":"example.com","name":"Example"},
        "user":{"id":"dXNlcg","name":"anna","displayName":"Anna"},"challenge":"Y2hhbGxlbmdl",
        "pubKeyCredParams":[{"type":"public-key","alg":-257},{"type":"public-key","alg":-7}],
        "excludeCredentials":[{"type":"public-key","id":"AQID"},{"type":"other","id":"BAUG"}],
        "extensions":{"credProps":true}}"""
    private val browser = Caller.Browser("https://example.com")
    private val app = Caller.App("com.example.app", "Example", Caller.appOrigin(byteArrayOf(1, 2, 3)))

    @Test
    fun readsACreationRequest() {
        val options = PasskeyCreation.parse(creation)
        assertEquals("example.com", options.rpId)
        assertEquals("anna", options.userName)
        assertEquals("user", options.userHandle.decodeToString())
        assertEquals("challenge", options.challenge.decodeToString())
        assertTrue(options.acceptsEs256)
        assertTrue(options.wantsCredProps)
        assertEquals(1, options.excluded.size)
        assertArrayEquals(byteArrayOf(1, 2, 3), options.excluded[0])
    }

    @Test
    fun knowsWhenTheSiteTakesNoEs256() {
        assertFalse(PasskeyCreation.parse(creation.replace(""","alg":-7""", ""","alg":-8""")).acceptsEs256)
        assertTrue(PasskeyCreation.parse(creation.replace(Regex(""""pubKeyCredParams":\[[^]]*],"""), "")).acceptsEs256)
        assertFalse(PasskeyCreation.parse(creation.replace("\"public-key\",\"alg\"", "\"other\",\"alg\"")).acceptsEs256)
    }

    @Test
    fun refusesBrokenRequestsWithoutQuotingThem() {
        listOf(
            "", "[]", "{}", creation.dropLast(1), creation.replace("dXNlcg", ""), creation.replace("dXNlcg", "A".repeat(100)),
            creation.replace("Y2hhbGxlbmdl", "***"), creation.replace("AQID", "=?="),
        ).forEach {
            val error = assertThrows(BadRequest::class.java) { PasskeyCreation.parse(it) }
            assertEquals("bad request", error.message)
            assertNull(error.cause)
        }
        assertThrows(BadRequest::class.java) { PasskeySignIn.parse("{}") }
    }

    @Test
    fun readsASignInRequest() {
        val any = PasskeySignIn.parse("""{"challenge":"AQ==","rpId":"example.com"}""")
        assertTrue(any.allows(byteArrayOf(9)))
        val one = PasskeySignIn.parse("""{"challenge":"AQ","allowCredentials":[{"type":"public-key","id":"AQID"}]}""")
        assertNull(one.rpId)
        assertTrue(one.allows(byteArrayOf(1, 2, 3)))
        assertFalse(one.allows(byteArrayOf(9)))
        // A list of kinds we do not know is not an empty list.
        val unknown = PasskeySignIn.parse("""{"challenge":"AQ","allowCredentials":[{"type":"x","id":"AQID"}]}""")
        assertFalse(unknown.allows(byteArrayOf(1, 2, 3)))
    }

    @Test
    fun signsTheBrowsersHashAndNeverAnApps() {
        val given = ByteArray(32) { 7 }
        val challenge = "challenge".toByteArray()
        assertArrayEquals(given, ClientData.of(ClientData.GET, challenge, browser, given).hash)

        val own = ClientData.of(ClientData.GET, challenge, app, given)
        assertFalse(own.hash.contentEquals(given))
        assertArrayEquals(sha256(own.json), own.hash)
        assertEquals(
            """{"type":"webauthn.get","challenge":"Y2hhbGxlbmdl","origin":"${app.origin}",""" +
                """"crossOrigin":false,"androidPackageName":"com.example.app"}""",
            own.json.decodeToString(),
        )
        assertThrows(BadRequest::class.java) { ClientData.of(ClientData.GET, challenge, browser, ByteArray(31)) }
    }

    @Test
    fun makesClientDataForABrowserWithoutAHash() {
        val data = ClientData.of(ClientData.CREATE, byteArrayOf(1), Caller.Browser("https://a.example\"\\"), null)
        val json = JSONObject(data.json.decodeToString())
        assertEquals("https://a.example\"\\", json.getString("origin"))
        assertEquals("webauthn.create", json.getString("type"))
        assertFalse(json.has("androidPackageName"))
    }

    @Test
    fun namesAnAppByItsCertificate() {
        assertEquals("android:apk-key-hash:A5BYxvLAy0ksUzsKTRTvd8wPeKvMztUofYShogEc-4E", app.origin)
    }

    @Test
    fun checksWhichSiteACallerMayName() {
        assertEquals("login.example.com", RelyingParty.of("Login.Example.com", browser))
        assertEquals("example.com", RelyingParty.of(null, browser))
        assertEquals("localhost", RelyingParty.of("localhost", Caller.Browser("http://localhost:8080")))
        assertEquals("example.com", RelyingParty.of("example.com", app))
        assertNull(RelyingParty.of(null, app))
        listOf(
            "localhost", "com", "example.com.", "https://example.com", "example.com/x", "192.0.2.1", "[::1]", "a..b", "-a.example",
            "", "exa mple.com", "example.com:443", "a@example.com", "x".repeat(64) + ".com", "пример.example",
        ).forEach { assertNull(RelyingParty.of(it, app)) }
    }

    @Test
    fun givesThePublicKeyAsJavaDoes() {
        repeat(20) {
            val key = newKey().public as ECPublicKey
            assertArrayEquals(key.encoded, AttestedKey.spki(authenticatorData(key, ByteArray(32) { 5 })))
        }
        val key = newKey().public as ECPublicKey
        val good = authenticatorData(key, ByteArray(32))
        assertThrows(BadRequest::class.java) { AttestedKey.spki(good.copyOf(good.size - 1)) }
        assertThrows(BadRequest::class.java) { AttestedKey.spki(ByteArray(10)) }
        assertThrows(BadRequest::class.java) { AttestedKey.spki(good.copyOf().also { it[55 + 32 + 4] = 0x27 }) }
    }

    @Test
    fun answersARegistration() {
        val key = newKey().public as ECPublicKey
        val id = ByteArray(32) { 5 }
        val data = authenticatorData(key, id)
        val json = JSONObject(Answer.registration(id, data, byteArrayOf(1), byteArrayOf(2), credProps = true))
        assertEquals(base64Url(id), json.getString("id"))
        assertEquals(json.getString("id"), json.getString("rawId"))
        assertEquals("public-key", json.getString("type"))
        assertEquals("platform", json.getString("authenticatorAttachment"))
        assertTrue(json.getJSONObject("clientExtensionResults").getJSONObject("credProps").getBoolean("rk"))
        val response = json.getJSONObject("response")
        assertEquals("[\"internal\",\"hybrid\"]", response.getJSONArray("transports").toString())
        assertEquals(-7, response.getInt("publicKeyAlgorithm"))
        assertEquals(base64Url(data), response.getString("authenticatorData"))
        assertEquals("AQ", response.getString("attestationObject"))
        assertEquals("Ag", response.getString("clientDataJSON"))
        val spki = fromBase64Url(response.getString("publicKey"))
        assertEquals(key, KeyFactory.getInstance("EC").generatePublic(X509EncodedKeySpec(spki)))
        assertFalse(json.toString().contains("="))
    }

    @Test
    fun answersASignInThatVerifies() {
        val pair = newKey()
        val client = ClientData.of(ClientData.GET, "challenge".toByteArray(), app, null)
        val data = ByteArray(37) { 3 }
        val signature = Signature.getInstance("SHA256withECDSA").run {
            initSign(pair.private)
            update(data + client.hash)
            sign()
        }
        val json = JSONObject(Answer.assertion(byteArrayOf(1), data, signature, "user".toByteArray(), client.json))
        val response = json.getJSONObject("response")
        assertEquals(0, json.getJSONObject("clientExtensionResults").length())
        assertEquals("dXNlcg", response.getString("userHandle"))
        val signed = fromBase64Url(response.getString("authenticatorData")) + sha256(fromBase64Url(response.getString("clientDataJSON")))
        assertTrue(
            Signature.getInstance("SHA256withECDSA").run {
                initVerify(pair.public)
                update(signed)
                verify(fromBase64Url(response.getString("signature")))
            },
        )
        assertFalse(JSONObject(Answer.assertion(byteArrayOf(1), data, signature, ByteArray(0), client.json)).getJSONObject("response").has("userHandle"))
        assertNotNull(json.getString("id"))
    }

    private fun newKey() = KeyPairGenerator.getInstance("EC").run {
        initialize(ECGenParameterSpec("secp256r1"))
        generateKeyPair()
    }

    /** As CTAP2 lays it out, with the key in canonical CBOR. */
    private fun authenticatorData(key: ECPublicKey, id: ByteArray): ByteArray {
        fun number(value: BigInteger) = value.toByteArray().let { ByteArray(maxOf(0, 32 - it.size)) + it.takeLast(32) }
        fun hex(text: String) = text.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
        return ByteArray(32) + byteArrayOf(0x5D) + ByteArray(4) + ByteArray(16) + byteArrayOf(0, id.size.toByte()) + id +
            hex("a5010203262001215820") + number(key.w.affineX) + hex("225820") + number(key.w.affineY)
    }
}
