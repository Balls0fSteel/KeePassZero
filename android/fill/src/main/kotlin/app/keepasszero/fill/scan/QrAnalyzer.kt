package app.keepasszero.fill.scan

import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy

/** Reads the camera's frames and reports each QR code's text, on the analysis thread. */
internal class QrAnalyzer(private val onText: (String) -> Unit) : ImageAnalysis.Analyzer {
    private val reader = QrReader()
    private var luminance = ByteArray(0)

    override fun analyze(image: ImageProxy) {
        val text = image.use {
            val plane = it.planes[0]
            val buffer = plane.buffer.apply { rewind() }
            // The last row may be shorter than the stride: the array still has it whole.
            val size = plane.rowStride * it.height
            if (luminance.size != size) luminance = ByteArray(size)
            buffer.get(luminance, 0, minOf(buffer.remaining(), size))
            reader.read(luminance, plane.rowStride, it.width, it.height)
        }
        if (text != null) onText(text)
    }
}
