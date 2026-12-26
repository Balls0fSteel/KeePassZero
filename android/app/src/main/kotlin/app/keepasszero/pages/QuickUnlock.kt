package app.keepasszero.pages

import android.app.Activity
import androidx.activity.compose.LocalActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.core.Session
import app.keepasszero.ui.SwitchLine
import app.keepasszero.ui.Words
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

suspend fun turnOnQuickUnlock(app: AppModel, activity: Activity, session: Session): Boolean {
    val on = app.core.quickUnlock.enable(activity, session)
    app.note = Words(if (on) R.string.quick_is_on else R.string.quick_not_on)
    return on
}

/** On or off for the open database. [scope] is that of the page. */
@Composable
fun QuickUnlockSwitch(app: AppModel, session: Session, scope: CoroutineScope, icon: Int? = null) {
    val quick = app.core.quickUnlock
    val activity = LocalActivity.current
    var on by remember { mutableStateOf(quick.isEnabled(session.database.id)) }
    SwitchLine(stringResource(R.string.quick_for, session.database.title), on, stringResource(R.string.quick_hint), icon = icon) { wanted ->
        if (!wanted) {
            quick.disable(session.database.id)
            on = false
        } else activity?.let { scope.launch { on = turnOnQuickUnlock(app, it, session) } }
    }
}
