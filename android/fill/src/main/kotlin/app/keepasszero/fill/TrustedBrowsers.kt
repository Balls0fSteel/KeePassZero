package app.keepasszero.fill

import android.content.Context
import android.content.pm.PackageManager
import android.content.pm.SigningInfo
import android.os.Build
import androidx.annotation.VisibleForTesting
import org.json.JSONObject

/**
 * Browsers whose word on which site is open can be taken: Google's list, by package name and
 * signing certificate, bundled with the app (D34).
 * Source: https://www.gstatic.com/gpm-passkeys-privileged-apps/apps.json, fetched 2026-12-22.
 */
internal class TrustedBrowsers private constructor(val json: String, testBuilds: Boolean) {
    private val certificates: Map<String, Set<String>>

    init {
        val found = HashMap<String, MutableSet<String>>()
        val apps = JSONObject(json).getJSONArray("apps")
        for (i in 0 until apps.length()) {
            val app = apps.getJSONObject(i)
            if (app.optString("type") != "android") continue
            val info = app.getJSONObject("info")
            val signatures = info.getJSONArray("signatures")
            for (j in 0 until signatures.length()) {
                val signature = signatures.getJSONObject(j)
                // Test keys are public: they count only on a phone that is a test build itself.
                if (signature.optString("build") == "userdebug" && !testBuilds) continue
                found.getOrPut(info.getString("package_name")) { HashSet() }
                    .add(signature.getString("cert_fingerprint_sha256").uppercase())
            }
        }
        certificates = found
    }

    /** [fingerprints] are SHA-256 as `AA:BB:...`. */
    fun contains(packageName: String, fingerprints: Collection<String>): Boolean {
        val known = certificates[packageName] ?: return false
        return fingerprints.isNotEmpty() && fingerprints.any { it in known }
    }

    /** Checks the app installed under [packageName]. */
    fun contains(context: Context, packageName: String): Boolean = try {
        val info = context.packageManager.getPackageInfo(packageName, PackageManager.GET_SIGNING_CERTIFICATES)
        info.signingInfo?.let { contains(packageName, provenFingerprints(it)) } ?: false
    } catch (_: PackageManager.NameNotFoundException) {
        false
    }

    companion object {
        @Volatile private var loaded: TrustedBrowsers? = null

        fun parse(json: String, testBuilds: Boolean) = TrustedBrowsers(json, testBuilds)

        fun get(context: Context): TrustedBrowsers = loaded ?: parse(
            context.resources.openRawResource(R.raw.fill_trusted_browsers).use { it.readBytes().decodeToString() },
            Build.TYPE != "user",
        ).also { loaded = it }

        @VisibleForTesting
        fun use(list: TrustedBrowsers?) {
            loaded = list
        }

        /** An app signed by several has to match with all; else its earlier keys count too. */
        private fun provenFingerprints(info: SigningInfo): List<String> =
            if (info.hasMultipleSigners()) {
                emptyList()
            } else {
                info.signingCertificateHistory.orEmpty().map { fingerprint(it.toByteArray()) }
            }

        fun fingerprint(certificate: ByteArray): String =
            app.keepasszero.fill.passkey.sha256(certificate).joinToString(":") { "%02X".format(it) }
    }
}
