package app.keepasszero.pages

import android.app.Activity
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.clickable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.keepasszero.AppModel
import app.keepasszero.Page
import app.keepasszero.R
import app.keepasszero.core.Settings
import app.keepasszero.fill.FillStatus
import app.keepasszero.ui.ChoiceLine
import app.keepasszero.ui.ConfirmDialog
import app.keepasszero.ui.FormFrame
import app.keepasszero.ui.Hint
import app.keepasszero.ui.Line
import app.keepasszero.ui.Section
import app.keepasszero.ui.SwitchLine
import app.keepasszero.ui.Words
import kotlinx.coroutines.launch

class SettingsPage(app: AppModel) : Page(app) {
    private fun set(change: (Settings) -> Settings) = app.core.settings.update(change)

    @Composable
    override fun Content() {
        val now by app.core.settings.current.collectAsStateWithLifecycle()
        FormFrame(stringResource(R.string.settings), app::back, scroll = scroll) {
            Section(stringResource(R.string.locking))
            ChoiceLine(stringResource(R.string.lock_after), withCurrent(listOf(0, 30, 60, 120, 300, 900), now.lockAfterSeconds, ::seconds), now.lockAfterSeconds) {
                set { s -> s.copy(lockAfterSeconds = it) }
            }
            ChoiceLine(stringResource(R.string.lock_idle), withCurrent(listOf(1, 2, 5, 10, 30, 0), now.idleLockMinutes, ::idle), now.idleLockMinutes) {
                set { s -> s.copy(idleLockMinutes = it) }
            }
            Hint(stringResource(R.string.lock_hint))
            QuickPart(now)
            FillPart()
            Section(stringResource(R.string.privacy))
            ChoiceLine(stringResource(R.string.clear_clipboard), withCurrent(listOf(10, 20, 30, 60, 120, 0), now.clipboardSeconds, ::clipboard), now.clipboardSeconds) {
                set { s -> s.copy(clipboardSeconds = it) }
            }
            SwitchLine(stringResource(R.string.block_screenshots), now.blockScreenshots, stringResource(R.string.block_screenshots_hint)) {
                set { s -> s.copy(blockScreenshots = it) }
            }
            RememberPart(now)
            Hint(stringResource(R.string.no_network))
            Section(stringResource(R.string.backups))
            ChoiceLine(stringResource(R.string.backup_count), withCurrent(listOf(3, 5, 10, 20, 50), now.backupCount) { it.toString() }, now.backupCount) {
                set { s -> s.copy(backupCount = it) }
            }
            Hint(stringResource(R.string.backup_count_hint))
            Section(stringResource(R.string.about))
            val context = LocalContext.current
            val version = remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty() }
            Line(stringResource(R.string.app_name), subtitle = stringResource(R.string.version, version))
            Line(
                stringResource(R.string.notices), Modifier.clickable { app.push(NoticesPage(app)) },
                stringResource(R.string.notices_hint), icon = R.drawable.ic_info,
            )
        }
    }

    @Composable
    private fun QuickPart(now: Settings) {
        val quick = app.core.quickUnlock
        val activity = LocalActivity.current
        Section(stringResource(R.string.quick_unlock))
        if (!quick.isAvailable()) return Hint(stringResource(R.string.quick_unavailable))
        val session = app.session
        if (session == null) Hint(stringResource(R.string.quick_needs_open))
        else {
            var on by remember { mutableStateOf(quick.isEnabled(session.database.id)) }
            SwitchLine(stringResource(R.string.quick_for, session.database.name), on, stringResource(R.string.quick_hint)) { wanted ->
                if (!wanted) {
                    quick.disable(session.database.id)
                    on = false
                } else activity?.let { scope.launch { on = turnOnQuickUnlock(app, it, session) } }
            }
        }
        ChoiceLine(stringResource(R.string.quick_days), withCurrent(listOf(1, 3, 7, 14, 30), now.quickUnlockDays, ::days), now.quickUnlockDays) {
            set { s -> s.copy(quickUnlockDays = it) }
        }
    }

    @Composable
    private fun FillPart() {
        val context = LocalContext.current
        val activity = LocalActivity.current
        var looked by remember { mutableIntStateOf(0) }
        // The user comes back from the system's page with a new answer.
        LifecycleResumeEffect(Unit) {
            looked++
            onPauseOrDispose { }
        }
        val autofill = remember(looked) {
            if (FillStatus.autofillSupported(context)) onOrOff(FillStatus.autofillOn(context)) else null
        }
        val passkeys = remember(looked) { if (FillStatus.passkeysSupported) onOrOff(FillStatus.passkeysOn(context)) else null }
        Section(stringResource(R.string.autofill))
        Service(R.string.autofill_passwords, R.drawable.ic_edit, autofill, R.string.autofill_unsupported) { activity?.let(FillStatus::openAutofillSettings) }
        Service(R.string.passkeys, R.drawable.ic_passkey, passkeys, R.string.passkeys_unsupported) { activity?.let(FillStatus::openPasskeySettings) }
    }

    private fun onOrOff(isOn: Boolean?): Int = when (isOn) {
        true -> R.string.service_on
        false -> R.string.service_off
        null -> R.string.service_unknown
    }

    /** [state] is null when this phone cannot do it. */
    @Composable
    private fun Service(title: Int, icon: Int, state: Int?, unsupported: Int, open: () -> Boolean?) = Line(
        stringResource(title),
        Modifier.clickable(state != null) {
            // The database stays open while the user is on the system's page.
            app.core.sessions.expectReturn()
            if (open() == false) app.problem = Words(R.string.service_page_missing)
        },
        stringResource(state ?: unsupported),
        icon = icon,
    )

    @Composable
    private fun RememberPart(now: Settings) {
        var asks by remember { mutableStateOf(false) }
        SwitchLine(stringResource(R.string.remember_databases), now.rememberDatabases, stringResource(R.string.remember_databases_hint)) {
            if (it) set { s -> s.copy(rememberDatabases = true) } else asks = true
        }
        if (asks) ConfirmDialog(
            stringResource(R.string.remember_off_title), stringResource(R.string.remember_off_text), stringResource(R.string.forget),
            { asks = false },
        ) {
            set { s -> s.copy(rememberDatabases = false) }
        }
    }

    /** A value set elsewhere stays visible and chosen. */
    @Composable
    private fun withCurrent(values: List<Int>, current: Int, label: @Composable (Int) -> String): List<Pair<Int, String>> {
        val all = if (current in values) values else values + current
        return all.map { it to label(it) }
    }
}

@Composable
private fun seconds(value: Int): String = when {
    value == 0 -> stringResource(R.string.at_once)
    value % 60 == 0 -> pluralStringResource(R.plurals.minutes, value / 60, value / 60)
    else -> pluralStringResource(R.plurals.seconds, value, value)
}

@Composable
private fun idle(value: Int): String =
    if (value == 0) stringResource(R.string.never) else pluralStringResource(R.plurals.minutes, value, value)

@Composable
private fun clipboard(value: Int): String = if (value == 0) stringResource(R.string.never) else seconds(value)

@Composable
private fun days(value: Int): String = pluralStringResource(R.plurals.days, value, value)
