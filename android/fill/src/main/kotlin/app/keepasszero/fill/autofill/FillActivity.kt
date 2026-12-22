package app.keepasszero.fill.autofill

import android.content.Intent
import android.os.Build
import android.service.autofill.Dataset
import android.view.autofill.AutofillManager
import android.view.autofill.AutofillValue
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.keepasszero.core.Session
import app.keepasszero.core.now
import app.keepasszero.ffi.VaultException
import app.keepasszero.fill.FillTarget
import app.keepasszero.fill.Logins
import app.keepasszero.fill.PageIntents
import app.keepasszero.fill.R
import app.keepasszero.fill.appLabel
import app.keepasszero.fill.hostOf
import app.keepasszero.fill.ui.Busy
import app.keepasszero.fill.ui.EntryPicker
import app.keepasszero.fill.ui.FormColumn
import app.keepasszero.fill.ui.SecureActivity
import app.keepasszero.fill.ui.SessionGate
import app.keepasszero.fill.ui.claimText

/**
 * Fills a form with the picked suggestion, or, opened from "Search", with an entry picked
 * here. Entries that do not belong to the app or site stand under a warning that names it.
 */
internal class FillActivity : SecureActivity() {
    private lateinit var fields: FillFields
    private var picked by mutableStateOf<String?>(null)

    override fun prepare(): Boolean {
        fields = FillFields.from(intent) ?: return false.also { finish() }
        picked = intent.getStringExtra(PageIntents.ENTRY)
        return true
    }

    @Composable
    override fun Page() {
        val context = LocalContext.current
        val warning = when (val target = fields.target) {
            is FillTarget.Site -> stringResource(R.string.fill_other_site_warning, hostOf(target.url) ?: target.url)
            is FillTarget.App ->
                stringResource(R.string.fill_other_app_warning, appLabel(context, target.packageName) + " (${target.packageName})")
            is FillTarget.Claimed -> claimText(target)
        }
        SessionGate(
            services,
            stringResource(R.string.fill_choose_login),
            fields.target.request(),
            intent.getStringExtra(PageIntents.DATABASE),
            ::close,
        ) { session, modifier ->
            val entry = picked
            if (entry == null) {
                EntryPicker(session, fields.target, fields.wanted, warning, modifier) { picked = it.id }
            } else {
                LaunchedEffect(session, entry) { fill(session, entry) }
                FormColumn(modifier) { Busy(stringResource(R.string.fill_looking)) }
            }
        }
    }

    private suspend fun fill(session: Session, entry: String) {
        val dataset = try {
            session.read { vault ->
                val values = buildList {
                    fields.userName?.let { add(it to Logins.userName(vault, entry)) }
                    fields.password?.let { add(it to Logins.password(vault, entry)) }
                    fields.oneTimeCode?.let { add(it to (vault.totp(entry, now())?.code ?: "")) }
                }.filter { it.second.isNotEmpty() }
                if (values.isEmpty()) {
                    null
                } else {
                    @Suppress("DEPRECATION")
                    Dataset.Builder().apply { values.forEach { setValue(it.first, AutofillValue.forText(it.second)) } }.build()
                }
            }
        } catch (_: VaultException.Locked) {
            return // the unlock form is back
        } catch (_: VaultException) {
            null
        }
        if (dataset == null) {
            // Deleted or emptied since it was offered: let the user pick another.
            picked = null
            return
        }
        val result = Intent().putExtra(AutofillManager.EXTRA_AUTHENTICATION_RESULT, dataset)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            // The system asks us again next time and does not keep the values.
            result.putExtra(AutofillManager.EXTRA_AUTHENTICATION_RESULT_EPHEMERAL_DATASET, true)
        }
        setResult(RESULT_OK, result)
        finish()
    }
}

/** What the unlock form says the unlock is for. */
@Composable
internal fun FillTarget.request(): String = stringResource(
    R.string.fill_sign_in_to,
    when (this) {
        is FillTarget.Site -> hostOf(url) ?: url
        is FillTarget.App -> appLabel(LocalContext.current, packageName)
        is FillTarget.Claimed -> appLabel(LocalContext.current, packageName)
    },
)
