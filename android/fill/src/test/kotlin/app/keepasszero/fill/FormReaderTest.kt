package app.keepasszero.fill

import android.text.InputType
import app.keepasszero.fill.autofill.FormNode
import app.keepasszero.fill.autofill.FormReader
import app.keepasszero.fill.autofill.LoginForm
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class FormReaderTest {
    private val hidden = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD

    private fun field(
        id: String, focused: Boolean = false, hints: List<String> = emptyList(), inputType: Int = InputType.TYPE_CLASS_TEXT,
        html: Map<String, String> = emptyMap(), names: List<String> = emptyList(), excluded: Boolean = false,
    ) = FormNode(id, textField = true, focused = focused, hints = hints, inputType = inputType, html = html, names = names, excluded = excluded)

    private fun input(id: String, vararg html: Pair<String, String>, focused: Boolean = false) =
        field(id, focused = focused, inputType = 0, html = mapOf(*html))

    private fun page(domain: String?, vararg nodes: FormNode<String>, scheme: String? = "https") =
        FormNode<String>(null, children = nodes.toList(), webDomain = domain, webScheme = scheme)

    private fun read(vararg nodes: FormNode<String>) = FormReader.read(nodes.toList())

    private fun check(form: LoginForm<String>?, user: String?, password: String?, new: String? = null, code: String? = null) {
        assertEquals(listOf(user, password, new, code), listOf(form?.userName, form?.password, form?.newPassword, form?.oneTimeCode).map { it?.id })
    }

    @Test
    fun followsTheAppsHints() {
        check(read(field("a", hints = listOf("username")), field("b", hints = listOf("password"), focused = true)), "a", "b")
        check(read(field("a", hints = listOf("newUsername")), field("b", hints = listOf("newPassword"))), "a", null, new = "b")
        check(read(field("a", hints = listOf("2faAppOTPCode"))), null, null, code = "a")
        assertNull(read(field("a", hints = listOf("smsOTPCode"))))
        assertNull(read(field("a", hints = listOf("creditCardSecurityCode"), inputType = hidden)))
        assertNull(read(field("a", hints = listOf("notApplicable"), inputType = hidden)))
    }

    @Test
    fun takesTheTextBeforeAPasswordAsUserName() {
        check(read(field("x"), field("a"), field("b", inputType = hidden)), "a", "b")
        check(read(field("a", names = listOf("search_box")), field("b", inputType = hidden)), null, "b")
        check(read(field("a", names = listOf("loginEmail")), field("x"), field("b", inputType = hidden)), "a", "b")
    }

    @Test
    fun readsWebForms() {
        val form = read(
            page(
                "example.com",
                input("a", "type" to "email", "name" to "email"),
                input("b", "type" to "password", focused = true),
                input("c", "type" to "text", "autocomplete" to "one-time-code"),
            ),
        )
        check(form, "a", "b", code = "c")
        assertEquals("example.com", form?.webDomain)
        assertEquals("https", form?.webScheme)
        check(read(page("example.com", input("a", "autocomplete" to "section-x username"), input("b", "type" to "password", "autocomplete" to "current-password"), input("c", "type" to "password", "autocomplete" to "new-password"))), "a", "b", new = "c")
        check(read(page("example.com", input("a", "type" to "password", "name" to "confirmPassword"))), null, null, new = "a")
        check(read(page("example.com", input("a", "type" to "tel", "name" to "totp"))), null, null, code = "a")
        check(read(page("example.com", input("a", "type" to "text", "autocomplete" to "off", "name" to "user"), input("b", "type" to "password", "autocomplete" to "off"))), "a", "b")
        assertNull(read(page("example.com", input("a", "autocomplete" to "cc-number"), input("b", "type" to "checkbox"))))
    }

    @Test
    fun keepsSitesOfFramesApart() {
        val outer = input("a", "type" to "password")
        fun frames(focusInFrame: Boolean) = page(
            "example.com",
            input("u", "autocomplete" to "username", focused = !focusInFrame),
            outer,
            page("ads.example.net", input("c", "type" to "password", focused = focusInFrame)),
        )
        val main = read(frames(false))
        check(main, "u", "a")
        assertEquals("example.com", main?.webDomain)
        val frame = read(frames(true))
        check(frame, null, "c")
        assertEquals("ads.example.net", frame?.webDomain)
    }

    @Test
    fun knowsAWebPageThatNamesNoSite() {
        assertEquals(true, read(page(null, input("a", "type" to "password")))?.isWeb)
        assertEquals(true, read(page("example.com", input("a", "type" to "password")))?.isWeb)
        assertEquals(false, read(field("a", inputType = hidden))?.isWeb)
    }

    @Test
    fun leavesOutWhatTheAppExcluded() {
        assertNull(read(field("a", inputType = hidden, excluded = true)))
        assertNull(read(FormNode("g", children = listOf(field("a", inputType = hidden)), excludedInside = true)))
        check(read(FormNode("g", children = listOf(field("a", inputType = hidden)), excluded = true)), null, "a")
    }

    @Test
    fun staysQuietOutsideTheLoginFields() {
        assertNull(read(field("a"), field("b")))
        assertNull(read(field("s", names = listOf("search"), focused = true), field("a", hints = listOf("username")), field("b", inputType = hidden)))
        assertNull(FormReader.read(emptyList<FormNode<String>>()))
    }

    @Test
    fun fillsTheFieldTheUserIsIn() {
        check(read(field("a", inputType = hidden), field("b", inputType = hidden, focused = true)), null, "b")
        check(read(field("p", inputType = InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_PASSWORD, focused = true)), null, "p")
    }
}
