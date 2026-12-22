package app.keepasszero.pages

import android.app.Activity
import app.keepasszero.AppModel
import app.keepasszero.R
import app.keepasszero.core.Session
import app.keepasszero.ui.Words

suspend fun turnOnQuickUnlock(app: AppModel, activity: Activity, session: Session): Boolean {
    val on = app.core.quickUnlock.enable(activity, session)
    app.note = Words(if (on) R.string.quick_is_on else R.string.quick_not_on)
    return on
}
