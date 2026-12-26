// Which fields of an entry are shown as fields, and which stand for something else.

package app.keepasszero.pages

import androidx.annotation.StringRes
import app.keepasszero.R
import app.keepasszero.ffi.FieldInfo

const val TITLE = "Title"
const val USER_NAME = "UserName"
const val PASSWORD = "Password"
const val URL = "URL"
const val NOTES = "Notes"
val standardFields = listOf(TITLE, USER_NAME, PASSWORD, URL, NOTES)

const val PASSKEY_SITE = "KPEX_PASSKEY_RELYING_PARTY"
const val PASSKEY_USER = "KPEX_PASSKEY_USERNAME"

/** A passkey is shown as one thing and never edited. */
fun isPasskeyField(name: String) = name.startsWith("KPEX_PASSKEY_")

/** Every form of one-time-code settings that KeePass apps write. */
fun isCodeField(name: String) =
    name == "otp" || name == "TOTP Seed" || name == "TOTP Settings" ||
        name.startsWith("TimeOtp-") || name.startsWith("HmacOtp-")

fun isCustomField(name: String) = name !in standardFields && !isPasskeyField(name) && !isCodeField(name)

/** Shown as dots until the user asks. */
val FieldInfo.isConcealed get() = `protected` || sensitive

/** User name, password, address, then custom fields in file order. Title and notes have their own places. */
fun shownFields(fields: List<FieldInfo>): List<FieldInfo> {
    val filled = fields.filter { it.hasValue }
    return listOf(USER_NAME, PASSWORD, URL).mapNotNull { name -> filled.firstOrNull { it.name == name } } +
        filled.filter { isCustomField(it.name) }
}

@StringRes
fun standardLabel(name: String): Int? = when (name) {
    TITLE -> R.string.title
    USER_NAME -> R.string.user_name
    PASSWORD -> R.string.password
    URL -> R.string.address
    NOTES -> R.string.notes
    else -> null
}

/** The package name in the address of an Android app, or null when it is none. */
fun appId(address: String): String? =
    address.trim().takeIf { it.startsWith("androidapp://", ignoreCase = true) }?.substringAfter("://")?.trim('/')?.ifEmpty { null }

/** The address as a web link, or null when it is none. "example.com" counts as one. */
fun webLink(text: String): String? {
    val address = text.trim()
    if (address.isEmpty() || address.any(Char::isWhitespace)) return null
    val scheme = address.substringBefore("://", "").lowercase()
    return when {
        scheme == "http" || scheme == "https" -> address.takeIf { it.length > scheme.length + 3 }
        "://" in address || !Regex("[^:/@]+\\.[^:/@]+(:\\d+)?(/.*)?").matches(address) -> null
        else -> "https://$address"
    }
}
