package app.keepasszero.pages

import app.keepasszero.ffi.KdfFamily
import app.keepasszero.ffi.KdfSettings
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class KdfFormTest {
    @Test
    fun givesBackWhatItWasMadeFrom() {
        for (kdf in listOf(KdfSettings.Argon2id(64uL shl 20, 2uL, 4u), KdfSettings.Argon2d(1uL shl 20, 9uL, 1u), KdfSettings.AesKdf(60_000uL))) {
            assertEquals(kdf, KdfForm.of(kdf).settings())
        }
    }

    @Test
    fun refusesWhatAPhoneCannotDo() {
        val form = KdfForm.of(KdfSettings.Argon2id(64uL shl 20, 2uL, 4u))
        assertNull(form.copy(memoryMiB = "1025").settings())
        assertNull(form.copy(memoryMiB = "").settings())
        assertNull(form.copy(iterations = "0").settings())
        assertNull(form.copy(lanes = "65").settings())
        assertNull(form.copy(family = KdfFamily.AES_KDF, rounds = "0").settings())
    }
}
