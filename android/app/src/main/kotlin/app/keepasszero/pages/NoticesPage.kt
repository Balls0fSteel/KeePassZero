package app.keepasszero.pages

import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.keepasszero.AppModel
import app.keepasszero.Page
import app.keepasszero.R
import app.keepasszero.ui.PageFrame
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Our own notice (`res/raw/notices.txt`), then the repository's third-party notices. */
class NoticesPage(app: AppModel) : Page(app) {
    @Composable
    override fun Content() {
        val resources = LocalResources.current
        val parts by produceState(emptyList<String>()) {
            value = withContext(Dispatchers.IO) {
                val own = resources.openRawResource(R.raw.notices).bufferedReader().use { it.readText() }
                val others = resources.assets.open("notices.md").bufferedReader().use { it.readText() }
                (own.trim() + "\n\n" + others).split("\n\n").map(::flowing).filter { it.isNotBlank() }
            }
        }
        PageFrame(stringResource(R.string.notices), app::back) { inner ->
            LazyColumn(contentPadding = inner) {
                items(parts) { Text(it, Modifier.padding(horizontal = 16.dp, vertical = 6.dp), style = MaterialTheme.typography.bodySmall) }
            }
        }
    }
}

/** The file is wrapped for a wide screen; running text flows again, tables and lists do not. */
private fun flowing(part: String): String {
    val lines = part.lines().filter { !it.startsWith("|---") && it != "```" && it != "```text" }
    if (lines.any { it.startsWith("| ") }) {
        return lines.joinToString("\n") { line -> line.trim('|', ' ').split(" | ").joinToString(" · ") { it.replace("`", "") } }
    }
    return lines.joinToString(" ") { it.trim() }.trimStart('#', ' ').replace(" - ", "\n- ").replace("`", "")
}
