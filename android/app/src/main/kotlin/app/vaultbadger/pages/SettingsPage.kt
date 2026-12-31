package app.vaultbadger.pages

import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.size
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.vaultbadger.AppModel
import app.vaultbadger.Page
import app.vaultbadger.R
import app.vaultbadger.core.Settings
import app.vaultbadger.fill.Chrome
import app.vaultbadger.fill.ChromeFilling
import app.vaultbadger.fill.FillStatus
import app.vaultbadger.ui.ChoiceLine
import app.vaultbadger.ui.ConfirmDialog
import app.vaultbadger.ui.FormFrame
import app.vaultbadger.ui.Hint
import app.vaultbadger.ui.Line
import app.vaultbadger.ui.Onward
import app.vaultbadger.ui.Panel
import app.vaultbadger.ui.Section
import app.vaultbadger.ui.SwitchLine
import app.vaultbadger.ui.Words
import app.vaultbadger.ui.size

class SettingsPage(app: AppModel) : Page(app) {
    private fun set(change: (Settings) -> Settings) = app.core.settings.update(change)

    @Composable
    override fun Content() {
        val now by app.core.settings.current.collectAsStateWithLifecycle()
        FormFrame(stringResource(R.string.settings), app::back, scroll = scroll) {
            Panel(title = stringResource(R.string.locking)) {
                row {
                    ChoiceLine(stringResource(R.string.lock_after), withCurrent(listOf(0, 30, 60, 120, 300, 900), now.lockAfterSeconds) { seconds(it) }, now.lockAfterSeconds) {
                        set { s -> s.copy(lockAfterSeconds = it) }
                    }
                }
                row {
                    ChoiceLine(stringResource(R.string.lock_idle), withCurrent(listOf(1, 2, 5, 10, 30, 0), now.idleLockMinutes) { idle(it) }, now.idleLockMinutes) {
                        set { s -> s.copy(idleLockMinutes = it) }
                    }
                }
            }
            Hint(stringResource(R.string.lock_hint))
            QuickPart(now)
            FillPart()
            Panel(title = stringResource(R.string.privacy)) {
                row {
                    ChoiceLine(stringResource(R.string.clear_clipboard), withCurrent(listOf(10, 20, 30, 60, 120, 0), now.clipboardSeconds) { clipboard(it) }, now.clipboardSeconds) {
                        set { s -> s.copy(clipboardSeconds = it) }
                    }
                }
                row {
                    SwitchLine(stringResource(R.string.block_screenshots), now.blockScreenshots, stringResource(R.string.block_screenshots_hint)) {
                        set { s -> s.copy(blockScreenshots = it) }
                    }
                }
                row { RememberPart(now) }
            }
            Hint(stringResource(R.string.no_network))
            Panel(title = stringResource(R.string.backups)) {
                row {
                    ChoiceLine(stringResource(R.string.backup_count), withCurrent(listOf(3, 5, 10, 20, 50), now.backupCount) { it.toString() }, now.backupCount) {
                        set { s -> s.copy(backupCount = it) }
                    }
                }
            }
            Hint(stringResource(R.string.backup_count_hint))
            val context = LocalContext.current
            val version = remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty() }
            Panel(title = stringResource(R.string.about)) {
                row {
                    Line(
                        stringResource(R.string.app_name), subtitle = stringResource(R.string.version, version),
                        leading = { Image(painterResource(R.drawable.ic_badger), null, Modifier.size(24.dp)) },
                    )
                }
                row {
                    Line(
                        stringResource(R.string.notices), Modifier.clickable { app.push(NoticesPage(app)) },
                        stringResource(R.string.notices_hint), icon = R.drawable.ic_info, trailing = { Onward() },
                    )
                }
            }
        }
    }

    @Composable
    private fun QuickPart(now: Settings) {
        val session = app.session
        if (!app.core.quickUnlock.isAvailable()) {
            Section(stringResource(R.string.quick_unlock))
            return Hint(stringResource(R.string.quick_unavailable))
        }
        Panel(title = stringResource(R.string.quick_unlock)) {
            if (session != null) row { QuickUnlockSwitch(app, session, scope) }
            row {
                ChoiceLine(stringResource(R.string.quick_days), withCurrent(listOf(1, 3, 7, 14, 30), now.quickUnlockDays) { days(it) }, now.quickUnlockDays) {
                    set { s -> s.copy(quickUnlockDays = it) }
                }
            }
        }
        if (session == null) Hint(stringResource(R.string.quick_needs_open))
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
        // Chrome matters only while our service is the one Android uses.
        val chromes by produceState(emptyMap<Chrome, ChromeFilling>(), looked) {
            value = if (autofill == R.string.service_on) FillStatus.chromeFilling(context).filterValues { it != ChromeFilling.ABSENT }
            else emptyMap()
        }
        val passkeys = remember(looked) { if (FillStatus.passkeysSupported) onOrOff(FillStatus.passkeysOn(context)) else null }
        Panel(title = stringResource(R.string.autofill)) {
            row {
                Service(R.string.autofill_passwords, R.drawable.ic_key, autofill, R.string.autofill_unsupported) { activity?.let(FillStatus::openAutofillSettings) }
            }
            chromes.forEach { (chrome, state) ->
                row { ChromeLine(chrome, state) { activity?.let { FillStatus.openChromeSettings(it, chrome) } } }
            }
            row {
                Service(R.string.passkeys, R.drawable.ic_passkey, passkeys, R.string.passkeys_unsupported) { activity?.let(FillStatus::openPasskeySettings) }
            }
        }
    }

    /** Stands out while Chrome still ignores the service that was just turned on. */
    @Composable
    private fun ChromeLine(chrome: Chrome, state: ChromeFilling, open: () -> Boolean?) {
        val isOff = state == ChromeFilling.OFF
        val colors = MaterialTheme.colorScheme
        CompositionLocalProvider(LocalContentColor provides if (isOff) colors.onTertiaryContainer else LocalContentColor.current) {
            Line(
                stringResource(if (chrome == Chrome.BETA) R.string.chrome_beta_filling else R.string.chrome_filling),
                Modifier.background(if (isOff) colors.tertiaryContainer else Color.Transparent).clickable {
                    app.core.sessions.expectReturn()
                    if (open() == false) app.problem = Words(R.string.chrome_page_missing)
                },
                stringResource(
                    when (state) {
                        ChromeFilling.ON -> R.string.service_on
                        ChromeFilling.OFF -> R.string.chrome_off
                        else -> R.string.chrome_unknown
                    },
                ),
                icon = if (isOff) R.drawable.ic_warning else R.drawable.ic_globe,
            )
        }
    }

    private fun onOrOff(isOn: Boolean?): Int = when (isOn) {
        true -> R.string.service_on
        false -> R.string.service_off
        null -> R.string.service_unknown
    }

    /** [state] is null when this phone cannot do it. */
    @Composable
    private fun Service(title: Int, icon: Int, state: Int?, unsupported: Int, open: () -> Boolean?) {
        val appName = stringResource(R.string.app_name)
        Line(
            stringResource(title),
            Modifier.clickable(state != null) {
                // The database stays open while the user is on the system's page.
                app.core.sessions.expectReturn()
                if (open() == false) app.problem = Words(R.string.service_page_missing, appName)
            },
            when (state) {
                R.string.service_off -> stringResource(R.string.service_off, appName)
                else -> stringResource(state ?: unsupported)
            },
            icon = icon,
        )
    }

    @Composable
    private fun RememberPart(now: Settings) {
        var asks by rememberSaveable { mutableStateOf(false) }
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
