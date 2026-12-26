package app.keepasszero.pages

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.VaultPage
import app.keepasszero.core.Session
import app.keepasszero.core.now
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntrySummary
import app.keepasszero.ffi.SearchOptions
import app.keepasszero.ui.EntryIcon
import app.keepasszero.ui.Glyph
import app.keepasszero.ui.Hint
import app.keepasszero.ui.Line
import app.keepasszero.ui.PageFrame
import app.keepasszero.ui.PanelRow
import app.keepasszero.ui.Section
import app.keepasszero.ui.Warning
import app.keepasszero.ui.Words
import app.keepasszero.ui.panel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/** Asks which entry gets the code of the waiting link. */
class CodeSetupPage(app: AppModel, session: Session) : VaultPage(app, session) {
    private val link = app.link!!
    private var query by mutableStateOf("")
    private var suggested by mutableStateOf<List<EntrySummary>>(emptyList())
    private var others by mutableStateOf<List<EntrySummary>>(emptyList())

    /** An entry's id, [NEW], or null while nothing is chosen. */
    private var choice by mutableStateOf<String?>(null)
    private var working by mutableStateOf(false)

    init {
        scope.launch {
            var first = true
            snapshotFlow { query.trim() }.collectLatest { text ->
                val all = read { it.entries(text, SearchOptions()) } ?: return@collectLatest
                val scored = all.map { it to link.score(it) }
                val byTitle = compareBy<EntrySummary, String>(String.CASE_INSENSITIVE_ORDER) { it.title.orEmpty() }
                suggested = scored.filter { it.second != null }
                    .sortedWith(compareByDescending<Pair<EntrySummary, Int?>> { it.second }.thenBy(byTitle) { it.first }).map { it.first }
                others = scored.filter { it.second == null }.map { it.first }.sortedWith(byTitle)
                // One clear match without a code is chosen already; anything else is the user's call.
                if (first) choice = suggested.singleOrNull()?.takeIf { !it.hasOtp }?.id
                else if (choice != NEW && all.none { it.id == choice }) choice = null
                first = false
            }
        }
    }

    override fun close() {
        super.close()
        suggested = emptyList()
        others = emptyList()
    }

    override val interceptsBack get() = true
    override fun onBack() = app.endLink()

    private fun store() {
        val to = choice ?: return
        working = true
        var id = to
        scope.launch {
            val done = app.change { vault ->
                if (to == NEW) {
                    val root = vault.info().rootGroupId
                    id = vault.apply(Command.SetUpOneTimeCode(root, null, link.uri), now()).createdId!!
                    emptyList()
                } else listOf(Command.SetUpOneTimeCode(null, to, link.uri))
            }
            working = false
            if (!done) {
                app.problem = Words(R.string.change_refused)
                return@launch
            }
            app.endLink()
            // The site asks for the first code next.
            app.push(EntryPage(app, session, id))
        }
    }

    @Composable
    override fun Content() {
        val replaces = (suggested + others).any { it.id == choice && it.hasOtp }
        PageFrame(
            stringResource(R.string.set_up_code), app::back,
            backIcon = R.drawable.ic_close, backLabel = stringResource(R.string.cancel),
            bottom = {
                // Opaque: the list runs on behind it.
                Surface {
                    Column(Modifier.navigationBarsPadding()) {
                        if (replaces) Warning(stringResource(R.string.code_replaces))
                        Button(::store, Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 52.dp), choice != null && !working) {
                            if (working) CircularProgressIndicator() else Text(stringResource(if (replaces) R.string.replace_code else R.string.add_code))
                        }
                    }
                }
            },
        ) { inner ->
            LazyColumn(contentPadding = inner) {
                item {
                    link.name?.let { Text(it, Modifier.padding(horizontal = 20.dp), style = MaterialTheme.typography.titleLarge) }
                    if (link.issuer != null) link.account?.let { Hint(it) }
                    Hint(stringResource(R.string.choose_entry))
                    OutlinedTextField(
                        query, { query = it }, Modifier.fillMaxWidth().padding(16.dp),
                        label = { Text(stringResource(R.string.search_entries)) }, singleLine = true,
                        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search),
                    )
                }
                item { PanelRow(isFirst = true, isLast = true) { Choice(NEW, stringResource(R.string.new_entry), null, null) } }
                if (suggested.isNotEmpty()) item { Section(stringResource(R.string.suggested)) }
                panel(suggested, { it.id }) { Entry(it) }
                if (others.isNotEmpty()) item { Section(stringResource(R.string.entries)) }
                panel(others, { it.id }) { Entry(it) }
            }
        }
    }

    @Composable
    private fun Entry(entry: EntrySummary) = Choice(
        entry.id, entry.title.orEmpty().ifEmpty { stringResource(R.string.untitled) },
        entry.userName.orEmpty().ifEmpty { entry.url }, entry,
    )

    @Composable
    private fun Choice(id: String, title: String, subtitle: String?, entry: EntrySummary?) = Line(
        title,
        Modifier.selectable(choice == id, role = Role.RadioButton) { choice = id }.testTag("choice"),
        subtitle,
        leading = {
            if (entry == null) Box(Modifier.size(40.dp), contentAlignment = Alignment.Center) { Glyph(R.drawable.ic_add) }
            else EntryIcon(app, entry.title, entry.iconId, entry.customIconId)
        },
        trailing = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (entry?.hasOtp == true) Glyph(R.drawable.ic_clock, Modifier.padding(end = 12.dp).size(16.dp))
                RadioButton(choice == id, null)
            }
        },
        maxLines = 1, strong = entry != null,
    )

    private companion object {
        const val NEW = ""
    }
}
