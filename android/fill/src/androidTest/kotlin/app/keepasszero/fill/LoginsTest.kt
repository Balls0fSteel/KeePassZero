package app.keepasszero.fill

import app.keepasszero.core.now
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntryEdit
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

    @Test
    fun aLookalikeSiteGetsNothing() {
        phone.unlock()
        add("Secure", "https://example.com")
        assertEquals(emptyList<String>(), offered(FillTarget.Site("https://example.com.evil.test")))
        assertEquals(emptyList<String>(), offered(FillTarget.Site("https://notexample.com")))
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
