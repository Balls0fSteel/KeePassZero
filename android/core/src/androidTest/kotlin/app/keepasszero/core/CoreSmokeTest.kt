package app.keepasszero.core

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.keepasszero.ffi.Credentials
import app.keepasszero.ffi.SaveOptions
import app.keepasszero.ffi.SearchOptions
import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The Rust library loads on a device and opens, saves and checks a database. */
@RunWith(AndroidJUnit4::class)
class CoreSmokeTest {
    private fun fixture(name: String) =
        InstrumentationRegistry.getInstrumentation().context.assets.open(name).use { it.readBytes() }

    private fun password(text: String) =
        Credentials(password = text.toByteArray(), keyFile = null)

    @Test
    fun opensSavesAndVerifies() {
        val vault = Vault.open(fixture("k40_aeskdf10_aes_pw.kdbx"), password("demopass"), null)
        assertTrue(vault.entries("", SearchOptions()).isNotEmpty())
        val saved = vault.save(SaveOptions(allowUpgrade = false, renewKdfSeed = true), null)
        vault.verifySaved(saved, null)
        assertEquals(vault.entries("", SearchOptions()), Vault.open(saved, password("demopass"), null).entries("", SearchOptions()))
        vault.lock()
        assertThrows(VaultException.Locked::class.java) { vault.groups() }
    }

    @Test
    fun refusesAWrongPassword() {
        assertThrows(VaultException.WrongKey::class.java) {
            Vault.open(fixture("k40_aeskdf10_aes_pw.kdbx"), password("wrong"), null)
        }
    }
}
