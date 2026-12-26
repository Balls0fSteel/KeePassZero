package app.keepasszero.fill

import android.app.Activity
import android.os.Bundle
import android.util.Base64
import androidx.test.filters.SdkSuppress
import androidx.test.uiautomator.By
import app.keepasszero.core.CoreServices
import app.keepasszero.core.DatabaseRef
import app.keepasszero.core.Failure
import app.keepasszero.core.QuickUnlock
import app.keepasszero.core.Sessions
import app.keepasszero.core.UnlockInput
import app.keepasszero.core.UnlockOutcome
import app.keepasszero.core.now
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntryEdit
import app.keepasszero.fill.passkey.Caller
import app.keepasszero.fill.passkey.base64Url
import app.keepasszero.fill.passkey.fromBase64Url
import app.keepasszero.fill.passkey.sha256
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.security.KeyFactory
import java.security.Signature
import java.security.spec.X509EncodedKeySpec
import java.util.concurrent.atomic.AtomicInteger

/** Passkeys and passwords through Android's own sheet, asked for by another app. */
@SdkSuppress(minSdkVersion = 34)
class PasskeyTest {
    private val phone = Phone()
    private val hash = ByteArray(32) { it.toByte() }

    @Before
    fun setUp() = phone.setUp()

    @After
    fun tearDown() = phone.tearDown()

    private fun creation(exclude: String = "") = """{"rp":{"id":"example.com","name":"Example"},
        "user":{"id":"dXNlci0x","name":"anna@example.com","displayName":"Anna"},"challenge":"Y2hhbGxlbmdl",
        "pubKeyCredParams":[{"type":"public-key","alg":-7}],"excludeCredentials":[$exclude],
        "authenticatorSelection":{"residentKey":"required","userVerification":"required"},"extensions":{"credProps":true}}"""

    private fun signIn(allow: String = "") =
        """{"challenge":"c2lnbi1pbg","rpId":"example.com","allowCredentials":[$allow],"userVerification":"required"}"""

    private fun credential(id: String) = """{"type":"public-key","id":"$id"}"""

    private fun askToCreate(json: String = creation(), browser: Boolean = false) {
        phone.ask("create-passkey") {
            putExtra("json", json)
            if (browser) asBrowser()
        }
        phone.tap("Continue")
    }

    private fun android.content.Intent.asBrowser() {
        putExtra("origin", "https://example.com")
        putExtra("hash", Base64.encodeToString(hash, Base64.URL_SAFE))
    }

    private fun Bundle.json(): JSONObject = JSONObject(getString("json") ?: throw AssertionError(getString("error")))

    private fun create(browser: Boolean = false): JSONObject {
        askToCreate(browser = browser)
        phone.tapButton("Save passkey")
        return phone.answer().json()
    }

    private fun appOrigin(): String {
        val info = phone.context.packageManager.getPackageInfo(
            Phone.CLIENT, android.content.pm.PackageManager.GET_SIGNING_CERTIFICATES,
        )
        return Caller.appOrigin(info.signingInfo!!.apkContentsSigners[0].toByteArray())
    }

    private fun assertSigned(answer: JSONObject, made: JSONObject, clientDataHash: ByteArray) {
        assertEquals(made.getString("id"), answer.getString("id"))
        val response = answer.getJSONObject("response")
        val data = fromBase64Url(response.getString("authenticatorData"))
        assertArrayEquals(sha256("example.com".toByteArray()), data.copyOf(32))
        assertEquals(base64Url("user-1".toByteArray()), response.getString("userHandle"))
        val key = KeyFactory.getInstance("EC").generatePublic(
            X509EncodedKeySpec(fromBase64Url(made.getJSONObject("response").getString("publicKey"))),
        )
        assertTrue(
            Signature.getInstance("SHA256withECDSA").run {
                initVerify(key)
                update(data + clientDataHash)
                verify(fromBase64Url(response.getString("signature")))
            },
        )
    }

    private fun savedPasskeys() = phone.saved { vault -> vault.passkeys("example.com").map { it.userName } }

    @Test
    fun anAppMakesAPasskeyAndSignsInWithIt() {
        phone.unlock()
        askToCreate()
        phone.seePart("wants to create a passkey for example.com")
        phone.see(Phone.CLIENT)
        assertTrue(phone.noAnswerYet())
        phone.tapButton("Save passkey")
        val made = phone.answer().json()
        assertEquals(listOf("anna@example.com"), savedPasskeys())
        val client = JSONObject(fromBase64Url(made.getJSONObject("response").getString("clientDataJSON")).decodeToString())
        assertEquals("webauthn.create", client.getString("type"))
        assertEquals("Y2hhbGxlbmdl", client.getString("challenge"))
        assertEquals(appOrigin(), client.getString("origin"))
        assertEquals(Phone.CLIENT, client.getString("androidPackageName"))
        assertTrue(made.getJSONObject("clientExtensionResults").getJSONObject("credProps").getBoolean("rk"))

        // An app may send a hash of its own: it must not get it signed.
        phone.ask("get") {
            putExtra("json", signIn(credential(made.getString("id"))))
            putExtra("hash", Base64.encodeToString(hash, Base64.URL_SAFE))
        }
        phone.tap("Continue")
        phone.seePart("wants to sign in to example.com with your passkey")
        phone.tapButton("Sign in")
        val answer = phone.answer().json()
        val signed = fromBase64Url(answer.getJSONObject("response").getString("clientDataJSON"))
        assertEquals(appOrigin(), JSONObject(signed.decodeToString()).getString("origin"))
        assertSigned(answer, made, sha256(signed))
    }

    @Test
    fun aTrustedBrowserGetsItsOwnHashSigned() {
        phone.trustClient()
        phone.unlock()
        val made = create(browser = true)
        phone.ask("get") {
            putExtra("json", signIn())
            asBrowser()
        }
        phone.tap("Continue")
        assertSigned(phone.answer().json(), made, hash)
    }

    @Test
    fun anUnknownBrowserIsRefused() {
        phone.unlock()
        phone.ask("create-passkey") {
            putExtra("json", creation())
            asBrowser()
        }
        assertTrue(phone.answer().getString("error")!!.isNotEmpty())
        phone.ask("get") {
            putExtra("json", signIn())
            asBrowser()
        }
        assertTrue(phone.answer().getString("error")!!.contains("NO_CREDENTIAL"))
        assertEquals(emptyList<String>(), savedPasskeys())
    }

    @Test
    fun worksFromLocked() {
        askToCreate()
        phone.unlockByHand()
        phone.tapButton("Save passkey")
        val made = phone.answer().json()
        phone.core.sessions.lock()

        phone.ask("get") { putExtra("json", signIn()) }
        phone.tap("Continue")
        phone.unlockByHand()
        // Back in Android's sheet, now with the passkey.
        phone.see("anna@example.com")
        phone.tap("Continue")
        phone.tapButton("Sign in")
        val answer = phone.answer().json()
        assertSigned(answer, made, sha256(fromBase64Url(answer.getJSONObject("response").getString("clientDataJSON"))))
    }

    @Test
    fun quickUnlockNeedsNoTyping() {
        val prompts = AtomicInteger()
        // Stands in for the fingerprint prompt, which nobody can answer here.
        Fill.testServices = object : CoreServices by phone.core {
            override val quickUnlock = object : QuickUnlock by phone.core.quickUnlock {
                override fun isReady(databaseId: String) = true
                override suspend fun unwrap(activity: Activity, databaseId: String): ByteArray? =
                    // The first time the user cancels.
                    if (prompts.incrementAndGet() == 1) null else ByteArray(1)
            }
            override val sessions = object : Sessions by phone.core.sessions {
                override suspend fun unlock(database: DatabaseRef, quick: ByteArray, allowUnusualCost: Boolean) =
                    phone.core.sessions.unlock(database, UnlockInput("demopass".toByteArray(), null))
            }
        }
        askToCreate()
        phone.tapButton("Unlock with fingerprint or face")
        phone.tapButton("Save passkey")
        phone.answer().json()
        assertEquals(2, prompts.get())
    }

    @Test
    fun aDatabaseOfUnusualCostIsOpenedInTheAppFirst() {
        var allowed = false
        Fill.testServices = object : CoreServices by phone.core {
            override val sessions = object : Sessions by phone.core.sessions {
                override suspend fun unlock(database: DatabaseRef, input: UnlockInput): UnlockOutcome {
                    allowed = allowed || input.allowUnusualCost
                    return UnlockOutcome.Failed(Failure.UNUSUAL_COST)
                }
            }
        }
        askToCreate()
        phone.unlockByHand()
        phone.seePart("Open it in KeePassZero first")
        assertFalse(allowed)
        phone.tap(By.desc("Close"))
        assertTrue(phone.answer().getString("error")!!.contains("USER_CANCELED"))
    }

    @Test
    fun aWrongPasswordIsSaidAndCanBeTypedAgain() {
        askToCreate()
        phone.unlockByHand("wrong")
        phone.see("The password or key file is wrong.")
        phone.type("demopass")
        phone.see("••••••••")
        phone.unlockByHand()
        phone.tapButton("Save passkey")
        phone.answer().json()
    }

    @Test
    fun anAccountThatHasAPasskeyIsNotGivenAnother() {
        phone.unlock()
        val made = create()
        askToCreate(creation(credential(made.getString("id"))))
        phone.seePart("already has a passkey for this account")
        phone.tap(By.desc("Close"))
        assertTrue(phone.answer().getString("error")!!.contains("INVALID_STATE_ERROR"))
        assertEquals(1, savedPasskeys().size)
    }

    @Test
    fun cancellingTellsTheSiteAndSavesNothing() {
        phone.unlock()
        askToCreate()
        phone.tap(By.desc("Close"))
        assertTrue(phone.answer().getString("error")!!.contains("USER_CANCELED"))
        assertEquals(emptyList<String>(), savedPasskeys())
    }

    @Test
    fun theSiteHearsOfAPasskeyOnlyAfterTheSave() {
        phone.unlock()
        askToCreate()
        TestFiles.refuseWrites = true
        phone.tapButton("Save passkey")
        phone.seePart("The site does not have the passkey yet.")
        assertTrue(phone.noAnswerYet())
        phone.tapButton("Try again")
        phone.seePart("The site does not have the passkey yet.")
        assertTrue(phone.noAnswerYet())
        TestFiles.refuseWrites = false
        phone.tapButton("Try again")
        phone.answer().json()
        assertEquals(1, savedPasskeys().size)
    }

    @Test
    fun aPasskeyTheSiteNeverGotIsTakenOut() {
        val session = phone.unlock()
        askToCreate()
        TestFiles.refuseWrites = true
        phone.tapButton("Save passkey")
        phone.seePart("The site does not have the passkey yet.")
        phone.tap(By.desc("Close"))
        assertTrue(phone.answer().getString("error")!!.contains("USER_CANCELED"))
        TestFiles.refuseWrites = false
        runBlocking {
            repeat(50) {
                if (session.read { it.passkeys("example.com") }.isNotEmpty()) kotlinx.coroutines.delay(100)
            }
            session.save()
        }
        assertEquals(emptyList<String>(), savedPasskeys())
    }

    /** A login for the site of the test request, made before. */
    private fun addLogin(user: String): String = runBlocking {
        phone.session().edit { vault ->
            val id = vault.apply(Command.AddEntry(vault.info().rootGroupId), now()).createdId!!
            val fields = listOf("Title" to "My account", "UserName" to user, "Password" to "pw", "URL" to "https://www.example.com")
            listOf(Command.EditEntry(id, fields.map { (name, value) -> EntryEdit.SetField(name, value, null) }))
        }.createdId!!
    }

    @Test
    fun aPasskeyJoinsTheLoginOfItsAccount() {
        phone.unlock()
        val login = addLogin("anna@example.com")
        askToCreate()
        phone.seePart("Add to “My account”")
        phone.tapButton("Save passkey")
        phone.answer().json()
        phone.saved { vault ->
            assertEquals(listOf(login), vault.passkeys("example.com").map { it.entryId })
            assertEquals("My account", vault.entry(login).fields.first { it.name == "Title" }.value)
        }
    }

    @Test
    fun aPasskeyTheSiteNeverGotLeavesItsLogin() {
        val session = phone.unlock()
        val login = addLogin("anna@example.com")
        askToCreate()
        TestFiles.refuseWrites = true
        phone.tapButton("Save passkey")
        phone.seePart("The site does not have the passkey yet.")
        phone.tap(By.desc("Close"))
        assertTrue(phone.answer().getString("error")!!.contains("USER_CANCELED"))
        TestFiles.refuseWrites = false
        runBlocking {
            repeat(50) {
                if (session.read { it.passkeys("example.com") }.isNotEmpty()) kotlinx.coroutines.delay(100)
            }
            session.save()
        }
        assertEquals(emptyList<String>(), savedPasskeys())
        phone.saved { vault -> assertTrue(vault.entry(login).fields.any { it.name == "Password" && it.hasValue }) }
    }

    @Test
    fun keepsAndGivesPasswords() {
        phone.unlock()
        phone.ask("create-password") {
            putExtra("user", "bert")
            putExtra("password", "test-only-1")
        }
        phone.tap("Continue")
        phone.tapButton("Save")
        assertEquals("saved", phone.answer().getString("json"))
        phone.ask("get") { putExtra("password", true) }
        phone.see("bert")
        phone.tap("Continue")
        val answer = phone.answer()
        assertEquals("bert", answer.getString("user"))
        assertEquals("test-only-1", answer.getString("password"))
    }

    @Test
    fun givesAnyEntryAfterAWarning() {
        val session = phone.unlock()
        // Android shows its sheet only when something matches.
        phone.linkToClient(session, "Linked", "carl")
        phone.ask("get") { putExtra("password", true) }
        phone.see("carl")
        phone.tap("Sign-in options")
        phone.tap("Search in KeePassZero")
        phone.see("Suggested")
        phone.seePart("not linked to the app Fill test client")
        phone.tap("jdoe")
        val answer = phone.answer()
        assertEquals("jdoe", answer.getString("user"))
        assertEquals("hunter2", answer.getString("password"))
    }

    @Test
    fun staysOutOfTheWayWhenNothingMatches() {
        phone.unlock()
        phone.ask("get") { putExtra("password", true) }
        assertTrue(phone.answer().getString("error")!!.contains("NO_CREDENTIAL"))
    }
}
