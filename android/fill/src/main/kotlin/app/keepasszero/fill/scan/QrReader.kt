package app.keepasszero.fill.scan

import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.LuminanceSource
import com.google.zxing.MultiFormatReader
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.GlobalHistogramBinarizer
import com.google.zxing.common.HybridBinarizer

/** Finds a QR code in a grey picture, in any rotation, also light on dark. One thread. */
internal class QrReader {
    private val reader = MultiFormatReader().apply {
        setHints(
            mapOf(
                DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE),
                DecodeHintType.TRY_HARDER to true,
                DecodeHintType.ALSO_INVERTED to true,
            ),
        )
    }

    /** [luminance] has one byte for each pixel, [rowStride] bytes for each row. */
    fun read(luminance: ByteArray, rowStride: Int, width: Int, height: Int): String? {
        val source = PlanarYUVLuminanceSource(luminance, rowStride, height, 0, 0, width, height, false)
        // The first copes with uneven light, the second with blur and noise.
        return read(source) { HybridBinarizer(it) } ?: read(source) { GlobalHistogramBinarizer(it) }
    }

    private fun read(source: LuminanceSource, binarizer: (LuminanceSource) -> com.google.zxing.Binarizer): String? =
        try {
            reader.decodeWithState(BinaryBitmap(binarizer(source))).text
        } catch (_: ReaderException) {
            null
        } finally {
            reader.reset()
        }
}
