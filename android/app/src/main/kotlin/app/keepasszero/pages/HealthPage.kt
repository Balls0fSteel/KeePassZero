package app.keepasszero.pages

import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.VaultPage
import app.keepasszero.core.Session
import app.keepasszero.core.now
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntryEdit
import app.keepasszero.ffi.EntrySummary
import app.keepasszero.ffi.HealthItem
import app.keepasszero.ffi.HealthReport
import app.keepasszero.ffi.PasswordExpiry
import app.keepasszero.ui.EntryIcon
import app.keepasszero.ui.Glyph
import app.keepasszero.ui.Hint
import app.keepasszero.ui.IconAction
import app.keepasszero.ui.Line
import app.keepasszero.ui.MenuLine
import app.keepasszero.ui.PageFrame
import app.keepasszero.ui.Panel
import app.keepasszero.ui.SaveLine
import app.keepasszero.ui.Section
import app.keepasszero.ui.Words
import app.keepasszero.ui.dateTime
import app.keepasszero.ui.panel
import app.keepasszero.ui.words
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/** The report, in the order and grouping of the page. An entry may be in several lists. */
class HealthLists(report: HealthReport) {
    /** Entries in one list have the same password. */
    val reused: List<List<HealthItem>> =
        report.items.filter { it.reuseGroup != null }.groupBy { it.reuseGroup }.values.map { it.sortedWith(byTitle) }

    /** The weakest first, as reported. */
    val weak: List<HealthItem> = report.items.filter { it.weak != null }
    val expired: List<HealthItem> = expiring(report, PasswordExpiry.EXPIRED)
    val soon: List<HealthItem> = expiring(report, PasswordExpiry.SOON)
    val notChecked: List<EntrySummary> = report.excluded.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.title.orEmpty() })
    val checked: Int = report.checked.toInt()
    val hasNoProblems: Boolean = report.items.isEmpty()

    private fun expiring(report: HealthReport, kind: PasswordExpiry) =
        report.items.filter { it.expiry == kind }.sortedWith(compareBy<HealthItem> { it.entry.expiresAt }.then(byTitle))

    private companion object {
        val byTitle = compareBy<HealthItem, String>(String.CASE_INSENSITIVE_ORDER) { it.entry.title.orEmpty() }
    }
}

/** Reused, weak and expired passwords, worked out on this device. */
class HealthPage(app: AppModel, session: Session) : VaultPage(app, session) {
    private var lists by mutableStateOf<HealthLists?>(null)
    private val list = LazyListState()

    init {
        scope.launch {
            session.revision.collectLatest {
                lists = read { HealthLists(it.health(now(), SOON_DAYS)) } ?: return@collectLatest app.remove(this@HealthPage)
            }
        }
    }

    override fun close() {
        super.close()
        lists = null
    }

    private fun setChecked(entry: EntrySummary, checked: Boolean) {
        scope.launch {
            val done = app.change { listOf(Command.EditEntry(entry.id, listOf(EntryEdit.SetPasswordChecked(checked)))) }
            if (!done) app.problem = Words(R.string.change_refused)
        }
    }

    @Composable
    override fun Content() = PageFrame(
        stringResource(R.string.health), app::back,
        actions = { IconAction(R.drawable.ic_lock, stringResource(R.string.lock), onClick = app::lock) },
        bottom = { SaveLine(app) },
    ) { inner ->
        val lists = lists
        if (lists == null) Working(stringResource(R.string.health_checking), Modifier.padding(inner))
        else LazyColumn(Modifier.fillMaxSize().testTag("health"), list, contentPadding = PaddingValues(top = inner.calculateTopPadding(), bottom = inner.calculateBottomPadding() + 32.dp)) {
            item("about") { About(lists) }
            section("reused", R.string.health_reused, lists.reused.isNotEmpty())
            lists.reused.forEach { group ->
                item("shared:" + group.first().entry.id) {
                    Hint(pluralStringResource(R.plurals.health_shared, group.size, group.size), Modifier.padding(top = 8.dp))
                }
                panel(group, { "reused:" + it.entry.id }) { Entry("reused", it.entry, checked = true) }
            }
            section("weak", R.string.health_weak, lists.weak.isNotEmpty())
            panel(lists.weak, { "weak:" + it.entry.id }) {
                Entry("weak", it.entry, stringResource(it.weaknesses.firstOrNull()?.words() ?: R.string.weak_other), checked = true)
            }
            section("expired", R.string.expired, lists.expired.isNotEmpty())
            panel(lists.expired, { "expired:" + it.entry.id }) { Entry("expired", it.entry, day(it, R.string.expired_on)) }
            section("soon", R.string.health_soon, lists.soon.isNotEmpty())
            panel(lists.soon, { "soon:" + it.entry.id }) { Entry("soon", it.entry, day(it, R.string.expires_on)) }
            section("off", R.string.health_not_checked, lists.notChecked.isNotEmpty())
            panel(lists.notChecked, { "off:" + it.id }) { Entry("off", it, checked = false) }
        }
    }

    private fun LazyListScope.section(key: String, @StringRes title: Int, isShown: Boolean) {
        if (isShown) item("section:$key") { Section(stringResource(title)) }
    }

    @Composable
    private fun day(item: HealthItem, @StringRes words: Int) = item.entry.expiresAt?.let { stringResource(words, dateTime(it)) }

    @Composable
    private fun About(lists: HealthLists) = Column {
        val checked = pluralStringResource(R.plurals.health_checked, lists.checked, lists.checked)
        if (lists.hasNoProblems) Panel {
            row {
                Line(
                    stringResource(R.string.health_none), subtitle = checked,
                    leading = { Glyph(R.drawable.ic_done, Modifier.size(28.dp), MaterialTheme.colorScheme.primary) },
                )
            }
        } else Hint(checked)
        Hint(stringResource(R.string.health_local))
    }

    /** [checked]: whether the password is checked now, null where that is not the matter. */
    @Composable
    private fun Entry(section: String, entry: EntrySummary, reason: String? = null, checked: Boolean? = null) {
        val title = entry.title.orEmpty().ifEmpty { stringResource(R.string.untitled) }
        Line(
            title,
            Modifier.clickable { app.pushFrom(this, EntryPage(app, session, entry.id)) }.testTag("health:$section"),
            listOfNotNull(reason, entry.userName.orEmpty().ifEmpty { entry.url }?.ifEmpty { null }).joinToString("\n"),
            leading = { EntryIcon(app, entry.title, entry.iconId, entry.customIconId) },
            trailing = if (checked == null) null else ({ CheckMenu(title, checked) { setChecked(entry, !checked) } }),
            maxLines = 2, strong = true,
        )
    }

    @Composable
    private fun CheckMenu(title: String, checked: Boolean, onChange: () -> Unit) = Box {
        var open by remember { mutableStateOf(false) }
        IconAction(R.drawable.ic_more, stringResource(R.string.more_for, title)) { open = true }
        DropdownMenu(open, { open = false }) {
            MenuLine(
                stringResource(if (checked) R.string.health_leave_out else R.string.health_take_back),
                if (checked) R.drawable.ic_hide else R.drawable.ic_show,
            ) {
                open = false
                onChange()
            }
        }
    }

    private companion object {
        const val SOON_DAYS = 30u
    }
}

/** For a page that has nothing to show yet. */
@Composable
fun Working(text: String, modifier: Modifier = Modifier) = Column(
    modifier.fillMaxSize(), Arrangement.spacedBy(16.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
) {
    CircularProgressIndicator()
    Text(text)
}
