package app.keepasszero.fill

import app.keepasszero.core.EditOutcome
import app.keepasszero.core.Session
import app.keepasszero.core.now
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntryEdit
import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException

/** A login an app or site wants kept. [password] is wiped with [wipe]. */
internal class NewLogin(val target: FillTarget, val userName: String, val password: ByteArray) {
    fun wipe() = password.fill(0)

    val title: String
        get() = when (target) {
            is FillTarget.Site -> hostOf(target.url) ?: target.url
            is FillTarget.App -> target.packageName
            is FillTarget.Claimed -> target.site ?: ""
        }

    /** What makes the entry match next time. */
    private val url: String
        get() = when (target) {
            is FillTarget.Site -> hostOf(target.url)?.let { target.url.substringBefore("://") + "://" + it } ?: target.url
            is FillTarget.App -> Logins.appUrl(target.packageName)
            // The site, never the app: a browser would then get this login on every page.
            is FillTarget.Claimed -> target.site?.let { "https://$it" } ?: ""
        }

    /** The entries for this target that already have this user name. */
    fun existing(vault: Vault): List<Login> =
        Logins.matching(vault, target, Wanted.PASSWORD).filter { it.userName.equals(userName, ignoreCase = true) }

    /** A new entry in one step and one save. */
    suspend fun create(session: Session, groupId: String, label: String): EditOutcome {
        // Read now: the page may be closed, and the password wiped, before the edit has its turn.
        val fields = listOf(
            EntryEdit.SetField("Title", label, null),
            EntryEdit.SetField("UserName", userName, null),
            EntryEdit.SetField("Password", password.decodeToString(), true),
            EntryEdit.SetField("URL", url, null),
        )
        return session.edit { vault ->
            val id = vault.apply(Command.AddEntry(groupId), now()).createdId ?: throw VaultException.Internal()
            listOf(Command.EditEntry(id, fields))
        }
    }

    /** The old password goes to the entry's history. */
    suspend fun update(session: Session, entryId: String): EditOutcome {
        val fields = listOf(EntryEdit.SetField("Password", password.decodeToString(), true))
        return session.edit { listOf(Command.EditEntry(entryId, fields)) }
    }
}
