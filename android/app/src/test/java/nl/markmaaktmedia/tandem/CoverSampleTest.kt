package nl.markmaaktmedia.tandem

import nl.markmaaktmedia.tandem.media.coverBytesOk
import nl.markmaaktmedia.tandem.media.coverSample
import org.junit.Assert.assertEquals
import org.junit.Test

class CoverSampleTest {
    @Test
    fun aSmallPictureIsNotSampled() {
        assertEquals(1, coverSample(300, 300))
        assertEquals(1, coverSample(1024, 1024))
    }

    @Test
    fun aBigPictureIsSampledDownBelowTheLimitOnBothSides() {
        assertEquals(2, coverSample(1025, 100))
        assertEquals(4, coverSample(4000, 4000))
        assertEquals(4, coverSample(100, 4096))
        assertEquals(32, coverSample(20_000, 20_000))
    }

    @Test
    fun theLongSideDecides() {
        assertEquals(8, coverSample(8000, 200))
    }

    @Test
    fun aPictureWithoutASizeIsRefused() {
        assertEquals(0, coverSample(0, 100))
        assertEquals(0, coverSample(100, -1))
    }

    @Test
    fun aHugeFileIsRefusedBeforeItIsRead() {
        assertEquals(true, coverBytesOk(512 * 1024))
        assertEquals(false, coverBytesOk(512 * 1024 + 1))
        assertEquals(false, coverBytesOk(0))
    }
}
