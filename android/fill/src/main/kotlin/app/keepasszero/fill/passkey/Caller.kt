package app.keepasszero.fill.passkey

import android.content.Context
import android.content.pm.SigningInfo
import androidx.credentials.provider.CallingAppInfo
import app.keepasszero.fill.TrustedBrowsers
import app.keepasszero.fill.appLabel

/** Who asks for a credential, and what the site will be told about it. */
internal sealed interface Caller {
    val origin: String

    /** A browser on the trusted list, speaking for the site at [origin]. */
    class Browser(override val origin: String) : Caller

    /** Any other app. It speaks only for itself, through its signing certificate. */
    class App(val packageName: String, val label: String, override val origin: String) : Caller

    companion object {
        /** Null: an app that claims to speak for a site and is not on the list. Refuse it. */
        fun of(context: Context, info: CallingAppInfo): Caller? {
            if (info.isOriginPopulated()) {
                val origin = try {
                    info.getOrigin(TrustedBrowsers.get(context).json)
                } catch (_: IllegalStateException) {
                    null
                } catch (_: IllegalArgumentException) {
                    null
                }
                return origin?.takeIf { it.isNotEmpty() }?.let { Browser(it.trimEnd('/')) }
            }
            val certificate = currentCertificate(info.signingInfo) ?: return null
            return App(info.packageName, appLabel(context, info.packageName), appOrigin(certificate))
        }

        fun appOrigin(certificate: ByteArray): String =
            "android:apk-key-hash:" + base64Url(sha256(certificate))

        private fun currentCertificate(info: SigningInfo): ByteArray? =
            info.apkContentsSigners?.firstOrNull()?.toByteArray()
    }
}

/** The site a passkey is for, as the request names it. */
internal object RelyingParty {
    /** The lower-case domain, or null when the caller may not use what it asks for. */
    fun of(requested: String?, caller: Caller): String? {
        val name = requested ?: (caller as? Caller.Browser)?.let { host(it.origin) } ?: return null
        val domain = name.lowercase()
        // The browser has checked that its page may use this domain, also through related
        // origins. "localhost" is for people who develop sites.
        if (caller is Caller.Browser && domain == "localhost") return domain
        return domain.takeIf(::isDomain)
    }

    private fun host(origin: String): String? = try {
        java.net.URI(origin).host
    } catch (_: java.net.URISyntaxException) {
        null
    }

    private fun isDomain(name: String): Boolean {
        val labels = name.split('.')
        return name.length <= 253 && labels.size >= 2 && labels.last().any { it in 'a'..'z' } &&
            labels.all { label ->
                label.length in 1..63 && !label.startsWith('-') && !label.endsWith('-') &&
                    label.all { it in 'a'..'z' || it in '0'..'9' || it == '-' }
            }
    }
}
