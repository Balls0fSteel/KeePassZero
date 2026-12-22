package app.keepasszero.fill.autofill

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import app.keepasszero.fill.R
import app.keepasszero.fill.ui.Message
import app.keepasszero.fill.ui.PageFrame
import app.keepasszero.fill.ui.SecureActivity

/** Says where a suggestion in the keyboard comes from, after a long press on it. */
internal class AboutFillActivity : SecureActivity() {
    @Composable
    override fun Page() {
        PageFrame(stringResource(R.string.fill_app_name), ::close) {
            Message(stringResource(R.string.fill_about_title), stringResource(R.string.fill_about_text), it)
        }
    }
}
