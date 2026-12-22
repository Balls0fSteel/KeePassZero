package app.keepasszero.core

import android.app.Activity
import android.content.Context
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.hardware.fingerprint.FingerprintManager
import android.os.Build
import android.os.CancellationSignal
import javax.crypto.Cipher
import kotlin.coroutines.resume
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

/** Lets the user allow one use of a key. */
internal interface BiometricCheck {
    fun isAvailable(context: Context): Boolean

    /** The cipher, allowed; null when the user cancelled or was not recognised. */
    suspend fun ask(activity: Activity, cipher: Cipher, title: Int): Cipher?
}

internal object SystemPrompt : BiometricCheck {
    @Suppress("DEPRECATION")
    override fun isAvailable(context: Context): Boolean = when {
        Build.VERSION.SDK_INT >= 30 -> context.getSystemService(BiometricManager::class.java)
            ?.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG) == BiometricManager.BIOMETRIC_SUCCESS
        // Android 10 does not tell strong from weak; making the key then refuses a weak one.
        Build.VERSION.SDK_INT >= 29 -> context.getSystemService(BiometricManager::class.java)
            ?.canAuthenticate() == BiometricManager.BIOMETRIC_SUCCESS
        else -> runCatching {
            context.getSystemService(FingerprintManager::class.java)?.hasEnrolledFingerprints()
        }.getOrNull() == true
    }

    override suspend fun ask(activity: Activity, cipher: Cipher, title: Int): Cipher? = withContext(Dispatchers.Main) {
        suspendCancellableCoroutine { waiting ->
            val signal = CancellationSignal()
            waiting.invokeOnCancellation { signal.cancel() }
            fun answer(result: Cipher?) {
                if (waiting.isActive) waiting.resume(result)
            }
            val enabling = title == R.string.core_quick_unlock_enable_title
            val other = if (enabling) R.string.core_quick_unlock_cancel else R.string.core_quick_unlock_password
            val prompt = BiometricPrompt.Builder(activity)
                .setTitle(activity.getString(title))
                .setNegativeButton(activity.getString(other), activity.mainExecutor) { _, _ -> answer(null) }
            if (Build.VERSION.SDK_INT >= 29) prompt.setConfirmationRequired(false)
            if (Build.VERSION.SDK_INT >= 30) prompt.setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_STRONG)
            val callback = object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) =
                    answer(result.cryptoObject?.cipher)

                override fun onAuthenticationError(code: Int, message: CharSequence?) = answer(null)
            }
            prompt.build().authenticate(BiometricPrompt.CryptoObject(cipher), signal, activity.mainExecutor, callback)
        }
    }
}
