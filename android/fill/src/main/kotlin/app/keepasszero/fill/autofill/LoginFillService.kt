// Android stores this component name on the device. Keep it across upgrades.
package app.keepasszero.fill.autofill

import android.content.Intent
import android.os.Build
import android.os.CancellationSignal
import android.service.autofill.AutofillService
import android.service.autofill.FillCallback
import android.service.autofill.FillRequest
import android.service.autofill.SaveCallback
import android.service.autofill.SaveRequest
import app.vaultbadger.core.SessionState
import app.vaultbadger.ffi.VaultException
import app.vaultbadger.fill.Fill
import app.vaultbadger.fill.NewLogin
import app.vaultbadger.fill.PageIntents
import app.vaultbadger.fill.autofill.FillFields
import app.vaultbadger.fill.autofill.FormNode
import app.vaultbadger.fill.autofill.FormReader
import app.vaultbadger.fill.autofill.PendingSave
import app.vaultbadger.fill.autofill.SaveLoginActivity
import app.vaultbadger.fill.autofill.ScreenReader
import app.vaultbadger.fill.autofill.Suggestions
import kotlinx.coroutines.launch

/** Fills logins in other apps and browsers, and offers to save new ones. */
class LoginFillService : AutofillService() {
    override fun onFillRequest(request: FillRequest, cancellationSignal: CancellationSignal, callback: FillCallback) {
        val structure = request.fillContexts.last().structure
        val app = structure.activityComponent.packageName
        val form = if (app == packageName) null else FormReader.read(ScreenReader.roots(structure))
        if (form == null) {
            callback.onSuccess(null)
            return
        }
        val suggestions = Suggestions(
            this, FillFields(ScreenReader.target(this, app, form), form), Suggestions.inlineRequest(request),
        )
        val session = (Fill.services(this).sessions.state.value as? SessionState.Open)?.session
        val job = Fill.scope.launch {
            val response = try {
                session?.read { suggestions.open(it, session.database.id) } ?: suggestions.locked()
            } catch (_: VaultException) {
                suggestions.locked()
            }
            if (!cancellationSignal.isCanceled) callback.onSuccess(response)
        }
        cancellationSignal.setOnCancelListener { job.cancel() }
    }

    override fun onSaveRequest(request: SaveRequest, callback: SaveCallback) {
        val last = request.fillContexts.last().structure
        val app = last.activityComponent.packageName
        // The newest first: the user name may have been on an earlier page of the same app.
        val forms = request.fillContexts.asReversed().map { it.structure }
            .filter { it.activityComponent.packageName == app }
            .mapNotNull { FormReader.read(ScreenReader.roots(it)) }
        fun text(field: FormNode<*>?) = field?.text?.takeIf { it.isNotEmpty() }?.toString()
        val form = forms.firstOrNull { text(it.newPassword) != null || text(it.password) != null }
        val password = form?.let { text(it.newPassword) ?: text(it.password) }
        if (app == packageName || form == null || password == null) {
            callback.onSuccess()
            return
        }
        val userName = forms.filter { it.webDomain == form.webDomain }.firstNotNullOfOrNull { text(it.userName) }
        PendingSave.put(NewLogin(ScreenReader.target(this, app, form), userName ?: "", password.toByteArray()))
        if (Build.VERSION.SDK_INT == Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            // Android 14 opens the page in the name of the app being filled, and then blocks
            // that. While the system is bound to this service it may open the page itself.
            startActivity(Intent(this, SaveLoginActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            callback.onSuccess()
        } else {
            callback.onSuccess(PageIntents.of(this, SaveLoginActivity::class.java).intentSender)
        }
    }
}
