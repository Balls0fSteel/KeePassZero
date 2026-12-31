package app.vaultbadger.fill

import androidx.compose.runtime.Composable
import app.vaultbadger.fill.scan.CodeScanner
import app.vaultbadger.fill.ui.SecureActivity

/** Shows the scanner as the app does. */
class ScannerActivity : SecureActivity() {
    @Composable
    override fun Page() = CodeScanner(onCodeSetup = {}, onClose = ::finish)
}
