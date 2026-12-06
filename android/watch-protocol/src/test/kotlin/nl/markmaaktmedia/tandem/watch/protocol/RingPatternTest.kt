package nl.markmaaktmedia.tandem.watch.protocol

import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class RingPatternTest {
    @Test
    fun `the buzz lasts a minute in all`() {
        assertEquals(60_000L, RingPattern.timings().sum())
        assertEquals(1_000L, RingPattern.timings(1_000).sum())
    }

    @Test
    fun `it starts as the old repeating pattern did`() {
        assertContentEquals(longArrayOf(0, 600, 400, 600, 1200), RingPattern.timings().copyOfRange(0, 5))
    }

    @Test
    fun `buzzes stay on odd places and pauses on even ones`() {
        val timings = RingPattern.timings()
        // The last part is cut to make a minute, so it may be shorter.
        for (i in 1 until timings.size - 1 step 2) assertEquals(600L, timings[i], "buzz at $i")
        for (i in 2 until timings.size - 1 step 2) assertTrue(timings[i] == 400L || timings[i] == 1200L, "pause at $i")
    }

    @Test
    fun `no part is empty except the first pause`() {
        val timings = RingPattern.timings()
        assertTrue(timings.drop(1).all { it > 0 })
    }
}
