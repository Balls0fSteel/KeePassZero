// The window: the page in front, two panes when there is room, notes and questions.

package app.keepasszero.ui

import android.os.Build
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.VerticalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.InterceptPlatformTextInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.PlatformTextInputMethodRequest
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.core.SaveState
import app.keepasszero.fill.ui.AppTheme
import app.keepasszero.pages.BrowsePage
import app.keepasszero.pages.EntryPage
import kotlinx.coroutines.CancellationException

@Composable
fun Root(app: AppModel) = AppTheme {
    PrivateTyping {
        Surface(Modifier.fillMaxSize().semantics { testTagsAsResourceId = true }) {
            val covered = isCovered(app)
            CompositionLocalProvider(LocalCovered provides covered) {
                Pages(app)
                Notes(app)
                Questions(app)
            }
            if (covered) Cover()
        }
    }
}

/** Asks every keyboard not to learn from what is typed anywhere in the app. */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
private fun PrivateTyping(content: @Composable () -> Unit) = InterceptPlatformTextInput(
    interceptor = { request, next ->
        next.startInputMethod(object : PlatformTextInputMethodRequest {
            override fun createInputConnection(outAttributes: EditorInfo): InputConnection =
                request.createInputConnection(outAttributes).also {
                    outAttributes.imeOptions = outAttributes.imeOptions or EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING
                }
        })
    },
    content = content,
)

private val WIDE = 840.dp
private const val LIST_PART = 0.4f

@Composable
private fun Pages(app: AppModel) = BoxWithConstraints {
    val top = app.pages.lastOrNull() ?: return@BoxWithConstraints
    val under = app.pages.getOrNull(app.pages.size - 2)
    var pulled by remember { mutableFloatStateOf(0f) }
    PredictiveBackHandler(top.interceptsBack || under != null) { events ->
        try {
            events.collect { if (!top.interceptsBack) pulled = it.progress }
            app.back()
        } catch (_: CancellationException) {
            // The finger went back: nothing happens.
        } finally {
            pulled = 0f
        }
    }
    val isWide = maxWidth >= WIDE
    // Lists on the left and the entry on the right; every other page alone, at a readable width.
    val list = if (isWide) top as? BrowsePage ?: (under as? BrowsePage)?.takeIf { top is EntryPage } else null
    val shown = when {
        list != null && top !== list -> listOf(list, top)
        !isWide && pulled > 0f && under != null -> listOf(under, top)
        else -> listOf(top)
    }
    // Every page from this one place, in each layout: what a page saves, such as whom the system's
    // file window answers, is found again only where it was when the device was turned.
    shown.forEach { page ->
        key(page.key) {
            Sheet(
                when {
                    page === list -> Modifier.align(Alignment.CenterStart).fillMaxWidth(LIST_PART)
                    list != null -> Modifier.align(Alignment.CenterEnd).fillMaxWidth(1 - LIST_PART)
                    isWide -> Modifier.align(Alignment.TopCenter).widthIn(max = 720.dp)
                    page === top -> Modifier.graphicsLayer {
                        val scale = 1f - 0.1f * pulled
                        scaleX = scale
                        scaleY = scale
                        translationX = pulled * 24.dp.toPx()
                        shape = RoundedCornerShape(28.dp)
                        clip = pulled > 0f
                    }
                    else -> Modifier
                }
            ) { page.Content() }
        }
    }
    if (list != null) {
        Box(Modifier.align(Alignment.CenterStart).fillMaxWidth(LIST_PART), contentAlignment = Alignment.CenterEnd) {
            VerticalDivider(Modifier.fillMaxHeight())
        }
        if (top === list) Box(
            Modifier.align(Alignment.CenterEnd).fillMaxWidth(1 - LIST_PART).fillMaxHeight(), contentAlignment = Alignment.Center,
        ) { NothingHere(R.drawable.ic_key, stringResource(R.string.no_entry_chosen)) }
    }
}

/** A page fades in when it comes to the front. */
@Composable
private fun Sheet(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val seen = remember { Animatable(0f) }
    LaunchedEffect(Unit) { seen.animateTo(1f, tween(150)) }
    Box(modifier.graphicsLayer { alpha = seen.value }) { content() }
}

@Composable
private fun Notes(app: AppModel) {
    val host = remember { SnackbarHostState() }
    val context = LocalContext.current
    LaunchedEffect(app.note) {
        val note = app.note ?: return@LaunchedEffect
        host.showSnackbar(note.text(context))
        if (app.note === note) app.note = null
    }
    // Above the round button, and above the banner of a change that is not in the file.
    val state = app.session?.saveState?.collectAsStateWithLifecycle()?.value
    val room = if (state is SaveState.Pending) 110.dp + 100.dp * LocalDensity.current.fontScale else 80.dp
    Box(Modifier.fillMaxSize().safeDrawingPadding().padding(bottom = room), contentAlignment = Alignment.BottomCenter) {
        SnackbarHost(host)
    }
}

@Composable
private fun Questions(app: AppModel) {
    app.problem?.let { problem ->
        AlertDialog(
            { app.problem = null },
            confirmButton = { TextButton({ app.problem = null }) { Text(stringResource(R.string.ok)) } },
            text = { Text(problem.text()) },
        )
    }
    if (app.asksUpgrade) {
        ConfirmDialog(
            stringResource(R.string.upgrade_title), stringResource(R.string.upgrade_text), stringResource(R.string.upgrade),
            { app.asksUpgrade = false }, dismiss = stringResource(R.string.not_now), onConfirm = app::upgrade,
        )
    }
    if (app.asksDraft) {
        // A tap beside it answers nothing: the edit would wait unseen.
        AlertDialog(
            onDismissRequest = {},
            title = { Text(stringResource(R.string.edit_waits_title)) },
            text = { Text(stringResource(R.string.edit_waits_text)) },
            confirmButton = { TextButton({ app.answerDraft(keep = true) }) { Text(stringResource(R.string.edit_waits_save)) } },
            dismissButton = { TextButton({ app.answerDraft(keep = false) }) { Text(stringResource(R.string.discard)) } },
        )
    }
}

/**
 * While another app is in front the page is covered, for the picture in the recent apps. Only where
 * the system does not leave that picture out: before Android 13, with screenshots allowed.
 */
@Composable
private fun isCovered(app: AppModel): Boolean {
    if (Build.VERSION.SDK_INT >= 33) return false
    val settings by app.core.settings.current.collectAsStateWithLifecycle()
    val state by LocalLifecycleOwner.current.lifecycle.currentStateFlow.collectAsStateWithLifecycle(minActiveState = Lifecycle.State.CREATED)
    return !settings.blockScreenshots && !state.isAtLeast(Lifecycle.State.RESUMED)
}

/** Sheets and dialogs are windows above the cover: they hide what is secret in them themselves. */
val LocalCovered = staticCompositionLocalOf { false }

@Composable
private fun Cover() = Surface(Modifier.fillMaxSize()) {
    Box(contentAlignment = Alignment.Center) { Glyph(R.drawable.ic_lock) }
}
