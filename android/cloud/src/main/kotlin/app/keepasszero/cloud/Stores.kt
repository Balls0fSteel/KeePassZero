package app.keepasszero.cloud

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import app.keepasszero.core.CloudAccount
import app.keepasszero.core.CloudItem
import app.keepasszero.core.sha256
import app.keepasszero.core.writeDurably
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import org.json.JSONArray
import org.json.JSONObject

internal interface Sealer {
    fun seal(plain: ByteArray): ByteArray
    fun open(sealed: ByteArray): ByteArray
}

/** AES-256-GCM with a key that stays in the Android Keystore. */
internal class KeystoreSealer(private val alias: String = "cloud-accounts") : Sealer {
    private val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

    private fun key(): SecretKey = store.getKey(alias, null) as? SecretKey ?: KeyGenerator
        .getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(
                KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setKeySize(256).setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build()
            )
            generateKey()
        }

    override fun seal(plain: ByteArray): ByteArray = Cipher.getInstance(CIPHER).run {
        init(Cipher.ENCRYPT_MODE, key())
        iv + doFinal(plain)
    }

    override fun open(sealed: ByteArray): ByteArray = Cipher.getInstance(CIPHER).run {
        init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, IV))
        doFinal(sealed, IV, sealed.size - IV)
    }

    private companion object {
        const val CIPHER = "AES/GCM/NoPadding"
        const val IV = 12
    }
}

/** Who is signed in, and the token that keeps it so. */
internal class AccountStore(private val file: File, private val sealer: Sealer) {
    /** [root]: see [Person]. */
    class Kept(val account: CloudAccount, val refresh: String, val root: String? = null)

    /** An unreadable file, say after a restored phone, means signing in again. */
    fun load(): List<Kept> = runCatching {
        val json = JSONArray(String(sealer.open(file.readBytes()), Charsets.UTF_8))
        (0 until json.length()).map { json.getJSONObject(it) }
            .map {
                val account = CloudAccount(it.getString("id"), it.getString("label"))
                Kept(account, it.getString("refresh"), it.optString("root").ifEmpty { null })
            }
    }.getOrDefault(emptyList())

    fun save(all: List<Kept>) {
        if (all.isEmpty()) {
            file.delete()
            return
        }
        val json = JSONArray()
        all.forEach {
            val about = JSONObject().put("id", it.account.id).put("label", it.account.label)
            json.put(about.put("refresh", it.refresh).putOpt("root", it.root))
        }
        writeDurably(file, sealer.seal(json.toString().toByteArray()))
    }
}

/** The last version seen of each file, still encrypted as it came, for when there is no connection. */
internal class FileCache(private val folder: File) {
    class Seen(val name: String, val tag: String, val bytes: ByteArray) {
        val hash = sha256(bytes)
    }

    private fun file(address: String) = File(folder, sha256(address.toByteArray()))

    fun load(address: String): Seen? = runCatching {
        val whole = file(address).readBytes()
        val end = whole.indexOf('\n'.code.toByte())
        val about = JSONObject(String(whole, 0, end, Charsets.UTF_8))
        val seen = Seen(about.getString("name"), about.getString("tag"), whole.copyOfRange(end + 1, whole.size))
        seen.takeIf { it.hash == about.getString("hash") }
    }.getOrNull()

    fun save(address: String, seen: Seen) {
        val about = JSONObject().put("name", seen.name).put("tag", seen.tag).put("hash", seen.hash)
        writeDurably(file(address), about.toString().toByteArray() + '\n'.code.toByte() + seen.bytes)
    }

    fun clear() {
        folder.deleteRecursively()
    }

    fun remove(address: String) {
        file(address).delete()
    }
}

internal fun RemoteFile.seen(bytes: ByteArray) = FileCache.Seen(item.name, tag, bytes)
internal fun FileCache.Seen.item(id: String) = CloudItem(id, name, false, bytes.size.toLong(), null)
