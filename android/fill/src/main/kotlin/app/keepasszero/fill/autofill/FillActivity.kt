package app.keepasszero.fill.autofill

import android.content.Intent
import android.os.Build
import android.service.autofill.Dataset
import android.view.autofill.AutofillManager
import android.view.autofill.AutofillValue
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.keepasszero.core.Session
import app.keepasszero.core.now
import app.keepasszero.ffi.VaultException
import app.keepasszero.fill.Fill
import app.keepasszero.fill.FillTarget
import app.keepasszero.fill.Logins
import app.keepasszero.fill.PageIntents
import app.keepasszero.fill.R
import app.keepasszero.fill.appLabel
import app.keepasszero.fill.hostOf
import app.keepasszero.fill.remember
import app.keepasszero.fill.ui.Busy
import app.keepasszero.fill.ui.EntryPicker
import app.keepasszero.fill.ui.FormColumn
import app.keepasszero.fill.ui.SecureActivity
import app.keepasszero.fill.ui.SessionGate
import app.keepasszero.fill.ui.claimText
import kotlinx.coroutines.launch

/**
 * Fills a form with the picked suggestion, or, opened from "Search", with an entry picked
 * here. Entries that do not belong to the app or site stand under a warning that names it.
 */
internal class FillActivity : SecureActivity() {
    private lateinit var fields: FillFields
    private var picked by mutableStateOf<String?>(null)

    /** The box above the other entries, and the entry picked while it was ticked. */
    private var remembers by mutableStateOf(false)
    private var linked: String? = null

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
                val label = when (val target = fields.target) {
                    is FillTarget.Site -> stringResource(R.string.fill_remember_for, hostOf(target.url) ?: target.url)
                    is FillTarget.App -> stringResource(R.string.fill_remember_for, appLabel(context, target.packageName))
                    is FillTarget.Claimed -> null // it could name any site
                }
                EntryPicker(
                    session, fields.target, fields.wanted, warning, modifier,
                    remember = label?.let { { RememberChoice(it, remembers) { on -> remembers = on } } },
                    onOther = {
                        linked = if (remembers && label != null) it.id else null
                        picked = it.id
                    },
                ) { picked = it.id }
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
        if (linked == entry) {
            // Goes on without the page. A save that fails is kept and told in the app.
            Fill.scope.launch {
                try {
                    remember(session, entry, fields.target)
                } catch (_: VaultException) {
                    // Locked or changed meanwhile: the user is asked again next time.
                }
            }
        }
    }
}

@Composable
private fun RememberChoice(text: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().toggleable(checked, role = Role.Checkbox, onValueChange = onChange)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked, null)
        Text(text)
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
