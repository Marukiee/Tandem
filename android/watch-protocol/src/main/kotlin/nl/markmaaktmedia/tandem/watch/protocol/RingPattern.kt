package nl.markmaaktmedia.tandem.watch.protocol

/**
 * The buzz of a ringing call as a waveform that ends by itself. A repeating pattern runs until the call state changes, and a timer
 * of awake time would stand still while the watch sleeps, so the system gets the whole minute as timings and is not told to repeat.
 */
object RingPattern {
    const val RING_MS = 60_000L

    /** Pause, buzz, pause, buzz, long pause: the first five are the pattern the ring always had, after that the last four go round. */
    private val FIRST = longArrayOf(0, 600, 400, 600, 1200)
    private val AGAIN = longArrayOf(600, 400, 600, 1200)

    /** Even places are pauses and odd ones buzzes. The last part is cut so the total is exactly [totalMs]. */
    fun timings(totalMs: Long = RING_MS): LongArray {
        val out = ArrayList<Long>()
        var sum = 0L
        var i = 0
        while (sum < totalMs) {
            val part = if (i < FIRST.size) FIRST[i] else AGAIN[(i - FIRST.size) % AGAIN.size]
            val kept = minOf(part, totalMs - sum)
            // Only the very first pause may be empty: later, a part of 0 would be a pause or buzz that is not there.
            if (kept > 0 || i == 0) out += kept
            sum += kept
            i++
        }
        return out.toLongArray()
    }
}
