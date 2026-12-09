package dev.farloop.android

import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.google.zxing.qrcode.decoder.ErrorCorrectionLevel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * Feeds [QrReader.read], the function every camera frame goes through, with pictures of a
 * pairing code as a camera would deliver them: grey bytes, the code somewhere in a larger
 * frame.
 */
class QrReaderTest {
    // The shape of a real pairing code: the keys are 64 hex digits each.
    private val code = "farloop:pair?v=1&k=" + "3f".repeat(32) + "&s=" + "a9".repeat(32) +
        "&r=wss%3A%2F%2Frelay.farloop.dev%2Fv1&n=Sam%27s%20MacBook&h=1"

    /** A frame of [width] by [height] with the code drawn [side] pixels wide at ([left], [top]). */
    private fun frame(width: Int, height: Int, side: Int, left: Int, top: Int, dark: Int = 20, light: Int = 235, background: Int = 150): ByteArray {
        val hints = mapOf(EncodeHintType.ERROR_CORRECTION to ErrorCorrectionLevel.M, EncodeHintType.MARGIN to 4)
        val matrix = QRCodeWriter().encode(code, BarcodeFormat.QR_CODE, side, side, hints)
        val grey = ByteArray(width * height) { background.toByte() }
        for (y in 0 until side) {
            for (x in 0 until side) {
                grey[(top + y) * width + left + x] = (if (matrix.get(x, y)) dark else light).toByte()
            }
        }
        return grey
    }

    @Test
    fun readsAPairingCodeFromACameraFrame() {
        assertEquals(code, QrReader.read(frame(1280, 720, side = 420, left = 430, top = 150), 1280, 720))
    }

    @Test
    fun readsACodeThatIsSmallInTheFrame() {
        assertEquals(code, QrReader.read(frame(1280, 720, side = 260, left = 80, top = 400), 1280, 720))
    }

    @Test
    fun readsACodeDrawnLightOnDark() {
        // As a terminal with a dark background draws it.
        assertEquals(code, QrReader.read(frame(1280, 720, side = 420, left = 430, top = 150, dark = 235, light = 20, background = 10), 1280, 720))
    }

    @Test
    fun readsACodeInLowContrast() {
        assertEquals(code, QrReader.read(frame(1280, 720, side = 420, left = 430, top = 150, dark = 90, light = 170, background = 120), 1280, 720))
    }

    @Test
    fun findsNothingInAFrameWithoutACode() {
        val grey = ByteArray(640 * 480) { index -> ((index % 640) / 3).toByte() }
        assertNull(QrReader.read(grey, 640, 480))
    }

    @Test
    fun refusesAFrameThatIsShorterThanItsSize() {
        assertNull(QrReader.read(ByteArray(100), 640, 480))
    }
}
