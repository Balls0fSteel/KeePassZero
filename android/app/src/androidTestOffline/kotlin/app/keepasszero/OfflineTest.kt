package app.keepasszero

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.keepasszero.core.Core
import java.net.InetSocketAddress
import java.net.Socket
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** What the offline app promises (D38). These run inside the app, with its permissions. */
@RunWith(AndroidJUnit4::class)
class OfflineTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext

    @Test
    fun hasNoPermissionForTheInternet() {
        assertEquals(PackageManager.PERMISSION_DENIED, context.checkSelfPermission(Manifest.permission.INTERNET))
        val asked = context.packageManager.getPackageInfo(context.packageName, PackageManager.GET_PERMISSIONS)
        assertTrue(asked.requestedPermissions.orEmpty().none { it == Manifest.permission.INTERNET })
    }

    @Test
    fun androidRefusesAConnection() {
        val failure = assertThrows(Exception::class.java) {
            // An address for documentation: nobody is there.
            Socket().use { it.connect(InetSocketAddress("192.0.2.1", 443), 2_000) }
        }
        val reasons = generateSequence<Throwable>(failure) { it.cause }.map { it.toString() }.toList()
        assertTrue("$reasons", reasons.any { "EPERM" in it || "EACCES" in it || "SecurityException" in it })
    }

    @Test
    fun hasNoCloudServiceAndNoWayBackFromOne() {
        assertTrue(Core.clouds.isEmpty())
        assertThrows(ClassNotFoundException::class.java) { Class.forName("app.keepasszero.cloud.Clouds") }
        val answer = Intent(Intent.ACTION_VIEW, Uri.parse("${context.packageName}://dropbox")).setPackage(context.packageName)
        assertNull(context.packageManager.resolveActivity(answer, 0))
    }
}
