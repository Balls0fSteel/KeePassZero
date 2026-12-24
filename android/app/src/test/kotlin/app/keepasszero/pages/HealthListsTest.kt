package app.keepasszero.pages

import app.keepasszero.ffi.EntrySummary
import app.keepasszero.ffi.HealthItem
import app.keepasszero.ffi.HealthReport
import app.keepasszero.ffi.PasswordExpiry
import app.keepasszero.ffi.StrengthRating
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HealthListsTest {
    private fun entry(title: String?, expires: Long? = null) = EntrySummary(
        id = title.orEmpty(), groupId = "2", title = title, userName = null, url = null, tags = emptyList(), iconId = null, customIconId = null,
        modified = null, expiresAt = expires, hasPassword = true, attachmentCount = 0u, inRecycleBin = false, hasOtp = false, hasPasskey = false,
    )

    private fun item(title: String, group: UInt? = null, weak: Boolean = false, expiry: PasswordExpiry? = null, expires: Long? = null) = HealthItem(
        entry(title, expires), if (weak) StrengthRating.WEAK else null, emptyList(), if (group == null) 0u else 1u, group, expiry,
    )

    private fun List<HealthItem>.titles() = map { it.entry.title }

    @Test
    fun entriesThatShareAPasswordStayTogether() {
        val lists = HealthLists(
            HealthReport(9u, listOf(item("b", 1u, weak = true), item("x", 0u), item("c"), item("a", 1u, weak = true), item("W", 0u)), emptyList())
        )
        assertEquals(listOf(listOf("a", "b"), listOf("W", "x")), lists.reused.map { it.titles() })
        // As reported: the weakest first.
        assertEquals(listOf("b", "a"), lists.weak.titles())
        assertEquals(9, lists.checked)
        assertFalse(lists.hasNoProblems)
    }

    @Test
    fun expiredOnesByDate() {
        val lists = HealthLists(
            HealthReport(
                0u,
                listOf(
                    item("new", expiry = PasswordExpiry.EXPIRED, expires = 20), item("next", expiry = PasswordExpiry.SOON, expires = 30),
                    item("old", expiry = PasswordExpiry.EXPIRED, expires = 10),
                ),
                emptyList(),
            )
        )
        assertEquals(listOf("old", "new"), lists.expired.titles())
        assertEquals(listOf("next"), lists.soon.titles())
    }

    @Test
    fun leavingEntriesOutIsNoProblem() {
        val lists = HealthLists(HealthReport(3u, emptyList(), listOf(entry("b"), entry(null), entry("A"))))
        assertTrue(lists.hasNoProblems)
        assertEquals(listOf(null, "A", "b"), lists.notChecked.map { it.title })
    }
}
