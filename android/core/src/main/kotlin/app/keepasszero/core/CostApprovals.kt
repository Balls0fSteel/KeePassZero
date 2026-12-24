package app.keepasszero.core

import android.content.Context
import app.keepasszero.ffi.kdfCost

/**
 * The unusual key derivation costs the user agreed to, per database and for exactly that
 * cost, as on Apple. Nothing here is secret: the numbers stand open in the file's header.
 */
internal class CostApprovals(context: Context, private val settings: SettingsStore) {
    private val prefs = context.getSharedPreferences("kdf_costs", Context.MODE_PRIVATE)
    private val approved = mutableMapOf<String, Set<String>>()
    private val asked = mutableMapOf<String, String>()

    /**
     * Reads the header only. Throws UNUSUAL_COST when the user has to be asked first; [asks] is
     * false where nobody asks, so that a later yes is not taken for this cost.
     */
    @Synchronized
    fun check(id: String, bytes: ByteArray, asks: Boolean = true) {
        val cost = kdfCost(bytes)
        if (!cost.unusual) return
        val key = "${cost.family}:${cost.rounds}:${cost.memoryBytes}:${cost.lanes}"
        if (key in approved[id].orEmpty() || key in prefs.getStringSet(id, null).orEmpty()) return
        if (asks) asked[id] = key
        throw StorageException(Failure.UNUSUAL_COST)
    }

    /** The user said yes to what [check] refused last. */
    @Synchronized
    fun approveAsked(id: String) {
        val key = asked.remove(id) ?: return
        approved[id] = approved[id].orEmpty() + key
        if (settings.current.value.rememberDatabases) {
            prefs.edit().putStringSet(id, prefs.getStringSet(id, null).orEmpty() + key).apply()
        }
    }

    @Synchronized
    fun forget(id: String) {
        approved -= id
        asked -= id
        prefs.edit().remove(id).apply()
    }

    @Synchronized
    fun forgetAll() {
        approved.clear()
        asked.clear()
        prefs.edit().clear().apply()
    }
}
