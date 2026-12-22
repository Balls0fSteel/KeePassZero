package app.keepasszero.fill

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class TrustedBrowsersTest {
    private val json = File("src/main/res/raw/fill_trusted_browsers.json").readText()
    private val chrome = "F0:FD:6C:5B:41:0F:25:CB:25:C3:B5:33:46:C8:97:2F:AE:30:F8:EE:74:11:DF:91:04:80:AD:6B:2D:60:DB:83"
    private val chromeTest = "19:75:B2:F1:71:77:BC:89:A5:DF:F3:1F:9E:64:A6:CA:E2:81:A5:3D:C1:D1:D5:9B:1D:14:7F:E1:C8:2A:FA:00"

    @Test
    fun knowsTheBundledList() {
        val list = TrustedBrowsers.parse(json, testBuilds = false)
        assertTrue(list.contains("com.android.chrome", listOf(chrome)))
        // Play services passes on the requests of other devices.
        assertTrue(list.contains("com.google.android.gms", listOf(chrome)))
        assertFalse(list.contains("com.android.chrome", listOf(chrome.replace("F0", "F1"))))
        assertFalse(list.contains("com.android.chrome", emptyList()))
        assertFalse(list.contains("com.example.browser", listOf(chrome)))
    }

    @Test
    fun takesTestKeysOnlyOnTestBuilds() {
        assertFalse(TrustedBrowsers.parse(json, testBuilds = false).contains("com.android.chrome", listOf(chromeTest)))
        assertTrue(TrustedBrowsers.parse(json, testBuilds = true).contains("com.android.chrome", listOf(chromeTest)))
    }

    @Test
    fun writesFingerprintsAsTheListDoes() {
        assertEquals("03:90:58:C6:F2:C0:CB:49", TrustedBrowsers.fingerprint(byteArrayOf(1, 2, 3)).take(23))
    }
}
