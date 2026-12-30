package nl.markmaaktmedia.tandem.watch.protocol

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class SleepPauseTest {
    private val pause = SleepPause()
    private fun mac(playing: Boolean) = SleepPause.Player("mac", "mac:music", playing)
    private fun pc(playing: Boolean) = SleepPause.Player("pc", "pc:radio", playing)

    @Test
    fun `what plays is paused at once, and what does not is left alone`() {
        assertEquals(listOf("mac:music"), pause.begin(0, listOf(mac(true), pc(false))))
        assertTrue(pause.due(60_000, listOf(mac(false), pc(false))).isEmpty())
    }

    @Test
    fun `a pause that did not arrive is said again, not all the time`() {
        pause.begin(0, listOf(mac(true)))
        assertTrue(pause.due(5_000, listOf(mac(true))).isEmpty())
        assertEquals(listOf("mac:music"), pause.due(20_000, listOf(mac(true))))
        assertTrue(pause.due(25_000, listOf(mac(true))).isEmpty())
    }

    @Test
    fun `music that someone put on again plays on`() {
        pause.begin(0, listOf(mac(true)))
        assertTrue(pause.due(2_000, listOf(mac(false))).isEmpty())
        assertTrue(pause.due(60_000, listOf(mac(true))).isEmpty())
    }

    @Test
    fun `a player that starts later on a computer that was there is not touched`() {
        pause.begin(0, listOf(mac(false)))
        assertTrue(pause.due(60_000, listOf(mac(true))).isEmpty())
    }

    @Test
    fun `a computer that comes into reach while playing is paused too`() {
        pause.begin(0, emptyList())
        assertEquals(listOf("pc:radio"), pause.due(90_000, listOf(pc(true))))
        assertTrue(pause.due(92_000, listOf(pc(false))).isEmpty())
        assertTrue(pause.due(180_000, listOf(pc(true))).isEmpty())
    }

    @Test
    fun `a computer that drops out and comes back still playing is paused again`() {
        assertEquals(listOf("mac:music"), pause.begin(0, listOf(mac(true))))
        assertTrue(pause.due(30_000, emptyList()).isEmpty())
        assertTrue(pause.due(40_000, listOf(pc(false))).isEmpty())
        assertEquals(listOf("mac:music"), pause.due(90_000, listOf(mac(true), pc(false))))
        assertTrue(pause.due(92_000, listOf(mac(false))).isEmpty())
        assertTrue(pause.due(200_000, listOf(mac(true))).isEmpty())
    }

    @Test
    fun `it ends by itself and when they wake up`() {
        pause.begin(0, listOf(mac(true)))
        assertTrue(pause.waiting(SleepPause.FOR_MS - 1))
        assertFalse(pause.waiting(SleepPause.FOR_MS))
        assertTrue(pause.due(SleepPause.FOR_MS, listOf(mac(true))).isEmpty())
        pause.begin(0, listOf(mac(true)))
        pause.stop()
        assertTrue(pause.due(60_000, listOf(mac(true))).isEmpty())
    }
}
