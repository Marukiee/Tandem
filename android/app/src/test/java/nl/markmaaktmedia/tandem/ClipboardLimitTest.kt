package nl.markmaaktmedia.tandem

import nl.markmaaktmedia.tandem.engine.fitForClipboard
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ClipboardLimitTest {
    @Test
    fun aTextAtTheLimitOrShorterStaysAsItIs() {
        assertEquals("", fitForClipboard("", 10))
        assertEquals("hello", fitForClipboard("hello", 10))
        assertEquals("0123456789", fitForClipboard("0123456789", 10))
    }

    @Test
    fun aLongerTextIsCutAtTheLimit() {
        assertEquals("0123456789", fitForClipboard("0123456789abc", 10))
    }

    @Test
    fun aCutNeverSplitsASurrogatePair() {
        // The emoji is two chars, and the limit falls between them.
        val text = "123456789" + "😀" + "tail"
        val cut = fitForClipboard(text, 10)
        assertEquals("123456789", cut)
        assertTrue(cut.none { it.isSurrogate() })
    }

    @Test
    fun aPairThatFitsEntirelyIsKept() {
        val text = "12345678" + "😀" + "tail"
        assertEquals("12345678😀", fitForClipboard(text, 10))
    }
}
