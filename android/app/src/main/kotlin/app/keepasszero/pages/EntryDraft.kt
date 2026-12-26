// The text of the entry form, and what changed in it. Plain Kotlin, so it is tested without a
// device.

package app.keepasszero.pages

import app.keepasszero.ffi.EntryEdit

data class FieldDraft(
    val name: String,
    val value: String,
    val isProtected: Boolean,
    /** The user set the protection; before that it follows the name. */
    val isProtectionChosen: Boolean = true,
    /** Tells rows apart while names are typed. */
    val key: Int = made++,
) {
    private companion object {
        var made = 0
    }
}

/** [data] is null for a file the entry already has. */
class FileDraft(val name: String, val size: Long?, val data: ByteArray? = null)

enum class FieldProblem { NO_NAME, SAME_NAME, RESERVED_NAME }

data class EntryDraft(
    val title: String = "",
    val userName: String = "",
    val password: String = "",
    val url: String = "",
    val notes: String = "",
    val tags: String = "",
    /** The tags that make a favorite. The form does not show them, and a save keeps them. */
    val favoriteTags: List<String> = emptyList(),
    val expiresAt: Long? = null,
    val iconId: Int = 0,
    val customIconId: String? = null,
    val fields: List<FieldDraft> = emptyList(),
    val files: List<FileDraft> = emptyList(),
    /** Names of the fields that hold a one-time code; emptied to remove it. */
    val codeFields: List<String> = emptyList(),
    /** The link of a new or changed one-time code. */
    val codeLink: String? = null,
    /** The entry keeps its passkey; false removes it. */
    val keepsPasskey: Boolean = true,
) {
    val tagList: List<String> get() = tags.split(',', ';').map(String::trim).filter(String::isNotEmpty)

    fun problem(field: FieldDraft): FieldProblem? = when {
        field.name.isBlank() -> FieldProblem.NO_NAME
        !isCustomField(field.name) -> FieldProblem.RESERVED_NAME
        fields.count { it.name == field.name } > 1 -> FieldProblem.SAME_NAME
        else -> null
    }

    val isValid: Boolean get() = fields.all { problem(it) == null }

    /** Only what differs from [old]: untouched fields, also ones we do not know, stay as they are. */
    fun changes(old: EntryDraft): List<EntryEdit> = buildList {
        fun standard(name: String, new: String, before: String) {
            if (new != before) add(EntryEdit.SetField(name, new, null))
        }
        standard(TITLE, title, old.title)
        standard(USER_NAME, userName, old.userName)
        standard(PASSWORD, password, old.password)
        standard(URL, url, old.url)
        standard(NOTES, notes, old.notes)

        val names = fields.map { it.name }.toSet()
        old.fields.filter { it.name !in names }.forEach { add(EntryEdit.RemoveField(it.name)) }
        val before = old.fields.associateBy { it.name }
        fields.forEach {
            val was = before[it.name]
            if (was == null || was.value != it.value || was.isProtected != it.isProtected) {
                add(EntryEdit.SetField(it.name, it.value, it.isProtected))
            }
        }
        // Storing a code clears what the old one leaves behind.
        if (codeLink != null) add(EntryEdit.SetOneTimeCode(codeLink))
        else if (old.codeFields.any { it !in codeFields }) add(EntryEdit.RemoveOneTimeCode)
        if (old.keepsPasskey && !keepsPasskey) add(EntryEdit.RemovePasskey)

        val kept = files.map { it.name }.toSet()
        old.files.filter { it.name !in kept }.forEach { add(EntryEdit.RemoveAttachment(it.name)) }
        files.forEach { file -> file.data?.let { add(EntryEdit.SetAttachment(file.name, it, false)) } }

        if (tagList != old.tagList) add(EntryEdit.SetTags((tagList + favoriteTags.filterNot { it in tagList }).joinToString(";").ifEmpty { null }))
        if (expiresAt != old.expiresAt) add(EntryEdit.SetExpiry(expiresAt))
        if (iconId != old.iconId || customIconId != old.customIconId) add(EntryEdit.SetIcon(iconId.toUInt(), customIconId))
    }

    fun changesCode(old: EntryDraft) = codeLink != null || codeFields != old.codeFields

    /** The names the user could find changed underneath the form. */
    fun touched(old: EntryDraft): Set<String> = changes(old).mapNotNull {
        when (it) {
            is EntryEdit.SetField -> it.name
            is EntryEdit.RemoveField -> it.name
            else -> null
        }
    }.toSet()

    fun value(name: String): String? = when (name) {
        TITLE -> title
        USER_NAME -> userName
        PASSWORD -> password
        URL -> url
        NOTES -> notes
        else -> fields.firstOrNull { it.name == name }?.value
    }
}
