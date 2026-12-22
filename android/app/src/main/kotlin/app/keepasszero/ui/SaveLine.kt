package app.keepasszero.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.platform.LocalContext
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.core.Failure
import app.keepasszero.core.SaveState
import app.keepasszero.core.SignInState
import app.keepasszero.pages.signIn

/**
 * Whether the file holds what is on screen; always there while a database is open. "Saved" means
 * the provider gave our bytes back, never that it uploaded them.
 */
@Composable
fun SaveLine(app: AppModel) {
    val session = app.session ?: return
    val state by session.saveState.collectAsStateWithLifecycle()
    val colors = MaterialTheme.colorScheme
    val pending = state as? SaveState.Pending
    val context = LocalContext.current
    val cloud = app.cloudOf(session.database)
    if (cloud != null) {
        val signIn by cloud.signIn.collectAsStateWithLifecycle()
        LaunchedEffect(signIn) {
            if (signIn is SignInState.Done && pending?.reason == Failure.SIGN_IN) {
                cloud.signInSeen()
                app.save()
            }
        }
    }
    Surface(
        Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        color = if (pending != null) colors.errorContainer else colors.surfaceContainer,
        contentColor = if (pending != null) colors.onErrorContainer else colors.onSurfaceVariant,
    ) {
        if (pending != null) {
            // The file is half written; what is on screen is the last good version.
            val isRepair = pending.reason == Failure.DAMAGED
            Column(Modifier.navigationBarsPadding().padding(start = 16.dp, end = 8.dp, top = 8.dp)) {
                Text(
                    if (isRepair) stringResource(R.string.save_repairs) else pending.reason.words().text(),
                    style = MaterialTheme.typography.bodyMedium,
                )
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        if (isRepair) "" else stringResource(R.string.save_kept), Modifier.weight(1f),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    if (pending.reason == Failure.UPGRADE_NEEDED) {
                        TextButton({ app.asksUpgrade = true }) { Text(stringResource(R.string.upgrade)) }
                    } else if (pending.reason == Failure.SIGN_IN && cloud != null) {
                        TextButton({ app.signIn(context, cloud) }) { Text(stringResource(R.string.sign_in)) }
                    } else {
                        TextButton(app::save) { Text(stringResource(if (isRepair) R.string.save_repair else R.string.try_again)) }
                    }
                }
            }
        } else {
            Row(
                Modifier.navigationBarsPadding().padding(horizontal = 16.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (state == SaveState.Saving) CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 2.dp)
                else Glyph(R.drawable.ic_done, Modifier.size(14.dp))
                Spacer(Modifier.width(8.dp))
                val provider = session.database.provider
                Text(
                    when {
                        state == SaveState.Saving -> stringResource(R.string.saving)
                        !app.wasSaved -> stringResource(R.string.save_nothing)
                        provider != null -> stringResource(R.string.saved_to, provider)
                        else -> stringResource(R.string.saved)
                    },
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    }
}
