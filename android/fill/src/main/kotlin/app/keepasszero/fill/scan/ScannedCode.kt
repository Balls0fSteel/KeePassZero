package app.keepasszero.fill.scan

/** What a QR code read by the scanner is for. */
sealed interface ScannedCode {
    /**
     * "Use a phone or tablet" on another device (FIDO cross-device sign-in): Google Play
     * services takes the link and talks to the other device.
     */
    data class Passkey(val link: String) : ScannedCode {
        override fun toString() = "Passkey"
    }

    /** A one-time-code setup link. It holds the secret. */
    data class CodeSetup(val link: String) : ScannedCode {
        override fun toString() = "CodeSetup"
    }

    companion object {
        private const val PASSKEY = "FIDO:/"
        private const val CODE_SETUP = "otpauth:"

        /**
         * Null for any other content. Only the two exact forms get through: a code is
         * untrusted input, and a link from it must not reach another app.
         */
        fun of(content: String): ScannedCode? {
            val text = content.trim()
            if (text.startsWith(PASSKEY, ignoreCase = true)) {
                val digits = text.substring(PASSKEY.length)
                if (digits.length !in 20..2000 || digits.any { it !in '0'..'9' }) return null
                return Passkey(PASSKEY + digits)
            }
            if (text.startsWith(CODE_SETUP, ignoreCase = true) &&
                text.none { it.isWhitespace() || it.isISOControl() }
            ) {
                return CodeSetup(text)
            }
            return null
        }
    }
}
