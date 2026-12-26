package app.keepasszero.pages

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AssistChip
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.keepasszero.R
import app.keepasszero.core.now
import app.keepasszero.ffi.EntrySummary
import app.keepasszero.ffi.GroupInfo
import app.keepasszero.fill.ui.tileShape
import app.keepasszero.ui.EntryIcon
import app.keepasszero.ui.FastScroller
import app.keepasszero.ui.Glyph
import app.keepasszero.ui.IconAction
import app.keepasszero.ui.Line
import app.keepasszero.ui.NothingHere
import app.keepasszero.ui.PageFrame
import app.keepasszero.ui.SaveLine
import app.keepasszero.ui.Section
import app.keepasszero.ui.panel

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun BrowseScreen(page: BrowsePage) {
    val app = page.app
    val listing = page.listing
    val isRoot = page.place == Place.Root
    // The keyboard is up only for the search here: the button would cover what was found.
    val isTyping = WindowInsets.isImeVisible
    PageFrame(
        title(page),
        onBack = if (isRoot) app::closeDatabase else ({ app.backFrom(page) }),
        backIcon = if (isRoot) R.drawable.ic_close else R.drawable.ic_arrow_back,
        backLabel = stringResource(if (isRoot) R.string.close_database else R.string.back),
        actions = {
            IconAction(R.drawable.ic_lock, stringResource(R.string.lock), onClick = app::lock)
            if (listing != null) BrowseMenu(page, listing)
        },
        // The entry beside the list has one, too.
        bottom = { if (app.pages.lastOrNull() !is EntryPage) SaveLine(app) },
        floating = {
            if (!isTyping && listing?.group?.let { it.isRecycleBin || it.inRecycleBin } != true) {
                FloatingActionButton(page::newEntry) {
                    Icon(painterResource(R.drawable.ic_add), stringResource(R.string.new_entry))
                }
            }
        },
    ) { inner ->
        Column(Modifier.padding(top = inner.calculateTopPadding())) {
            SearchField(page)
            PullToRefreshBox(page.refreshing, page::refresh, Modifier.fillMaxSize()) {
                LazyColumn(
                    Modifier.fillMaxSize().testTag("entries"), page.list,
                    // The last row can be scrolled clear of the round button.
                    contentPadding = PaddingValues(top = 8.dp, bottom = inner.calculateBottomPadding() + 96.dp),
                ) { if (listing != null) rows(page, listing) }
                if (listing != null && listing.entries.size >= LONG_LIST) {
                    FastScroller(page.list, Modifier.align(Alignment.TopEnd).padding(bottom = inner.calculateBottomPadding() + 88.dp)) { index ->
                        if (listing.newestFirst) null
                        else listing.entries.getOrNull(index - entriesFrom(page, listing))?.title?.trim()?.take(1)?.uppercase()
                    }
                }
            }
        }
    }
}

/** From here on flicking through takes too long. */
private const val LONG_LIST = 60

private fun isFront(page: BrowsePage, listing: Listing) = page.place == Place.Root && listing.query.isEmpty()

private fun hasGap(listing: Listing) = listing.groups.isNotEmpty() && listing.entries.isNotEmpty()

/** How many rows stand above the entries. */
private fun entriesFrom(page: BrowsePage, listing: Listing) =
    listing.groups.size + (if (isFront(page, listing)) 1 else 0) + (if (hasGap(listing)) 1 else 0)

private fun LazyListScope.rows(page: BrowsePage, listing: Listing) {
    if (isFront(page, listing)) item(key = "lists") { Lists(page, listing) }
    panel(listing.groups, { it.id }, "group") { group -> GroupLine(group) { page.go(Place.Group(group.id)) } }
    if (hasGap(listing)) item(key = "gap") { Spacer(Modifier.height(16.dp)) }
    panel(listing.entries, { it.id }, "entry") { EntryLine(page, it) }
    if (listing.entries.isEmpty() && (listing.groups.isEmpty() || listing.isEmptyDatabase)) item(key = "empty") { Empty(page, listing) }
    if (listing.favorites.isNotEmpty()) item(key = "favorites") { Section(stringResource(R.string.favorites)) }
    panel(listing.favorites, { "favorite " + it.id }, "entry") { EntryLine(page, it, "shortcut") }
    if (listing.recent.isNotEmpty()) item(key = "recent") { Section(stringResource(R.string.recently_changed)) }
    panel(listing.recent, { "recent " + it.id }, "entry") { EntryLine(page, it, "shortcut") }
}

@Composable
private fun title(page: BrowsePage): String = when (val place = page.place) {
    Place.Root -> page.session.database.title
    is Place.Group -> page.listing?.group?.let { if (it.isRecycleBin) stringResource(R.string.recycle_bin) else it.name }.orEmpty()
    Place.All -> stringResource(R.string.all_entries)
    Place.Favorites -> stringResource(R.string.favorites)
    Place.Codes -> stringResource(R.string.one_time_codes)
    Place.Passkeys -> stringResource(R.string.passkeys)
    Place.Expiring -> stringResource(R.string.expiring)
    is Place.Tag -> place.name
}

@Composable
private fun SearchField(page: BrowsePage) = TextField(
    page.query, { page.query = it },
    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).testTag("search"),
    placeholder = { Text(stringResource(R.string.search_entries)) },
    leadingIcon = { Glyph(R.drawable.ic_search) },
    trailingIcon = {
        if (page.query.isNotEmpty()) IconAction(R.drawable.ic_close, stringResource(R.string.clear_search)) { page.query = "" }
    },
    singleLine = true,
    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search),
    shape = CircleShape,
    colors = TextFieldDefaults.colors(
        focusedIndicatorColor = Color.Transparent, unfocusedIndicatorColor = Color.Transparent,
        focusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
        unfocusedContainerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
    ),
)

/** The lists across groups, and the tags. */
@Composable
private fun Lists(page: BrowsePage, listing: Listing) = Row(
    Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 8.dp),
    horizontalArrangement = Arrangement.spacedBy(8.dp),
) {
    @Composable
    fun Chip(text: String, icon: Int, place: Place) = AssistChip(
        { page.go(place) }, { Text(text) },
        leadingIcon = { Glyph(icon, Modifier.size(18.dp)) },
    )
    Chip(stringResource(R.string.all_entries), R.drawable.ic_list, Place.All)
    Chip(stringResource(R.string.favorites), R.drawable.ic_star, Place.Favorites)
    Chip(stringResource(R.string.one_time_codes), R.drawable.ic_clock, Place.Codes)
    Chip(stringResource(R.string.passkeys), R.drawable.ic_passkey, Place.Passkeys)
    Chip(stringResource(R.string.expiring), R.drawable.ic_warning, Place.Expiring)
    listing.tags.forEach { Chip(it.name, R.drawable.ic_tag, Place.Tag(it.name)) }
}

@Composable
private fun GroupLine(group: GroupInfo, onClick: () -> Unit) = Line(
    if (group.isRecycleBin) stringResource(R.string.recycle_bin) else group.name,
    Modifier.clickable(onClick = onClick),
    leading = {
        // As wide as the tile of an entry, so that all titles stand in one line.
        Box(
            Modifier.size(40.dp).clip(tileShape(40.dp)).background(MaterialTheme.colorScheme.secondaryContainer),
            contentAlignment = Alignment.Center,
        ) {
            Glyph(
                if (group.isRecycleBin) R.drawable.ic_delete else R.drawable.ic_folder, Modifier.size(22.dp),
                MaterialTheme.colorScheme.primary,
            )
        }
    },
    trailing = {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                group.totalEntryCount.toString(), color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
            Glyph(R.drawable.ic_chevron_right)
        }
    },
    maxLines = 1,
)

@Composable
private fun EntryLine(page: BrowsePage, entry: EntrySummary, tag: String = "entry") {
    val expired = entry.expiresAt?.let { it <= now() } == true
    val marks = listOfNotNull(
        (R.drawable.ic_star to stringResource(R.string.favorite)).takeIf { entry.isFavorite },
        (R.drawable.ic_clock to stringResource(R.string.has_code)).takeIf { entry.hasOtp },
        (R.drawable.ic_passkey to stringResource(R.string.has_passkey)).takeIf { entry.hasPasskey },
        (R.drawable.ic_warning to stringResource(R.string.expired)).takeIf { expired },
    )
    // Seen beside the entry on a wide screen.
    val isOpen = (page.app.pages.lastOrNull() as? EntryPage)?.id == entry.id
    Line(
        entry.title.orEmpty().ifEmpty { stringResource(R.string.untitled) },
        Modifier.background(if (isOpen) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent)
            .semantics { if (isOpen) selected = true }
            .clickable { page.open(entry) }.testTag(tag),
        entry.userName.orEmpty().ifEmpty { entry.url },
        leading = { EntryIcon(page.app, entry.title, entry.iconId, entry.customIconId) },
        trailing = if (marks.isEmpty()) null else ({
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                marks.forEach { (icon, label) -> Glyph(icon, Modifier.size(16.dp).semantics { contentDescription = label }) }
            }
        }),
        maxLines = 1, strong = true,
    )
}

@Composable
private fun Empty(page: BrowsePage, listing: Listing) {
    val (icon, text) = when {
        listing.query.isNotEmpty() -> R.drawable.ic_search to R.string.nothing_found
        listing.isEmptyDatabase -> R.drawable.ic_key to R.string.empty_database
        page.place == Place.Favorites -> R.drawable.ic_star to R.string.empty_favorites
        else -> R.drawable.ic_folder to R.string.empty_list
    }
    NothingHere(icon, stringResource(text), Modifier.padding(top = 24.dp))
}
