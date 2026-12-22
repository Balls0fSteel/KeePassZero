package app.keepasszero.core

import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.security.keystore.StrongBoxUnavailableException
import java.security.GeneralSecurityException
import java.security.KeyFactory
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.PrivateKey
import java.security.ProviderException
import java.security.spec.MGF1ParameterSpec
import java.security.spec.X509EncodedKeySpec
import javax.crypto.Cipher
import javax.crypto.spec.OAEPParameterSpec
import javax.crypto.spec.PSource

/** Key pairs that seal without asking and open only with the user's biometric. */
internal interface WrappingKeys {
    /** Replaces the pair of that name. */
    fun create(alias: String)
    fun seal(alias: String, plain: ByteArray): ByteArray

    /** A cipher ready to open, once the prompt has allowed it. */
    fun opener(alias: String): Cipher
    fun delete(alias: String)
}

/**
 * RSA-2048 with OAEP in the Android Keystore, in the StrongBox chip where there is one.
 *
 * Why RSA and not an AES key: every save draws a new KDF seed (D18), so the stored material
 * must be sealed again after every save. An AES key that needs the biometric needs it for
 * sealing too, a prompt per save. Here sealing uses the public half, which needs nobody, and
 * the private half never leaves the Keystore and needs the biometric for each use. The 105
 * bytes fit into one OAEP block (190 at most), so no second layer is needed. ECDH in the
 * Keystore would need Android 12.
 */
internal class KeystoreKeys(private val askUser: Boolean = true) : WrappingKeys {
    private val store: KeyStore = KeyStore.getInstance(PROVIDER).apply { load(null) }

    // The Keystore computes MGF1 with SHA-1 whatever the digest is; both sides must agree.
    // MGF1 does not need collision resistance.
    private val padding =
        OAEPParameterSpec("SHA-256", "MGF1", MGF1ParameterSpec.SHA1, PSource.PSpecified.DEFAULT)

    override fun create(alias: String) {
        try {
            if (askUser) return generate(alias, strongBox = true)
        } catch (_: StrongBoxUnavailableException) {
        } catch (e: ProviderException) {
            // Some chips refuse with another error; the normal Keystore decides then.
        }
        try {
            generate(alias, strongBox = false)
        } catch (e: ProviderException) {
            throw GeneralSecurityException(e)
        }
    }

    private fun generate(alias: String, strongBox: Boolean) {
        val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_DECRYPT)
            .setKeySize(2048)
            .setDigests(KeyProperties.DIGEST_SHA256, KeyProperties.DIGEST_SHA1)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_RSA_OAEP)
            .setUserAuthenticationRequired(askUser)
            .setInvalidatedByBiometricEnrollment(true)
            .setIsStrongBoxBacked(strongBox)
        // Before Android 11 the default already is: a strong biometric for every use.
        if (Build.VERSION.SDK_INT >= 30) spec.setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
        KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_RSA, PROVIDER).run {
            initialize(spec.build())
            generateKeyPair()
        }
    }

    override fun seal(alias: String, plain: ByteArray): ByteArray {
        val inStore = store.getCertificate(alias)?.publicKey ?: throw GeneralSecurityException()
        // A copy outside the Keystore: its own public key object would ask for the user.
        val public = KeyFactory.getInstance("RSA").generatePublic(X509EncodedKeySpec(inStore.encoded))
        return Cipher.getInstance(CIPHER).run {
            init(Cipher.ENCRYPT_MODE, public, padding)
            doFinal(plain)
        }
    }

    override fun opener(alias: String): Cipher {
        val key = store.getKey(alias, null) as? PrivateKey ?: throw GeneralSecurityException()
        return Cipher.getInstance(CIPHER).apply { init(Cipher.DECRYPT_MODE, key, padding) }
    }

    override fun delete(alias: String) {
        runCatching { store.deleteEntry(alias) }
    }

    private companion object {
        const val PROVIDER = "AndroidKeyStore"
        const val CIPHER = "RSA/ECB/OAEPPadding"
    }
}
