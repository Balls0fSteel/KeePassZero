package app.vaultbadger.fill

import app.vaultbadger.core.now
import app.vaultbadger.ffi.Command
import app.vaultbadger.ffi.EntryEdit
import app.vaultbadger.ffi.SearchOptions
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

/** Which entries are offered without a search. */
class LoginsTest {
    private val phone = Phone()

    @Before
    fun setUp() = phone.setUp()

    @After
    fun tearDown() = phone.tearDown()

    private fun offered(target: FillTarget): List<String> = runBlocking {
        phone.session().read { Logins.matching(it, target, Wanted.PASSWORD) }.map { it.title }.sorted()
    }

    private fun add(title: String, url: String) = runBlocking {
        phone.session().edit { vault ->
            val id = vault.apply(Command.AddEntry(vault.info().rootGroupId), now()).createdId!!
            val fields = listOf("Title" to title, "Password" to "pw", "URL" to url)
            listOf(Command.EditEntry(id, fields.map { (name, value) -> EntryEdit.SetField(name, value, null) }))
        }
    }

    @Test
    fun anHttpPageGetsOnlyHttpLogins() {
        phone.unlock()
        add("Secure", "https://example.com/x")
        add("Plain", "http://example.com/x")
        assertEquals(listOf("Plain"), offered(FillTarget.Site("http://login.example.com")))
        assertEquals(listOf("Plain", "Secure"), offered(FillTarget.Site("https://login.example.com")))
    }

    /** Android gives an app's web page without its port: a router or NAS on a port is still offered. */
    @Test
    fun aPortAndroidDoesNotGiveDoesNotHideALogin() {
        phone.unlock()
        add("Router", "https://192.0.2.7:5001/login")
        add("Local", "http://localhost:8123/login.html")
        assertEquals(listOf("Router"), offered(FillTarget.Site("https://192.0.2.7", anyPort = true)))
        assertEquals(listOf("Local"), offered(FillTarget.Site("http://localhost", anyPort = true)))
        // An http address of another host does not open an https login to a page without encryption.
        add("Bank", "https://bank.example")
        val bank = runBlocking { phone.session().read { it.entries("Bank", SearchOptions()).single().id } }
        runBlocking { remember(phone.session(), bank, FillTarget.Site("http://other.example")) }
        assertEquals(emptyList<String>(), offered(FillTarget.Site("http://bank.example", anyPort = true)))
        assertEquals(listOf("Bank"), offered(FillTarget.Site("https://bank.example", anyPort = true)))
        // A port that is known still has to be the entry's.
        assertEquals(emptyList<String>(), offered(FillTarget.Site("https://192.0.2.7")))
    }

    @Test
    fun aLookalikeSiteGetsNothing() {
        phone.unlock()
        add("Secure", "https://example.com")
        assertEquals(emptyList<String>(), offered(FillTarget.Site("https://example.com.evil.test")))
        assertEquals(emptyList<String>(), offered(FillTarget.Site("https://notexample.com")))
    }

    @Test
    fun aRememberedAppKeepsTheEntrysOwnAddresses() {
        phone.unlock()
        add("Shop", "https://example.com")
        val app = FillTarget.App("com.example.shop")
        val id = runBlocking { phone.session().read { Logins.search(it, "Shop", Wanted.PASSWORD) }.single().id }
        runBlocking { remember(phone.session(), id, app) }
        runBlocking { remember(phone.session(), id, FillTarget.Site("https://shop.test/login?x=1")) }
        assertEquals(listOf("Shop"), offered(app))
        assertEquals(listOf("Shop"), offered(FillTarget.Site("https://shop.test")))
        assertEquals(listOf("Shop"), offered(FillTarget.Site("https://example.com")))
        val urls = runBlocking { phone.session().read { it.entry(id) } }.fields.filter { "URL" in it.name }
        assertEquals(
            mapOf("URL" to "https://example.com", "KP2A_URL" to "androidapp://com.example.shop", "KP2A_URL_1" to "https://shop.test"),
            urls.associate { it.name to it.value },
        )
    }

    @Test
    fun anAppGetsOnlyLoginsWithItsExactName() {
        phone.unlock()
        add("Mine", "androidapp://com.example.shop")
        add("Other", "androidapp://com.example.shop.fake")
        add("Site", "https://com.example.shop")
        assertEquals(listOf("Mine"), offered(FillTarget.App("com.example.shop")))
        assertEquals(emptyList<String>(), offered(FillTarget.App("com.example")))
        assertEquals(emptyList<String>(), offered(FillTarget.Claimed("com.example.shop", "example.com")))
    }
}
