package app.keepasszero.fill

import app.keepasszero.ffi.EntrySummary
import app.keepasszero.ffi.MatchOptions
import app.keepasszero.ffi.SearchOptions
import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException
import java.net.URI
import java.net.URISyntaxException

/** What a login is wanted for. It decides which entries are offered without a search. */
internal sealed interface FillTarget {
    /** A site, on the word of a trusted browser. */
    data class Site(val url: String, val anyPort: Boolean = false) : FillTarget

    /** An app's own form. */
    data class App(val packageName: String) : FillTarget

    /**
     * A web page in [packageName], from [site] as that app says (null: it does not say). It is
     * not a browser we know, so nothing is offered by itself: the app could name any site it
     * wants a password of, or show any page under a login kept for the app.
     */
    data class Claimed(val packageName: String, val site: String?) : FillTarget
}

/** The host for people to read, or null. */
internal fun hostOf(url: String): String? = try {
    URI(url).host
} catch (_: URISyntaxException) {
    null
}

/** One row to pick. No secrets, but names: never logged. */
internal class Login(
    val id: String,
    val title: String,
    val userName: String,
    val url: String,
)

/** What the entry has to hold to be of use. */
internal enum class Wanted { PASSWORD, ONE_TIME_CODE, EITHER }

internal object Logins {
    private const val APP_SCHEME = "androidapp://"

    /** The URL that binds an entry to an app, as other KeePass apps write it. */
    fun appUrl(packageName: String) = APP_SCHEME + packageName

    /** Entries that belong to [target], best match first. */
    fun matching(vault: Vault, target: FillTarget, wanted: Wanted): List<Login> {
        val entries = summaries(vault, "", wanted)
        return when (target) {
            is FillTarget.Site -> {
                val byId = entries.associateBy { it.id }
                // Android gives an app's web page without its port. A bare host matches any.
                val host = hostOf(target.url).takeIf { target.anyPort }
                val matches = vault.matchUrl(host ?: target.url, MatchOptions()).mapNotNull { byId[it.entryId] }
                if (!target.url.startsWith("http://")) return matches.map { row(vault, it) }
                // A login kept for https stays off a page anybody on the way can change. The bare host has
                // no scheme: what only it finds needs an http address of this very host.
                val plain = if (host == null) null else vault.matchUrl(target.url, MatchOptions()).map { it.entryId }.toSet()
                matches.filter { entry ->
                    urls(vault, entry).any { url ->
                        url.startsWith("http://") && (plain == null || entry.id in plain || hostOf(url).equals(host, ignoreCase = true))
                    }
                }
            }
            is FillTarget.App -> {
                val wantedUrl = appUrl(target.packageName)
                // The search is by part of the text; the check after it is exact.
                val candidates = summaries(vault, "\"${target.packageName}\"", wanted)
                candidates.filter { urls(vault, it).any { url -> url.trimEnd('/').equals(wantedUrl, ignoreCase = true) } }
            }
            is FillTarget.Claimed -> emptyList()
        }.map { row(vault, it) }
    }

    /**
     * Logins of the site that can take a passkey for [userName]: an entry holds one at most.
     * Those with that user name come first.
     */
    fun withoutPasskey(vault: Vault, rpId: String, userName: String): List<Login> {
        val free = summaries(vault, "", Wanted.PASSWORD).filter { !it.hasPasskey }.associateBy { it.id }
        return vault.matchUrl("https://$rpId", MatchOptions()).mapNotNull { free[it.entryId] }
            .map { row(vault, it) }
            .sortedByDescending { userName.isNotEmpty() && it.userName.equals(userName, ignoreCase = true) }
    }

    /** Entries found by the user's own search, by title. */
    fun search(vault: Vault, query: String, wanted: Wanted): List<Login> =
        summaries(vault, query, wanted).map { row(vault, it) }.sortedBy { it.title.lowercase() }

    fun userName(vault: Vault, id: String): String = text(vault, id, "UserName")

    /** With references to other entries followed. */
    fun password(vault: Vault, id: String): String = text(vault, id, "Password")

    private fun text(vault: Vault, id: String, field: String): String {
        val bytes = try {
            vault.resolve(id, field)
        } catch (_: VaultException.NotFound) {
            return ""
        }
        return bytes.decodeToString().also { bytes.fill(0) }
    }

    private fun summaries(vault: Vault, query: String, wanted: Wanted): List<EntrySummary> =
        vault.entries(query, SearchOptions()).filter {
            when (wanted) {
                Wanted.PASSWORD -> it.hasPassword
                Wanted.ONE_TIME_CODE -> it.hasOtp
                Wanted.EITHER -> it.hasPassword || it.hasOtp
            }
        }

    private fun row(vault: Vault, entry: EntrySummary): Login {
        val user = entry.userName ?: ""
        return Login(
            entry.id,
            entry.title ?: "",
            if ('{' in user) userName(vault, entry.id) else user,
            entry.url ?: "",
        )
    }

    /** The URL and the extra URLs of the entry (docs/KDBX.md). */
    private fun urls(vault: Vault, entry: EntrySummary): List<String> =
        vault.entry(entry.id).fields
            .filter { it.name == "URL" || it.name == "KP2A_URL" || it.name.startsWith("KP2A_URL_") }
            .mapNotNull { it.value }
}
