package app.keepasszero.pages

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import app.keepasszero.R
import app.keepasszero.core.now
import app.keepasszero.ffi.EntrySummary
import app.keepasszero.ffi.GroupInfo
import app.keepasszero.ui.EntryIcon
import app.keepasszero.ui.Glyph
import app.keepasszero.ui.IconAction
import app.keepasszero.ui.Line
import app.keepasszero.ui.PageFrame
import app.keepasszero.ui.SaveLine

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BrowseScreen(page: BrowsePage) {
    val app = page.app
    val listing = page.listing
    val isRoot = page.place == Place.Root
    PageFrame(
        title(page),
        onBack = if (isRoot) app::closeDatabase else ({ app.backFrom(page) }),
        backIcon = if (isRoot) R.drawable.ic_close else R.drawable.ic_arrow_back,
        backLabel = stringResource(if (isRoot) R.string.close_database else R.string.back),
        actions = {
            IconAction(R.drawable.ic_lock, stringResource(R.string.lock), onClick = app::lock)
            if (listing != null) BrowseMenu(page, listing)
        },
        bottom = { SaveLine(app) },
        floating = {
            if (listing?.group?.let { it.isRecycleBin || it.inRecycleBin } != true) {
                FloatingActionButton(page::newEntry) {
                    Icon(painterResource(R.drawable.ic_add), stringResource(R.string.new_entry))
                }
            }
        },
    ) { inner ->
        Column(Modifier.padding(inner)) {
            SearchField(page)
            PullToRefreshBox(page.refreshing, page::refresh, Modifier.fillMaxSize()) {
                LazyColumn(
                    Modifier.fillMaxSize().testTag("entries"), page.list,
                    contentPadding = PaddingValues(bottom = 88.dp),
                ) {
                    if (listing == null) return@LazyColumn
                    if (isRoot && listing.query.isEmpty()) item(key = "lists") { Lists(page, listing) }
                    items(listing.groups, { it.id }, { "group" }) { group -> GroupLine(group) { page.go(Place.Group(group.id)) } }
                    items(listing.entries, { it.id }, { "entry" }) { entry -> EntryLine(page, entry) }
                    if (listing.entries.isEmpty() && (listing.groups.isEmpty() || listing.isEmptyDatabase)) {
                        item(key = "empty") { Empty(listing) }
                    }
                }
            }
        }
    }
}

@Composable
private fun title(page: BrowsePage): String = when (val place = page.place) {
    Place.Root -> page.session.database.name
    is Place.Group -> page.listing?.group?.name.orEmpty()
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
    Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp),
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
        Glyph(
            if (group.isRecycleBin) R.drawable.ic_delete else R.drawable.ic_folder,
            Modifier.padding(8.dp), MaterialTheme.colorScheme.primary,
        )
    },
    trailing = {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(group.totalEntryCount.toString(), color = MaterialTheme.colorScheme.onSurfaceVariant)
            Glyph(R.drawable.ic_chevron_right)
        }
    },
    maxLines = 1,
)

@Composable
private fun EntryLine(page: BrowsePage, entry: EntrySummary) {
    val expired = entry.expiresAt?.let { it <= now() } == true
    val marks = listOfNotNull(
        (R.drawable.ic_star to stringResource(R.string.favorite)).takeIf { entry.isFavorite },
        (R.drawable.ic_clock to stringResource(R.string.has_code)).takeIf { entry.hasOtp },
        (R.drawable.ic_passkey to stringResource(R.string.has_passkey)).takeIf { entry.hasPasskey },
        (R.drawable.ic_warning to stringResource(R.string.expired)).takeIf { expired },
    )
    Line(
        entry.title.orEmpty().ifEmpty { stringResource(R.string.untitled) },
        Modifier.clickable { page.open(entry) }.testTag("entry"),
        entry.userName.orEmpty().ifEmpty { entry.url },
        leading = { EntryIcon(page.app, entry.iconId, entry.customIconId) },
        trailing = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                marks.forEach { (icon, label) ->
                    Glyph(icon, Modifier.size(18.dp).semantics { contentDescription = label })
                    Spacer(Modifier.width(4.dp))
                }
            }
        },
        maxLines = 1,
    )
}

@Composable
private fun Empty(listing: Listing) = Text(
    stringResource(
        when {
            listing.query.isNotEmpty() -> R.string.nothing_found
            listing.isEmptyDatabase -> R.string.empty_database
            else -> R.string.empty_list
        }
    ),
    Modifier.fillMaxWidth().padding(32.dp), textAlign = TextAlign.Center,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
)
