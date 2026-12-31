package app.vaultbadger

import androidx.test.uiautomator.By
import app.vaultbadger.fill.Chrome
import app.vaultbadger.fill.ChromeFilling
import app.vaultbadger.fill.FillStatus
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test

/** The line about Chrome's own switch, against the Chrome on the device. */
class ChromeTest {
    private val phone = Phone()
    private lateinit var before: String

    @Before
    fun fresh() {
        phone.reset()
        before = phone.shell("settings get secure autofill_service").trim()
    }

    @After
    fun tidy() {
        phone.shell(if (before == "null") "settings delete secure autofill_service" else "settings put secure autofill_service $before")
        phone.shell("am force-stop ${Chrome.STABLE.packageName}")
        phone.reset()
    }

    /** Chrome 135 was the first to answer. */
    private fun chromeAnswers(): ChromeFilling {
        val version = runCatching { phone.context.packageManager.getPackageInfo(Chrome.STABLE.packageName, 0).versionName }.getOrNull()
        assumeTrue("needs Chrome 135 or later", (version?.substringBefore('.')?.toIntOrNull() ?: 0) >= 135)
        return runBlocking { FillStatus.chromeFilling(phone.context) }.getValue(Chrome.STABLE)
    }

    /** Asked as the app, which has no permission for it beyond seeing Chrome. */
    @Test
    fun chromeTellsOurAppHowItsSwitchStands() {
        val state = chromeAnswers()
        assertNotEquals(ChromeFilling.UNSAID, state)
        assertNotEquals(ChromeFilling.ABSENT, state)
    }

    @Test
    fun theLineFollowsOurServiceAndOpensChrome() = with(phone) {
        val state = chromeAnswers()
        shell("settings delete secure autofill_service")
        start()
        press(R.string.settings)
        scrollTo(By.text(text(R.string.autofill_passwords)))
        // Both editions can be installed. Point to the exact name in the Android chooser.
        val appName = text(R.string.app_name)
        find(By.text("Off. Tap to choose $appName in the phone settings."))
        assertTrue(!has(By.text(text(R.string.chrome_filling)), 2_000))

        shell("settings put secure autofill_service ${context.packageName}/app.keepasszero.fill.autofill.LoginFillService")
        // The page looks again when it comes back to the front.
        home()
        start()
        press(R.string.settings)
        scrollTo(By.text(text(R.string.chrome_filling)))
        find(By.text(text(if (state == ChromeFilling.ON) R.string.service_on else R.string.chrome_off)))
        tap(R.string.chrome_filling)
        assertTrue(has(By.pkg(Chrome.STABLE.packageName).depth(0), Phone.LONG))
    }
}
