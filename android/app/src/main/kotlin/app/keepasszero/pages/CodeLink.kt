// A one-time-code link (`otpauth://`) from a web page, a QR code or another app. It holds a
// secret and comes from outside: the core checks it, it is kept in memory only, dropped after a
// while, and stored only in the entry the user picks.

package app.keepasszero.pages

import app.keepasszero.ffi.EntrySummary
import app.keepasszero.ffi.oneTimeCodeSetup
import java.net.URI
import java.net.URISyntaxException
import java.text.Normalizer

class CodeLink(val uri: String, val issuer: String?, val account: String?) {
    val name: String? get() = issuer ?: account

    /**
     * How well an entry fits: its service by title or address, then the account. Null when it
     * does not. An account alone counts only when the link names no service: one e-mail address
     * is the user name of many entries.
     */
    fun score(entry: EntrySummary): Int? {
        val sameAccount = account != null && account.equals(entry.userName, ignoreCase = true)
        val service = plain(issuer.orEmpty())
        if (service.isEmpty()) return if (sameAccount) 1 else null
        val title = plain(entry.title.orEmpty())
        val host = plain(host(entry.url.orEmpty()))
        val sameService = title == service ||
            (service.length >= 3 && (service in title || service in host)) ||
            (title.length >= 3 && title in service)
        return if (!sameService) null else if (sameAccount) 2 else 1
    }

    companion object {
        /** Throws the core's error for a link that sets up nothing usable. */
        fun read(uri: String): CodeLink {
            val setup = oneTimeCodeSetup(uri)
            return CodeLink(uri, setup.issuer, setup.account)
        }

        /** Letters and digits only, without case or accents ("Git Hub" fits "github.com"). */
        private fun plain(text: String) =
            Normalizer.normalize(text, Normalizer.Form.NFD).filter(Char::isLetterOrDigit).lowercase()

        private fun host(url: String): String = try {
            URI(if ("://" in url) url else "https://$url").host.orEmpty()
        } catch (_: URISyntaxException) {
            ""
        }
    }
}
