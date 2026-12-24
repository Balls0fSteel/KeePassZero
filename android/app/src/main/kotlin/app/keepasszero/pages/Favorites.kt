package app.keepasszero.pages

import app.keepasszero.ffi.EntryEdit
import app.keepasszero.ffi.EntrySummary

/** KDBX has no favorites: this tag marks one (docs/KDBX.md). Other apps show it as a tag. */
private const val FAVORITE = "Favorite"

/** Other spellings count, too. */
fun isFavoriteTag(tag: String) = tag.lowercase() in setOf("favorite", "favorites", "favourite", "favourites")

val EntrySummary.isFavorite get() = tags.any(::isFavoriteTag)

/** Sets the tag, or takes every spelling of it away. The other tags stay, in their order. */
fun favoriteEdit(tags: List<String>, on: Boolean): EntryEdit {
    val others = tags.filterNot(::isFavoriteTag)
    return EntryEdit.SetTags((if (on) others + FAVORITE else others).joinToString(";").ifEmpty { null })
}

/** By title, or the latest change first. */
fun List<EntrySummary>.inOrder(newestFirst: Boolean): List<EntrySummary> {
    val byTitle = compareBy<EntrySummary, String>(String.CASE_INSENSITIVE_ORDER) { it.title.orEmpty() }
    return sortedWith(if (newestFirst) compareByDescending<EntrySummary> { it.modified ?: Long.MIN_VALUE }.then(byTitle) else byTitle)
}
