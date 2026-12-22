package app.keepasszero.ui

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Spacer
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import app.keepasszero.AppModel
import app.keepasszero.R

/** While no database is open: a one-time-code link waits for one. */
@Composable
fun LinkBanner(app: AppModel) {
    val link = app.link ?: return
    Card(
        Modifier.fillMaxWidth().padding(16.dp),
        colors = CardDefaults.cardColors(MaterialTheme.colorScheme.tertiaryContainer, MaterialTheme.colorScheme.onTertiaryContainer),
    ) {
        Row(Modifier.padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Glyph(R.drawable.ic_clock, tint = LocalContentColor.current)
            Spacer(Modifier.width(12.dp))
            val name = link.name
            Text(
                if (name == null) stringResource(R.string.link_waits) else stringResource(R.string.link_waits_for, name),
                Modifier.weight(1f),
            )
            TextButton(app::endLink) { Text(stringResource(R.string.cancel)) }
        }
    }
}
