package app.keepasszero.pages

import androidx.compose.runtime.Composable
import app.keepasszero.AppModel
import app.keepasszero.Page
import app.keepasszero.fill.scan.CodeScanner

/**
 * The QR code scanner. It deals with another device's passkey code itself; the link of a
 * one-time code goes to [onSetupLink] and nowhere else.
 */
class ScanPage(app: AppModel, private val onSetupLink: (String) -> Unit) : Page(app) {
    @Composable
    override fun Content() = CodeScanner(
        onCodeSetup = {
            app.remove(this)
            onSetupLink(it)
        },
        onClose = { app.remove(this) },
    )
}
