package app.vaultbadger.fill.autofill

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import app.vaultbadger.fill.R
import app.vaultbadger.fill.ui.Message
import app.vaultbadger.fill.ui.PageFrame
import app.vaultbadger.fill.ui.SecureActivity

/** Says where a suggestion in the keyboard comes from, after a long press on it. */
internal class AboutFillActivity : SecureActivity() {
    @Composable
    override fun Page() {
        val name = stringResource(R.string.fill_app_name)
        PageFrame(name, ::close) {
            Message(stringResource(R.string.fill_about_title), stringResource(R.string.fill_about_text, name), it)
        }
    }
}
