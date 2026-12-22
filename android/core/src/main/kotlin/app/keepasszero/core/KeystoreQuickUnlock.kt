package app.keepasszero.core

import android.app.Activity
import android.content.Context
import android.security.keystore.KeyPermanentlyInvalidatedException
import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException
import java.nio.ByteBuffer
import java.security.GeneralSecurityException
import java.util.Base64

/**
 * Quick unlock (D20, D34). What is stored: the core's material and, in front of it, the time
 * the credentials were last typed, encrypted for a key whose private half needs the biometric.
 */
internal class KeystoreQuickUnlock(
    context: Context,
    private val settings: SettingsStore,
    private val keys: WrappingKeys = KeystoreKeys(),
    private val prompt: BiometricCheck = SystemPrompt,
) : QuickUnlock {
    private val app = context.applicationContext
    private val prefs = app.getSharedPreferences("quick_unlock", Context.MODE_PRIVATE)

    private fun alias(id: String) = "quick-$id"

    override fun isAvailable() = settings.current.value.rememberDatabases && prompt.isAvailable(app)

    override fun isEnabled(databaseId: String) = prefs.getBoolean("on-$databaseId", false)

    override fun isReady(databaseId: String) =
        isEnabled(databaseId) && prefs.contains("blob-$databaseId") && !isExpired(typedAt(databaseId))

    /** When the credentials were last typed, by the wrapped material's date. */
    fun typedAt(id: String) = prefs.getLong("time-$id", 0)

    private fun isExpired(typedAt: Long): Boolean {
        val age = System.currentTimeMillis() - typedAt
        return age < 0 || age > settings.current.value.quickUnlockDays * DAY
    }

    override suspend fun enable(activity: Activity, session: Session): Boolean {
        if (!isAvailable()) return false
        val id = session.database.id
        val material = try {
            session.read { it.quickUnlockMaterial() }
        } catch (_: VaultException) {
            return false
        }
        val typedAt = (session as? DatabaseSession)?.fullUnlockAt ?: System.currentTimeMillis()
        return try {
            onIo { keys.create(alias(id)) }
            prefs.edit().putBoolean("on-$id", true).apply()
            // Opening it once proves that the biometric works with this key.
            val opened = if (keep(id, material, typedAt)) open(activity, id, R.string.core_quick_unlock_enable_title) else null
            val works = opened.contentEquals(material)
            opened?.fill(0)
            if (!works) disable(id)
            works
        } catch (_: GeneralSecurityException) {
            disable(id)
            false
        } finally {
            material.fill(0)
        }
    }

    override suspend fun unwrap(activity: Activity, databaseId: String): ByteArray? {
        if (!isReady(databaseId)) return null
        return open(activity, databaseId, R.string.core_quick_unlock_title)
    }

    private suspend fun open(activity: Activity, id: String, title: Int): ByteArray? {
        val blob = prefs.getString("blob-$id", null)?.let { Base64.getDecoder().decode(it) } ?: return null
        val plain = try {
            val cipher = onIo { keys.opener(alias(id)) }
            val allowed = prompt.ask(activity, cipher, title) ?: return null
            onIo { allowed.doFinal(blob) }
        } catch (_: KeyPermanentlyInvalidatedException) {
            // A finger or face was added. Only the user may turn it on again.
            disable(id)
            return null
        } catch (_: GeneralSecurityException) {
            return null
        }
        try {
            if (plain.size <= TIME || isExpired(ByteBuffer.wrap(plain).long)) return null
            return plain.copyOfRange(TIME, plain.size)
        } finally {
            plain.fill(0)
        }
    }

    /** The material to store after a save or full unlock; null when quick unlock is off. */
    fun materialToKeep(id: String, vault: Vault): ByteArray? {
        if (!isEnabled(id)) return null
        return try {
            vault.quickUnlockMaterial()
        } catch (_: VaultException) {
            null
        }
    }

    /** Stores [material] without a prompt: only the public half of the key is needed. */
    fun keep(id: String, material: ByteArray, typedAt: Long): Boolean {
        if (!isEnabled(id)) return false
        val plain = ByteBuffer.allocate(TIME + material.size).putLong(typedAt).put(material).array()
        return try {
            val blob = keys.seal(alias(id), plain)
            prefs.edit().putString("blob-$id", Base64.getEncoder().encodeToString(blob))
                .putLong("time-$id", typedAt).apply()
            true
        } catch (_: GeneralSecurityException) {
            forgetMaterial(id)
            false
        } finally {
            plain.fill(0)
        }
    }

    /** Stays on: the next full unlock stores new material. */
    fun forgetMaterial(id: String) = prefs.edit().remove("blob-$id").remove("time-$id").apply()

    override fun disable(databaseId: String) {
        forgetMaterial(databaseId)
        prefs.edit().remove("on-$databaseId").apply()
        keys.delete(alias(databaseId))
    }

    fun disableAll() = prefs.all.keys.filter { it.startsWith("on-") }.forEach { disable(it.removePrefix("on-")) }

    private companion object {
        const val TIME = Long.SIZE_BYTES
        const val DAY = 86_400_000L
    }
}
