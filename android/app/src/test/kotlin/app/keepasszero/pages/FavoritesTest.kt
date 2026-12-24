package app.keepasszero.pages

import app.keepasszero.ffi.EntryEdit
import app.keepasszero.ffi.EntrySummary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FavoritesTest {
    private fun entry(title: String?, modified: Long? = null, vararg tags: String) = EntrySummary(
        id = title.orEmpty(), groupId = "2", title = title, userName = null, url = null, tags = tags.toList(), iconId = null, customIconId = null,
        modified = modified, expiresAt = null, hasPassword = true, attachmentCount = 0u, inRecycleBin = false, hasOtp = false, hasPasskey = false,
    )

    @Test
    fun aFavoriteIsATagInAnySpellingAndOtherTagsStay() {
        for (tag in listOf("Favorite", "favorites", "FAVOURITE", "Favourites")) {
            assertTrue(entry("a", null, "work", tag).isFavorite)
            assertEquals(EntryEdit.SetTags("b;A"), favoriteEdit(listOf("b", tag, "A", "favorite"), on = false))
            assertEquals(EntryEdit.SetTags(null), favoriteEdit(listOf(tag), on = false))
        }
        assertFalse(entry("a", null, "my favorite").isFavorite)
        assertEquals(EntryEdit.SetTags("b;A;Favorite"), favoriteEdit(listOf("b", "A"), on = true))
        assertEquals(EntryEdit.SetTags("Favorite"), favoriteEdit(emptyList(), on = true))
    }

    @Test
    fun entriesByTitleOrTheLatestChangeFirst() {
        val all = listOf(entry("b", 5), entry("A", 1), entry("c", 5), entry(null))
        assertEquals(listOf(null, "A", "b", "c"), all.inOrder(newestFirst = false).map { it.title })
        assertEquals(listOf("b", "c", "A", null), all.inOrder(newestFirst = true).map { it.title })
    }
}
