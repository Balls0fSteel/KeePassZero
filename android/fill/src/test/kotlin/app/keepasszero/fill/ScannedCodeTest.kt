package app.keepasszero.fill

import app.keepasszero.fill.scan.ScannedCode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ScannedCodeTest {
    private val digits = "0123456789".repeat(16)

    @Test
    fun takesPasskeyLinks() {
        assertEquals(ScannedCode.Passkey("FIDO:/$digits"), ScannedCode.of("FIDO:/$digits"))
        assertEquals(ScannedCode.Passkey("FIDO:/$digits"), ScannedCode.of(" fido:/$digits\n"))
        assertEquals(ScannedCode.Passkey("FIDO:/" + "1".repeat(20)), ScannedCode.of("FIDO:/" + "1".repeat(20)))
        assertEquals(ScannedCode.Passkey("FIDO:/" + "1".repeat(2000)), ScannedCode.of("FIDO:/" + "1".repeat(2000)))
    }

    @Test
    fun takesSetupLinksUnchanged() {
        val link = "otpauth://totp/Example:me?secret=JBSWY3DPEHPK3PXP&issuer=Example"
        assertEquals(ScannedCode.CodeSetup(link), ScannedCode.of(link))
        assertEquals(ScannedCode.CodeSetup(link.replace("otpauth", "OTPAUTH")), ScannedCode.of(link.replace("otpauth", "OTPAUTH")))
    }

    @Test
    fun refusesEverythingElse() {
        listOf(
            "", "FIDO:/", "FIDO:/" + "1".repeat(19), "FIDO:/" + "1".repeat(2001), "FIDO:/$digits?x", "FIDO://$digits",
            "FIDO:/$digits/", "FIDO:/${digits}a", "FIDO:/" + "\u0661".repeat(30), "https://example.com/FIDO:/$digits",
            "https://example.com", "otpauth-migration://offline?data=x", "apple-otpauth://totp/x", "otpauth", "otpauth ://x",
            "otpauth://totp/a\nb", "intent:#Intent;end", "xotpauth://totp/x",
        ).forEach { assertNull(ScannedCode.of(it)) }
    }

    @Test
    fun printsNoContent() {
        assertEquals("CodeSetup", ScannedCode.of("otpauth://totp/x?secret=AAAA").toString())
        assertEquals("Passkey", ScannedCode.of("FIDO:/$digits").toString())
    }
}
