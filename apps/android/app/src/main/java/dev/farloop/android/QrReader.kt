package dev.farloop.android

import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader

/**
 * Reads a QR code out of a grey picture. Decoding runs inside the app (ZXing), so the
 * scanner needs no Play services and no network.
 *
 * [read] is the one function the camera feeds, and the one the test feeds.
 */
internal object QrReader {
    private val hints = mapOf(
        DecodeHintType.TRY_HARDER to true,
        DecodeHintType.CHARACTER_SET to "UTF-8",
    )

    /**
     * The text of the QR code in a picture of [width] by [height] grey bytes, row after
     * row, or null when it shows none. A code drawn light on dark, as a terminal with a
     * dark background draws one, is read too.
     */
    fun read(grey: ByteArray, width: Int, height: Int): String? {
        if (width <= 0 || height <= 0 || grey.size < width * height) return null
        val picture = PlanarYUVLuminanceSource(grey, width, height, 0, 0, width, height, false)
        return decode(BinaryBitmap(HybridBinarizer(picture))) ?: decode(BinaryBitmap(HybridBinarizer(picture.invert())))
    }

    private fun decode(picture: BinaryBitmap): String? = try {
        QRCodeReader().decode(picture, hints).text
    } catch (_: Exception) {
        // No code in this picture, or one too damaged to read. The next frame may do better.
        null
    }
}

/** Hands each camera frame's grey plane to [QrReader] and reports what it reads. */
internal class QrAnalyzer(private val onText: (String) -> Unit) : ImageAnalysis.Analyzer {
    private var grey = ByteArray(0)

    override fun analyze(image: ImageProxy) {
        image.use {
            // The first plane of a camera frame is its brightness, one byte a pixel.
            val plane = image.planes.firstOrNull() ?: return
            val width = image.width
            val height = image.height
            if (grey.size != width * height) grey = ByteArray(width * height)
            val buffer = plane.buffer
            // A row can be longer in memory than the picture is wide.
            for (row in 0 until height) {
                val start = row * plane.rowStride
                if (start >= buffer.limit()) break
                buffer.position(start)
                buffer.get(grey, row * width, minOf(width, buffer.remaining()))
            }
            QrReader.read(grey, width, height)?.let(onText)
        }
    }
}
