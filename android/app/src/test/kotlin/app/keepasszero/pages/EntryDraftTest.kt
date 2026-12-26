package app.keepasszero.pages

import app.keepasszero.ffi.EntryEdit
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EntryDraftTest {
    private val old = EntryDraft(
        title = "Mail", userName = "ann", password = "one", url = "example.com", tags = "work, home",
        fields = listOf(FieldDraft("PIN", "1234", true), FieldDraft("Hint", "blue", false)),
        files = listOf(FileDraft("a.txt", 3)), codeFields = listOf("TOTP Seed", "TOTP Settings"), iconId = 3,
    )

    @Test
    fun nothingChangedGivesNoEdits() = assertEquals(emptyList<EntryEdit>(), old.copy().changes(old))

    @Test
    fun onlyTheChangedFieldIsWritten() =
        assertEquals(listOf(EntryEdit.SetField(PASSWORD, "two", null)), old.copy(password = "two").changes(old))

    @Test
    fun tagsWrittenAnotherWayAreNoChange() = assertTrue(old.copy(tags = "work;home ,").changes(old).isEmpty())

    @Test
    fun theTagOfAFavoriteIsKeptUnseen() {
        val favorite = old.copy(favoriteTags = listOf("Favorite"))
        assertTrue(favorite.copy(title = "Post").changes(favorite).none { it is EntryEdit.SetTags })
        assertEquals(listOf(EntryEdit.SetTags("work;Favorite")), favorite.copy(tags = "work").changes(favorite))
        assertEquals(listOf(EntryEdit.SetTags("Favorite")), favorite.copy(tags = "").changes(favorite))
        assertEquals(listOf(EntryEdit.SetTags("Favorite;home")), favorite.copy(tags = "Favorite, home").changes(favorite))
        assertEquals(listOf(EntryEdit.SetTags(null)), old.copy(tags = "").changes(old))
    }

    @Test
    fun renamingAFieldRemovesTheOldNameFirst() {
        val new = old.copy(fields = listOf(old.fields[0].copy(name = "Card PIN"), old.fields[1]))
        assertEquals(
            listOf(EntryEdit.RemoveField("PIN"), EntryEdit.SetField("Card PIN", "1234", true)), new.changes(old),
        )
    }

    @Test
    fun protectionAloneIsAChange() {
        val new = old.copy(fields = listOf(old.fields[0], old.fields[1].copy(isProtected = true)))
        assertEquals(listOf(EntryEdit.SetField("Hint", "blue", true)), new.changes(old))
    }

    @Test
    fun aCodeIsRemovedOrReplacedAsOneThing() {
        assertEquals(listOf(EntryEdit.RemoveOneTimeCode), old.copy(codeFields = emptyList()).changes(old))
        val link = "otpauth://totp/x?secret=GEZDGNBVGY3TQOJQ"
        for (fields in listOf(old.codeFields, emptyList())) {
            assertEquals(listOf(EntryEdit.SetOneTimeCode(link)), old.copy(codeFields = fields, codeLink = link).changes(old))
        }
    }

    @Test
    fun aPasskeyGoesOnlyWhenAsked() = assertEquals(listOf(EntryEdit.RemovePasskey), old.copy(keepsPasskey = false).changes(old))

    @Test
    fun filesExpiryAndIcon() {
        val data = byteArrayOf(1, 2)
        val changes = old.copy(files = listOf(FileDraft("b.bin", 2, data)), expiresAt = 99, iconId = 5).changes(old)
        assertEquals(EntryEdit.RemoveAttachment("a.txt"), changes[0])
        val added = changes[1] as EntryEdit.SetAttachment
        assertEquals("b.bin", added.name)
        assertArrayEquals(data, added.data)
        assertEquals(listOf(EntryEdit.SetExpiry(99), EntryEdit.SetIcon(5u, null)), changes.drop(2))
    }

    @Test
    fun badFieldNamesAreFound() {
        fun problems(vararg names: String) = EntryDraft(fields = names.map { FieldDraft(it, "", false) }).let { d -> d.fields.map(d::problem) }
        assertEquals(listOf(FieldProblem.NO_NAME), problems(" "))
        assertEquals(listOf(FieldProblem.SAME_NAME, FieldProblem.SAME_NAME), problems("A", "A"))
        assertEquals(List(3) { FieldProblem.RESERVED_NAME }, problems("Password", "otp", "KPEX_PASSKEY_USERNAME"))
        assertEquals(listOf(null, null), problems("A", "a"))
        assertFalse(EntryDraft(fields = listOf(FieldDraft("", "", false))).isValid)
    }

    @Test
    fun touchedNamesTheFieldsAMergeCouldHaveChanged() =
        assertEquals(setOf(TITLE, "Hint"), old.copy(title = "Post", fields = old.fields.take(1)).touched(old))

    @Test
    fun appAddresses() {
        assertEquals("com.example.shop", appId("androidapp://com.example.shop"))
        assertNull(appId("https://example.com"))
        assertNull(appId("androidapp://"))
    }

    @Test
    fun webLinks() {
        assertEquals("https://example.com", webLink("example.com"))
        assertEquals("https://example.com:8443/a?b", webLink(" example.com:8443/a?b "))
        assertEquals("http://intranet/x", webLink("http://intranet/x"))
        for (no in listOf("", "javascript:alert(1)", "file:///etc/hosts", "intent://x.y#Intent;end", "mailto:a@b.c", "two words.com", "https://", "localhost")) {
            assertEquals(no, null, webLink(no))
        }
    }

    @Test
    fun codesAreGrouped() = assertEquals(listOf("123 456", "1234 5678", "AB3CD"), listOf("123456", "12345678", "AB3CD").map(::grouped))
}
