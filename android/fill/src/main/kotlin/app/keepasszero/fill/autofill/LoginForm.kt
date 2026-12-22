package app.keepasszero.fill.autofill

import android.text.InputType

/** One field or container of another app's screen, free of Android classes for the tests. */
internal class FormNode<Id>(
    val id: Id?,
    val children: List<FormNode<Id>> = emptyList(),
    /** Takes text from autofill and can be seen. */
    val textField: Boolean = false,
    /** The app marked it, or everything in it, as nothing to fill. */
    val excluded: Boolean = false,
    val excludedInside: Boolean = false,
    val focused: Boolean = false,
    val hints: List<String> = emptyList(),
    val inputType: Int = 0,
    /** HTML attributes with lower-case names; empty outside a web page. */
    val html: Map<String, String> = emptyMap(),
    /** The field's names inside the app and the text shown while it is empty. */
    val names: List<String> = emptyList(),
    val webDomain: String? = null,
    val webScheme: String? = null,
    val text: CharSequence? = null,
)

/** The login fields of one screen or one site's part of a page. */
internal class LoginForm<Id>(
    val userName: FormNode<Id>?,
    val password: FormNode<Id>?,
    val newPassword: FormNode<Id>?,
    val oneTimeCode: FormNode<Id>?,
    val webDomain: String?,
    val webScheme: String?,
) {
    /** From a web page, also when the app does not name the site. */
    val isWeb get() = webDomain != null || fields.any { it.html.isNotEmpty() }
    val fields get() = listOfNotNull(userName, password, newPassword, oneTimeCode)
}

/** Finds what to fill, from what apps and pages say about their fields. */
internal object FormReader {
    private enum class Role { USER_NAME, PASSWORD, NEW_PASSWORD, ONE_TIME_CODE, PLAIN, OTHER }

    private class Field<Id>(val node: FormNode<Id>, val domain: String?, val scheme: String?, val role: Role)

    /** Null when there is nothing for us. */
    fun <Id> read(roots: List<FormNode<Id>>): LoginForm<Id>? {
        val all = ArrayList<Field<Id>>()
        roots.forEach { collect(it, null, null, all) }
        val focused = all.find { it.node.focused }
        // A frame from another site must never get this site's password.
        val anchor = focused ?: all.firstOrNull { it.role != Role.PLAIN && it.role != Role.OTHER } ?: return null
        val fields = all.filter { it.domain == anchor.domain && it.scheme == anchor.scheme }

        val password = nearest(fields, Role.PASSWORD, focused)
        val newPassword = nearest(fields, Role.NEW_PASSWORD, focused)
        val code = nearest(fields, Role.ONE_TIME_CODE, focused)
        val firstPassword = listOfNotNull(password, newPassword).minByOrNull { fields.indexOf(it) }
        val userName = nearest(fields, Role.USER_NAME, focused)
            // Without a sign, the text field right before the password is the user name.
            ?: firstPassword?.let { fields.subList(0, fields.indexOf(it)).lastOrNull { field -> field.role == Role.PLAIN } }
        val form = LoginForm(
            userName?.node, password?.node, newPassword?.node, code?.node, anchor.domain, anchor.scheme,
        )
        if (form.fields.isEmpty()) return null
        // The user is in a field that is none of these, such as a search box.
        if (focused != null && focused.node !in form.fields) return null
        return form
    }

    private fun <Id> nearest(fields: List<Field<Id>>, role: Role, focused: Field<Id>?): Field<Id>? =
        focused?.takeIf { it.role == role } ?: fields.firstOrNull { it.role == role }

    private fun <Id> collect(node: FormNode<Id>, domain: String?, scheme: String?, into: MutableList<Field<Id>>) {
        val ownDomain = node.webDomain?.takeIf { it.isNotEmpty() }
        val here = ownDomain ?: domain
        val hereScheme = if (ownDomain != null) node.webScheme else node.webScheme ?: scheme
        if (node.textField && node.id != null && !node.excluded) into.add(Field(node, here, hereScheme, role(node)))
        if (!node.excludedInside) node.children.forEach { collect(it, here, hereScheme, into) }
    }

    private fun role(node: FormNode<*>): Role {
        for (hint in node.hints) hintRole(hint)?.let { return it }
        val type = node.html["type"]?.lowercase()
        if (type != null && type !in HTML_TEXT) return Role.OTHER
        val complete = node.html["autocomplete"]?.lowercase()?.split(' ', '\t', '\n').orEmpty()
        for (token in complete) {
            when {
                token == "username" -> return Role.USER_NAME
                token == "email" && type != "password" -> return Role.USER_NAME
                token == "current-password" -> return Role.PASSWORD
                token == "new-password" -> return Role.NEW_PASSWORD
                token == "one-time-code" -> return Role.ONE_TIME_CODE
                token.startsWith("cc-") -> return Role.OTHER
            }
        }
        val names = node.names + listOfNotNull(node.html["name"], node.html["id"], node.html["placeholder"])
        val words = names.flatMap(::words)
        val oneTime = words.any { it in CODE_WORDS } || names.any { CODE_PHRASE.containsMatchIn(it) }
        if (type == "password" || isPassword(node.inputType)) {
            return when {
                oneTime -> Role.ONE_TIME_CODE
                words.any { it in NEW_WORDS } -> Role.NEW_PASSWORD
                else -> Role.PASSWORD
            }
        }
        // "off" is often put on login fields to no good end, but a guess should heed it.
        if ("off" in complete) return Role.PLAIN
        return when {
            oneTime -> Role.ONE_TIME_CODE
            words.any { it in SEARCH_WORDS } -> Role.OTHER
            type == "email" || isEmail(node.inputType) -> Role.USER_NAME
            words.any { it in USER_WORDS } -> Role.USER_NAME
            else -> Role.PLAIN
        }
    }

    /** Null: not a hint about a login. */
    private fun hintRole(hint: String): Role? = when (hint.lowercase()) {
        "username", "newusername", "emailaddress", "email" -> Role.USER_NAME
        "password", "current-password" -> Role.PASSWORD
        "newpassword", "new-password" -> Role.NEW_PASSWORD
        "2faappotpcode", "one-time-code" -> Role.ONE_TIME_CODE
        // Codes sent by message are not ours, and cards and addresses neither.
        "notapplicable", "smsotpcode", "emailotpcode", "wifipassword", "creditcardnumber",
        "creditcardsecuritycode", "creditcardexpirationdate", "giftcardpin", "promocode",
        -> Role.OTHER
        else -> if (hint.startsWith("smsOTPCode", ignoreCase = true)) Role.OTHER else null
    }

    private fun isPassword(inputType: Int): Boolean {
        val variation = inputType and InputType.TYPE_MASK_VARIATION
        return when (inputType and InputType.TYPE_MASK_CLASS) {
            InputType.TYPE_CLASS_TEXT -> variation == InputType.TYPE_TEXT_VARIATION_PASSWORD ||
                variation == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD ||
                variation == InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
            InputType.TYPE_CLASS_NUMBER -> variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD
            else -> false
        }
    }

    private fun isEmail(inputType: Int): Boolean {
        val variation = inputType and InputType.TYPE_MASK_VARIATION
        return inputType and InputType.TYPE_MASK_CLASS == InputType.TYPE_CLASS_TEXT &&
            (
                variation == InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS ||
                    variation == InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS
                )
    }

    /** `loginUserName_2` gives login, user, name and username. */
    private fun words(name: String): List<String> {
        val parts = name.replace(CAMEL, "$1 $2").lowercase().split(NOT_LETTERS).filter { it.isNotEmpty() }
        return parts + parts.zipWithNext { a, b -> a + b }
    }

    private val CAMEL = Regex("([a-z0-9])([A-Z])")
    private val NOT_LETTERS = Regex("[^\\p{L}0-9]+")
    private val CODE_PHRASE = Regex("one.?time|2.?factor|two.?factor|verification.?code", RegexOption.IGNORE_CASE)
    private val HTML_TEXT = setOf("text", "email", "tel", "number", "password", "url", "")
    private val CODE_WORDS = setOf("otp", "totp", "2fa", "mfa", "onetimecode", "authcode", "tfa")
    private val USER_WORDS = setOf("user", "username", "userid", "login", "loginid", "email", "mail", "account")
    private val NEW_WORDS = setOf("new", "confirm", "repeat", "retype", "newpassword", "confirmpassword")
    private val SEARCH_WORDS = setOf("search", "query")
}
