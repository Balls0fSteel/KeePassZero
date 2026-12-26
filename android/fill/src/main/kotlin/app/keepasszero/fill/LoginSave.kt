package app.keepasszero.fill

import app.keepasszero.core.EditOutcome
import app.keepasszero.core.Session
import app.keepasszero.core.now
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntryEdit
import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException

/** The URL that makes an entry match [this] next time. */
internal val FillTarget.address: String
    get() = when (this) {
        is FillTarget.Site -> hostOf(url)?.let { url.substringBefore("://") + "://" + it } ?: url
        is FillTarget.App -> Logins.appUrl(packageName)
        // The site, never the app: a browser would then get this login on every page.
        is FillTarget.Claimed -> site?.let { "https://$it" } ?: ""
    }

/** Adds [target] to the addresses of an entry, so that it is offered there from now on. */
internal suspend fun remember(session: Session, entryId: String, target: FillTarget): EditOutcome =
    session.edit { vault ->
        val fields = vault.entry(entryId).fields
        val used = fields.map { it.name }.toSet()
        val name = if (fields.none { it.name == "URL" && it.hasValue }) {
            "URL"
        } else {
            generateSequence(0) { it + 1 }.map { if (it == 0) "KP2A_URL" else "KP2A_URL_$it" }.first { it !in used }
        }
        listOf(Command.EditEntry(entryId, listOf(EntryEdit.SetField(name, target.address, null))))
    }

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
    private val url: String get() = target.address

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
