package nl.markmaaktmedia.tandem.airplay

import java.util.ArrayDeque
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

/**
 * Sound waiting for the speaker. The core's thread only pushes, so it never waits for the speaker: when the queue is full the
 * oldest sound goes, because late sound is worth less than keeping up.
 */
class AirPlayQueue(private val maxBytes: Int = DEFAULT_MAX_BYTES) {
    class Taken(val bytes: ByteArray, val generation: Int)

    private class Entry(val bytes: ByteArray, val generation: Int)

    private val lock = ReentrantLock()
    private val ready = lock.newCondition()
    private val entries = ArrayDeque<Entry>()
    private var queued = 0
    private var closed = false

    /** Goes up with every [flush], so the one that plays can tell that what it holds is from before. */
    @Volatile var generation = 0
        private set

    val size: Int get() = lock.withLock { queued }

    fun push(pcm: ByteArray) {
        // Whole frames only (two channels of 16 bits): a part of one would swap left and right from there on.
        var whole = pcm.size - pcm.size % FRAME_BYTES
        if (whole <= 0) return
        val bytes = if (whole > maxBytes) {
            whole = maxBytes - maxBytes % FRAME_BYTES
            pcm.copyOfRange(pcm.size - whole, pcm.size)
        } else if (whole < pcm.size) pcm.copyOf(whole) else pcm
        lock.withLock {
            if (closed) return
            entries.addLast(Entry(bytes, generation))
            queued += bytes.size
            while (queued > maxBytes && entries.size > 1) queued -= entries.removeFirst().bytes.size
            ready.signal()
        }
    }

    /** The oldest sound, or null after [timeoutMs] without any and when the queue is closed. */
    fun take(timeoutMs: Long): Taken? = lock.withLock {
        var left = TimeUnit.MILLISECONDS.toNanos(timeoutMs)
        while (entries.isEmpty()) {
            if (closed || left <= 0) return null
            left = ready.awaitNanos(left)
        }
        val entry = entries.removeFirst()
        queued -= entry.bytes.size
        Taken(entry.bytes, entry.generation)
    }

    /** Drops what waits, for a pause or a jump. */
    fun flush() = lock.withLock {
        entries.clear()
        queued = 0
        generation++
    }

    fun close() = lock.withLock {
        closed = true
        entries.clear()
        queued = 0
        ready.signalAll()
    }

    companion object {
        const val FRAME_BYTES = 4
        /** About a second at 44100 Hz, 16 bit stereo. */
        const val DEFAULT_MAX_BYTES = 44100 * FRAME_BYTES
    }
}
