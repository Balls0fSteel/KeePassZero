package app.keepasszero.fill

import app.keepasszero.fill.scan.QrReader
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import kotlin.math.cos
import kotlin.math.sin
import kotlin.random.Random

/** Codes as a camera sees them: turned, small, blurred, dark, from the side. */
class QrReaderTest {
    /** As long as a real cross-device code, and synthetic. */
    private val passkey = "FIDO:/" + "13086400838107303667332719012595115747821895775708".repeat(4).take(167)
    private val setup = "otpauth://totp/Example:me?secret=JBSWY3DPEHPK3PXP&issuer=Example"

    private class Picture(val width: Int, val height: Int, val stride: Int = width) {
        val data = ByteArray(stride * height) { WHITE.toByte() }
        fun at(x: Int, y: Int) = if (x in 0 until width && y in 0 until height) data[y * stride + x].toInt() and 0xFF else WHITE
        fun set(x: Int, y: Int, value: Int) {
            data[y * stride + x] = value.coerceIn(0, 255).toByte()
        }
    }

    private fun code(text: String, size: Int = 480): Picture {
        val matrix = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, size, size, mapOf(EncodeHintType.MARGIN to 4))
        return Picture(matrix.width, matrix.height).also { picture ->
            for (y in 0 until matrix.height) for (x in 0 until matrix.width) picture.set(x, y, if (matrix[x, y]) BLACK else WHITE)
        }
    }

    /** Puts [source] in a camera frame; [map] says where in the source a frame point (from the middle) is. */
    private fun frame(source: Picture, stride: Int = 1280, map: (Double, Double) -> Pair<Double, Double>): Picture {
        val frame = Picture(1280, 960, stride)
        for (y in 0 until frame.height) for (x in 0 until frame.width) {
            val (u, v) = map(x - 640.0, y - 480.0)
            frame.set(x, y, source.at((u + source.width / 2.0).toInt(), (v + source.height / 2.0).toInt()))
        }
        return frame
    }

    private fun turned(source: Picture, degrees: Int, stride: Int = 1280) = frame(source, stride) { x, y ->
        val a = Math.toRadians(degrees.toDouble())
        x * cos(a) + y * sin(a) to -x * sin(a) + y * cos(a)
    }

    private fun change(source: Picture, value: (Int, Int) -> Int) = Picture(source.width, source.height).also {
        for (y in 0 until source.height) for (x in 0 until source.width) it.set(x, y, value(x, y))
    }

    private fun blurred(source: Picture, radius: Int) = change(source) { x, y ->
        var sum = 0
        for (dy in -radius..radius) for (dx in -radius..radius) sum += source.at(x + dx, y + dy)
        sum / ((2 * radius + 1) * (2 * radius + 1))
    }

    private fun read(picture: Picture) = QrReader().read(picture.data, picture.stride, picture.width, picture.height)

    @Test
    fun readsEveryRotation() {
        for (text in listOf(passkey, setup)) {
            for (degrees in listOf(0, 17, 45, 90, 135, 180, 270, 333)) {
                assertEquals("$degrees degrees", text, read(turned(code(text), degrees)))
            }
        }
    }

    @Test
    fun readsLightOnDark() {
        val code = code(passkey)
        val inverted = change(code) { x, y -> 255 - code.at(x, y) }
        assertEquals(passkey, read(inverted))
        assertEquals(passkey, read(turned(inverted, 90)))
    }

    @Test
    fun readsBlurAndNoise() {
        assertEquals(passkey, read(blurred(turned(code(passkey), 5), 3)))
        val noise = Random(1)
        val picture = turned(code(passkey), 10)
        assertEquals(passkey, read(change(picture) { x, y -> picture.at(x, y) + noise.nextInt(-40, 40) }))
    }

    @Test
    fun readsUnevenLightAndLowContrast() {
        val picture = turned(code(passkey), 0)
        assertEquals(passkey, read(change(picture) { x, y -> 60 + picture.at(x, y) * (300 + x) / 2600 }))
    }

    @Test
    fun readsFromTheSide() {
        // The far edge is a fifth smaller than the near one.
        assertEquals(passkey, read(frame(code(passkey)) { x, y -> (x / (1 + y / 2400)).let { it to y / (1 + y / 2400) } }))
    }

    @Test
    fun readsRowsWithPadding() {
        assertEquals(passkey, read(turned(code(passkey), 0, stride = 1344)))
    }

    @Test
    fun findsNothingInOtherPictures() {
        val noise = Random(2)
        assertNull(read(Picture(640, 480)))
        assertNull(read(change(Picture(640, 480)) { _, _ -> noise.nextInt(256) }))
    }

    private companion object {
        const val WHITE = 230
        const val BLACK = 25
    }
}
