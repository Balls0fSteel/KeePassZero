package app.vaultbadger.fill

import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.Until
import app.vaultbadger.core.now
import app.vaultbadger.ffi.Command
import app.vaultbadger.ffi.EntryEdit
import app.vaultbadger.ffi.SearchOptions
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.util.regex.Pattern

/** Suggestions, fills and saves at the login forms of another app and of a web page. */
class AutofillTest {
    private val phone = Phone()
    private val search = "Search in VaultBadger"

    @Before
    fun setUp() = phone.setUp()

    @After
    fun tearDown() = phone.tearDown()

    private fun state(): String = phone.find(By.textStartsWith("state:")).text

    private fun waitForState(wanted: Regex): String {
        phone.device.wait(Until.hasObject(By.text(wanted.toPattern())), Phone.WAIT)
        return state().also { assertTrue(it, wanted.matches(it)) }
    }

    private fun openForm(expected: String) {
        phone.start("LoginActivity")
        suggest(expected, By.text("User"), By.text("Password"))
    }

    /** Goes from field to field until the keyboard, which may have to start first, shows [expected]. */
    private fun suggest(expected: String, vararg fields: BySelector) =
        suggest(expected, fields.map { field -> { phone.tap(field) } })

    private fun suggest(expected: String, taps: List<() -> Unit>) {
        repeat(4) {
            for (tap in taps) {
                tap()
                if (phone.device.wait(Until.hasObject(By.text(expected)), 3_000) == true) return
            }
        }
        phone.see(expected)
    }

    @Test
    fun fillsAnAppsFormFromLocked() {
        phone.linkToClient(phone.unlock(), "Linked", "carl")
        phone.core.sessions.lock()
        openForm("Unlock VaultBadger")
        phone.tap("Unlock VaultBadger")
        phone.unlockByHand()
        phone.tap("Linked")
        waitForState(Regex("state:carl\\|pw-carl\\|"))
        assertFalse(phone.shows("test entry"))
    }

    @Test
    fun fillsAPasswordWithoutAUserNameField() {
        phone.linkToClient(phone.unlock(), "Linked", "carl")
        phone.start("LoginActivity") { putExtra("passwordOnly", "password") }
        suggest("Linked", By.text("Password"))
        phone.tap("Linked")
        waitForState(Regex("state:\\|pw-carl\\|"))
    }

    @Test
    fun savesANewPasswordWithoutOtherFields() {
        phone.unlock()
        phone.start("LoginActivity") { putExtra("passwordOnly", "newPassword") }
        phone.tap("Password")
        phone.see("Password").text = "test-only-1"
        submitForSave()
        phone.tapButton("Save")
        phone.see("Signed in")
        phone.saved { vault ->
            val entry = vault.entries("Fill test client", SearchOptions()).single()
            assertEquals("test-only-1", vault.reveal(entry.id, "Password").decodeToString())
        }
    }

    @Test
    fun fillsTheOneTimeCodeToo() {
        val otp = "otpauth://totp/x?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=8"
        phone.linkToClient(phone.unlock(), "Linked", "carl", listOf(EntryEdit.SetField("otp", otp, true)))
        openForm("Linked")
        phone.tap("Linked")
        waitForState(Regex("state:carl\\|pw-carl\\|[0-9]{8}"))
    }

    @Test
    fun fillsAnyEntryAfterAWarning() {
        phone.unlock()
        openForm(search)
        phone.see(search)
        assertFalse(phone.shows("test entry"))
        phone.tap(search)
        phone.seePart("not linked to the app Fill test client (${Phone.CLIENT})")
        phone.tap("test entry")
        waitForState(Regex("state:jdoe\\|hunter2\\|"))
    }

    @Test
    fun remembersTheEntryPickedForAnApp() {
        val session = phone.unlock()
        openForm(search)
        phone.tap(search)
        phone.tap("Offer the entry I pick for Fill test client from now on")
        phone.tap("test entry")
        waitForState(Regex("state:jdoe\\|hunter2\\|"))
        val link = "androidapp://${Phone.CLIENT}"
        repeat(50) {
            if (phone.saved { vault -> Logins.matching(vault, FillTarget.App(Phone.CLIENT), Wanted.PASSWORD) }.isEmpty()) {
                Thread.sleep(100)
            }
        }
        val entry = phone.saved { vault ->
            vault.entry(Logins.matching(vault, FillTarget.App(Phone.CLIENT), Wanted.PASSWORD).single().id)
        }
        assertEquals("test entry", entry.fields.first { it.name == "Title" }.value)
        // This entry had no address of its own.
        assertEquals(link, entry.fields.first { it.name == "URL" }.value)
        assertEquals(1, runBlocking { session.read { Logins.matching(it, FillTarget.App(Phone.CLIENT), Wanted.PASSWORD) } }.size)
    }

    @Test
    fun asksAgainWhenLockedSinceTheSuggestion() {
        phone.linkToClient(phone.unlock(), "Linked", "carl")
        openForm("Linked")
        phone.see("Linked")
        phone.core.sessions.lock()
        phone.tap("Linked")
        phone.unlockByHand()
        waitForState(Regex("state:carl\\|pw-carl\\|"))
    }

    private fun openPage(url: String?) {
        val session = phone.unlock()
        runBlocking {
            session.edit { vault ->
                val id = vault.apply(Command.AddEntry(vault.info().rootGroupId), now()).createdId!!
                val fields = listOf("Title" to "Web", "UserName" to "dora", "Password" to "pw-dora", "URL" to "https://example.com/x")
                listOf(Command.EditEntry(id, fields.map { (name, value) -> EntryEdit.SetField(name, value, null) }))
            }
        }
        phone.start("WebLoginActivity") { putExtra("url", url) }
        phone.find(By.textStartsWith("state:"))
        // By the ids of the page: newer web views do not report the placeholder as a hint.
        if (phone.device.wait(Until.hasObject(By.res("first")), 5_000) == true) return suggest(search, By.res("first"), By.res("second"))
        // Some web views report no ids of the page at all: then its two fields, in their order.
        val field = By.clazz("android.widget.EditText")
        phone.find(field)
        suggest(search, (0..1).map { i -> { phone.device.findObjects(field)[i].click() } })
    }

    @Test
    fun offersASitesLoginToATrustedBrowser() {
        phone.trustClient()
        openPage("https://login.example.com/")
        phone.tap("Web")
        waitForState(Regex("state:dora\\|pw-dora"))
    }

    @Test
    fun offersNothingWhereAnUnknownAppNamesTheSite() {
        openPage("https://login.example.com/")
        assertFalse(phone.shows("Web"))
        phone.tap(search)
        phone.seePart("says this page is from login.example.com. VaultBadger cannot check that.")
    }

    @Test
    fun offersNothingOnAPageWithoutASite() {
        phone.linkToClient(phone.unlock(), "Linked", "carl")
        openPage(null)
        assertFalse(phone.shows("Linked"))
        phone.tap(search)
        // The web view decides which: older ones name no site here, newer ones the base address.
        phone.find(By.text(Pattern.compile(".*(does not say which site this page is from|says this page is from example\\.com\\. VaultBadger cannot check that).*", Pattern.DOTALL)))
    }

    private fun typeAndSubmit(user: String, password: String) {
        phone.start("LoginActivity")
        phone.tap("Password")
        phone.see("User").text = user
        phone.see("Password").text = password
        submitForSave()
    }

    private fun submitForSave() {
        // Android 9 writes buttons in capitals.
        phone.tap(By.text(Pattern.compile("submit", Pattern.CASE_INSENSITIVE)))
        // Android's own question first.
        phone.tap(By.res("android", "autofill_save_yes"))
    }

    @Test
    fun savesANewLoginAndThenItsNewPassword() {
        phone.unlock()
        typeAndSubmit("emma", "test-only-1")
        phone.see("emma")
        phone.tapButton("Save")
        assertNotNull(phone.device.wait(Until.findObject(By.text("Signed in")), Phone.WAIT))
        val made = phone.saved { vault ->
            val entry = vault.entries("emma", SearchOptions()).single()
            assertEquals("androidapp://${Phone.CLIENT}", entry.url)
            assertEquals("Fill test client", entry.title)
            assertEquals("test-only-1", vault.reveal(entry.id, "Password").decodeToString())
            entry.id
        }

        typeAndSubmit("emma", "test-only-2")
        phone.see("Change the password of “Fill test client”")
        phone.tapButton("Save")
        assertNotNull(phone.device.wait(Until.findObject(By.text("Signed in")), Phone.WAIT))
        phone.saved { vault ->
            assertEquals(made, vault.entries("emma", SearchOptions()).single().id)
            assertEquals("test-only-2", vault.reveal(made, "Password").decodeToString())
            assertEquals("test-only-1", vault.revealHistory(made, 0u, "Password").decodeToString())
        }
    }

    @Test
    fun savesFromLockedAndSaysWhyItFailed() {
        TestFiles.refuseWrites = true
        typeAndSubmit("emma", "test-only-1")
        phone.unlockByHand()
        phone.tapButton("Save")
        phone.seePart("The login is kept safe on this phone")
        TestFiles.refuseWrites = false
        phone.tapButton("Try again")
        assertNotNull(phone.device.wait(Until.findObject(By.text("Signed in")), Phone.WAIT))
        assertEquals(1, phone.saved { it.entries("emma", SearchOptions()).size })
    }
}
