package app.vaultbadger.fill

import org.junit.Assume.assumeTrue
import android.app.Activity
import android.content.Intent
import android.os.Build
import androidx.camera.core.ImageProxy
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import androidx.test.uiautomator.By
import app.vaultbadger.fill.scan.HandoffProblem
import app.vaultbadger.fill.scan.PasskeyHandoff
import app.vaultbadger.fill.scan.QrAnalyzer
import app.vaultbadger.fill.scan.ScannedCode
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.lang.reflect.Proxy
import java.nio.ByteBuffer

class ScannerTest {
    private val phone = Phone()

    /** A complete synthetic code, whose key and secret belong to nobody. */
    private val link = "FIDO:/0659158565283447069884143770661585681880191588041561461380449075288743021988291277" +
        "98449832230545102530656565418391633980065260774405513311630816184107778109321447142660"

    @Before
    fun setUp() = phone.setUp()

    @After
    fun tearDown() = phone.tearDown()

    /** One camera frame, as direct memory with padded rows and a short last one. */
    private fun frame(text: String, close: () -> Unit): ImageProxy {
        val (width, height, stride) = Triple(1280, 960, 1344)
        val code = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 700, 700)
        val pixels = ByteBuffer.allocateDirect(stride * (height - 1) + width)
        for (i in 0 until pixels.capacity()) {
            val (x, y) = (i % stride) - 290 to (i / stride) - 130
            pixels.put(if (x in 0 until 700 && y in 0 until 700 && code[x, y]) 20 else 220.toByte())
        }
        val plane = fake(ImageProxy.PlaneProxy::class.java) {
            when (it) {
                "getBuffer" -> pixels
                "getRowStride" -> stride
                "getPixelStride" -> 1
                else -> error(it)
            }
        }
        return fake(ImageProxy::class.java) {
            when (it) {
                "getPlanes" -> arrayOf(plane)
                "getWidth" -> width
                "getHeight" -> height
                "close" -> close()
                else -> error(it)
            }
        }
    }

    private fun <T> fake(type: Class<T>, answer: (String) -> Any?): T =
        type.cast(Proxy.newProxyInstance(type.classLoader, arrayOf(type)) { _, method, _ -> answer(method.name) })!!

    @Test
    fun readsCameraFramesAndClosesThem() {
        // The stand-in frame cannot be made where ImageProxy's newer types are missing.
        assumeTrue(Build.VERSION.SDK_INT >= 33)
        val read = ArrayList<String>()
        var closed = 0
        val analyzer = QrAnalyzer { read.add(it) }
        analyzer.analyze(frame(link) { closed++ })
        analyzer.analyze(frame("https://example.com") { closed++ })
        assertEquals(listOf(link, "https://example.com"), read)
        assertEquals(2, closed)
        assertTrue(ScannedCode.of(read[0]) is ScannedCode.Passkey)
        assertNull(ScannedCode.of(read[1]))
    }

    @Test
    @SdkSuppress(minSdkVersion = 34)
    fun handsTheCodeToPlayServices() {
        phone.shell("svc bluetooth enable")
        val deadline = System.currentTimeMillis() + Phone.WAIT
        while (PasskeyHandoff.problem(phone.context) != null && System.currentTimeMillis() < deadline) Thread.sleep(200)
        assertNull(PasskeyHandoff.problem(phone.context))
        val scanner = openScanner()
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            assertTrue(PasskeyHandoff.open(scanner, ScannedCode.of(link) as ScannedCode.Passkey))
        }
        val found = generateSequence { phone.shell("dumpsys activity activities") }.take(50).any {
            Thread.sleep(200)
            it.lines().any { line -> "ResumedActivity" in line && "com.google.android.gms" in line && "ybrid" in line }
        }
        assertTrue(found)
    }

    @Test
    @SdkSuppress(minSdkVersion = 34)
    fun knowsWhenPasskeysAreNotTurnedOn() {
        val before = FillStatus.passkeysOn(phone.context)
        // Android 14 may not say; nothing must stand in the way then.
        if (Build.VERSION.SDK_INT > 34 || before != null) assertEquals(true, before)
        assertTrue(FillStatus.autofillOn(phone.context))
        phone.shell("settings put secure credential_service_primary com.example/.None")
        phone.shell("settings put secure credential_service com.example/.None")
        Thread.sleep(500)
        val on = FillStatus.passkeysOn(phone.context)
        if (Build.VERSION.SDK_INT == 34 && on == null) {
            assertNull(PasskeyHandoff.problem(phone.context).takeIf { it == HandoffProblem.PROVIDER_OFF })
        } else {
            assertEquals(false, on)
            assertEquals(HandoffProblem.PROVIDER_OFF, PasskeyHandoff.problem(phone.context))
        }
        val scanner = openScanner()
        InstrumentationRegistry.getInstrumentation().runOnMainSync { assertTrue(FillStatus.openPasskeySettings(scanner)) }
        phone.find(By.pkg("com.android.settings"))
    }

    @Test
    fun showsTheCamera() {
        phone.shell("pm grant ${phone.context.packageName} android.permission.CAMERA")
        openScanner()
        phone.see("Point the camera at a passkey or one-time code QR code.")
        phone.find(By.desc("Camera picture"))
        phone.tap(By.desc("Close"))
    }

    /** Not by the instrumentation, which waits for a page that stops drawing. */
    private fun openScanner(): Activity {
        phone.shell("pm grant ${phone.context.packageName} android.permission.CAMERA")
        phone.context.startActivity(
            Intent(phone.context, ScannerActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK),
        )
        phone.see("Scan QR code")
        lateinit var page: Activity
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            page = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED).single()
        }
        return page
    }
}
