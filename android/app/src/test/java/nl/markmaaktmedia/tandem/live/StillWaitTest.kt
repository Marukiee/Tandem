package nl.markmaaktmedia.tandem.live

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class StillWaitTest {
    /** Samples every 200 ms, as the accelerometer gives them at its normal rate, until the wait says something. */
    private fun run(wait: StillWait, from: Long, sample: (Long) -> FloatArray): Pair<Boolean, Long> {
        var at = from
        while (true) {
            val (x, y, z) = sample(at).let { Triple(it[0], it[1], it[2]) }
            wait.add(at, x, y, z)?.let { return it to at - from }
            at += 200
        }
    }

    @Test
    fun aPhoneThatAlreadyLiesStillIsToldAfterThreeSeconds() {
        // Significant motion fires late, so the phone may be down already when the accelerometer starts.
        val (still, after) = run(StillWait(0), 0) { at -> floatArrayOf(0.01f * (at % 3), 0.02f, 9.81f) }
        assertTrue(still)
        assertEquals(StillWait.STILL_MS, after)
    }

    @Test
    fun itWaitsUntilTheMovingIsOver() {
        // Carried for five seconds, then put down on its side.
        val (still, after) = run(StillWait(0), 0) { at ->
            if (at < 5_000) floatArrayOf(3f * ((at / 200) % 2), 1f, 9f) else floatArrayOf(9.8f, 0.1f, 0.3f)
        }
        assertTrue(still)
        assertEquals(5_000 + StillWait.STILL_MS, after)
    }

    @Test
    fun aPhoneHeldInTheHandIsNotStill() {
        // A hand tilts it a few degrees back and forth every second or so.
        val (still, after) = run(StillWait(0), 0) { at -> floatArrayOf(if ((at / 1_000) % 2 == 0L) 0f else 0.6f, 4f, 8.9f) }
        assertFalse(still)
        assertEquals(StillWait.LONGEST_MS, after)
    }

    @Test
    fun nothingIsSaidBeforeItIsSure() {
        val wait = StillWait(1_000)
        assertNull(wait.add(1_000, 0f, 0f, 9.8f))
        assertNull(wait.add(3_900, 0f, 0f, 9.8f))
        assertEquals(true, wait.add(4_000, 0f, 0f, 9.8f))
    }

    @Test
    fun atMostOnceAMinute() {
        assertEquals(10_000L, StillWait.nextTell(Long.MIN_VALUE / 2, 10_000))
        assertEquals(70_000L, StillWait.nextTell(10_000, 30_000))
        assertEquals(90_000L, StillWait.nextTell(10_000, 90_000))
    }
}
