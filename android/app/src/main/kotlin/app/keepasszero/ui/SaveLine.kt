package app.keepasszero.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.keepasszero.AppModel
import app.keepasszero.FileWindow
import app.keepasszero.R
import app.keepasszero.core.Failure
import app.keepasszero.core.SaveState
import app.keepasszero.core.SignInState
import app.keepasszero.pages.BackupsPage
import app.keepasszero.pages.signIn

/**
 * What a save is doing. While it runs and for a moment after it, a label lies over the end of the
 * page, so that nothing moves. A change that is not in the file yet has a place of its own at the
 * bottom for as long as that lasts. "Saved" means the provider gave our bytes back, never that it
 * uploaded them.
 */
@Composable
fun SaveLine(app: AppModel) {
    val session = app.session ?: return
    val state by session.saveState.collectAsStateWithLifecycle()
    val pending = state as? SaveState.Pending
    val context = LocalContext.current
    val cloud = app.cloudOf(session.database)
    // Here, so that it is still there to answer when the bar has changed meanwhile.
    val chooseAgain = rememberOpenFile(app, FileWindow.Kind.OPEN) { app.chooseAgain(it) }
    if (cloud != null) {
        val signIn by cloud.signIn.collectAsStateWithLifecycle()
        LaunchedEffect(signIn) {
            if (signIn is SignInState.Done && pending?.reason == Failure.SIGN_IN) {
                cloud.signInSeen()
                app.save()
            }
        }
    }
    if (pending != null) {
        Pending(app, pending.reason, cloud?.let { { app.signIn(context, it) } }, chooseAgain.takeIf { cloud == null })
        return
    }
    val provider = session.database.provider.takeIf { !session.database.isOnDevice }
    Box(Modifier.fillMaxWidth().navigationBarsPadding()) {
        // Always there and never without a size: screen readers skip what lies in an empty place.
        Box(Modifier.above().fillMaxWidth().heightIn(min = 1.dp).semantics { liveRegion = LiveRegionMode.Polite }) {
            AnimatedVisibility(state == SaveState.Saving || app.justSaved, enter = fadeIn(), exit = fadeOut()) {
                Label(
                    state == SaveState.Saving,
                    when {
                        state == SaveState.Saving -> stringResource(R.string.saving)
                        provider != null -> stringResource(R.string.saved_to, provider)
                        else -> stringResource(R.string.saved)
                    },
                )
            }
        }
    }
}

/** Takes no room of its own: it lies over what comes before it. */
private fun Modifier.above() = layout { content, constraints ->
    val placed = content.measure(constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity))
    layout(placed.width, 0) { placed.place(0, -placed.height) }
}

/** Beside the round button of the page, never under it. */
@Composable
private fun Label(isSaving: Boolean, text: String) = Surface(
    Modifier.padding(start = 16.dp, end = 96.dp, bottom = 24.dp), shape = CircleShape,
    color = MaterialTheme.colorScheme.inverseSurface, shadowElevation = 3.dp,
) {
    Row(Modifier.padding(start = 14.dp, end = 18.dp, top = 10.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        val tint = MaterialTheme.colorScheme.inversePrimary
        if (isSaving) CircularProgressIndicator(Modifier.size(18.dp), tint, strokeWidth = 2.dp)
        else Glyph(R.drawable.ic_done, Modifier.size(18.dp), tint)
        Spacer(Modifier.width(10.dp))
        Text(text, style = MaterialTheme.typography.bodyMedium)
    }
}

/** Stays until the file has the change, with the way to get there. */
@Composable
private fun Pending(app: AppModel, reason: Failure, signIn: (() -> Unit)?, chooseAgain: (() -> Unit)?) = Surface(
    Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
    color = MaterialTheme.colorScheme.errorContainer,
) {
    // The file is half written; what is on screen is the last good version.
    val isRepair = reason == Failure.DAMAGED
    Row(
        Modifier.navigationBarsPadding().padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Glyph(R.drawable.ic_warning, tint = LocalContentColor.current)
        Spacer(Modifier.width(16.dp))
        Column(Modifier.weight(1f)) {
            Text(
                if (isRepair) stringResource(R.string.save_repairs) else reason.words().text(),
                style = MaterialTheme.typography.bodyMedium,
            )
            if (!isRepair) Text(
                stringResource(R.string.save_kept), Modifier.padding(top = 2.dp), style = MaterialTheme.typography.bodySmall,
            )
            FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                val ink = ButtonDefaults.textButtonColors(contentColor = LocalContentColor.current)
                // Trying again does not help until the file may be changed. The kept copy is there.
                val database = app.session?.database
                if (reason == Failure.READ_ONLY && database != null && app.pages.lastOrNull() !is BackupsPage) {
                    TextButton({ app.push(BackupsPage(app, database)) }, colors = ink) { Text(stringResource(R.string.backups)) }
                }
                if (chooseAgain != null && (reason == Failure.NO_ACCESS || reason == Failure.FILE_MISSING)) {
                    TextButton(chooseAgain, colors = ink) { Text(stringResource(R.string.pick_again)) }
                }
                when {
                    reason == Failure.UPGRADE_NEEDED -> TextButton({ app.asksUpgrade = true }, colors = ink) { Text(stringResource(R.string.upgrade)) }
                    reason == Failure.SIGN_IN && signIn != null -> TextButton(signIn, colors = ink) { Text(stringResource(R.string.sign_in)) }
                    else -> TextButton(app::save, colors = ink) { Text(stringResource(if (isRepair) R.string.save_repair else R.string.try_again)) }
                }
            }
        }
    }
}
