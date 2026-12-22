package app.keepasszero.pages

import app.keepasszero.ffi.EntrySummary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CodeLinkTest {
    private fun entry(title: String?, user: String? = null, url: String? = null) = EntrySummary(
        id = "1", groupId = "2", title = title, userName = user, url = url, tags = emptyList(), iconId = null, customIconId = null,
        modified = null, expiresAt = null, hasPassword = true, attachmentCount = 0u, inRecycleBin = false, hasOtp = false, hasPasskey = false,
    )

    private fun link(issuer: String?, account: String?) = CodeLink("", issuer, account)

    @Test
    fun theServiceIsFoundInTitleOrAddress() {
        val link = link("Git Hub", "ann")
        assertEquals(1, link.score(entry("GitHub")))
        assertEquals(1, link.score(entry("Code", url = "https://github.com/login")))
        assertEquals(1, link.score(entry("Code", url = "github.com")))
        assertEquals(2, link.score(entry("github work", "ANN")))
        assertNull(link.score(entry("Bank", "ann", "https://bank.example")))
        assertNull(link.score(entry("Bank", url = "not a url at all")))
    }

    @Test
    fun accentsDoNotMatter() = assertEquals(1, link("Caf\u00e9", null).score(entry("cafe")))

    @Test
    fun aShortServiceNeedsTheWholeTitle() {
        assertNull(link("X", null).score(entry("Xbox")))
        assertEquals(1, link("X", null).score(entry("x")))
    }

    @Test
    fun anAccountCountsAloneOnlyWithoutAService() {
        assertEquals(1, link(null, "ann@example.com").score(entry("Bank", "Ann@example.com")))
        assertNull(link("Shop", "ann@example.com").score(entry("Bank", "ann@example.com")))
        assertNull(link(null, null).score(entry("Bank")))
    }
}
