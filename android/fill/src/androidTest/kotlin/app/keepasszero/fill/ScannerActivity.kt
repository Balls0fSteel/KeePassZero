package app.keepasszero.fill

import androidx.compose.runtime.Composable
import app.keepasszero.fill.scan.CodeScanner
import app.keepasszero.fill.ui.SecureActivity

/** Shows the scanner as the app does. */
class ScannerActivity : SecureActivity() {
    @Composable
    override fun Page() = CodeScanner(onCodeSetup = {}, onClose = ::finish)
}
