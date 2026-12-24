package app.keepasszero.core

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

internal class PrefsSettings(context: Context) : SettingsStore {
    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)
    private val _current = MutableStateFlow(load())
    override val current: StateFlow<Settings> = _current.asStateFlow()

    /** Told about every change, with the settings from before. */
    var onChange: (old: Settings, new: Settings) -> Unit = { _, _ -> }

    private fun load(): Settings {
        val d = Settings()
        return Settings(
            prefs.getInt("lockAfterSeconds", d.lockAfterSeconds),
            prefs.getInt("idleLockMinutes", d.idleLockMinutes),
            prefs.getInt("clipboardSeconds", d.clipboardSeconds),
            prefs.getBoolean("rememberDatabases", d.rememberDatabases),
            prefs.getInt("quickUnlockDays", d.quickUnlockDays),
            prefs.getBoolean("blockScreenshots", d.blockScreenshots),
            prefs.getInt("backupCount", d.backupCount),
            prefs.getBoolean("newestFirst", d.newestFirst),
        )
    }

    override fun update(change: (Settings) -> Settings) {
        val (old, new) = synchronized(this) {
            val old = _current.value
            val new = change(old)
            prefs.edit()
                .putInt("lockAfterSeconds", new.lockAfterSeconds)
                .putInt("idleLockMinutes", new.idleLockMinutes)
                .putInt("clipboardSeconds", new.clipboardSeconds)
                .putBoolean("rememberDatabases", new.rememberDatabases)
                .putInt("quickUnlockDays", new.quickUnlockDays)
                .putBoolean("blockScreenshots", new.blockScreenshots)
                .putInt("backupCount", new.backupCount)
                .putBoolean("newestFirst", new.newestFirst)
                .apply()
            _current.value = new
            old to new
        }
        if (old != new) onChange(old, new)
    }
}
