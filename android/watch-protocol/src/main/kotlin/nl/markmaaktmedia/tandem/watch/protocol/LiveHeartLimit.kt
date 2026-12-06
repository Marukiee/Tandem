package nl.markmaaktmedia.tandem.watch.protocol

/**
 * How long the watch measures the heart rate now for a phone or computer that keeps asking. The light of the sensor and a wake-up for
 * every value make this the most expensive thing the watch does, so it must not run all day for a window that nobody looks at any more
 * (a page that stayed open behind other windows asks every half minute for as long as it lives). A person who watches the number gets
 * [MAX_RUN_MS] of it at a time, and then the watch rests before it starts again.
 *
 * Times are from a clock that only goes up. [stopped] is for a request that says off or stays away: what comes after that is a new run.
 */
class LiveHeartLimit(private val maxRunMs: Long = MAX_RUN_MS, private val restMs: Long = REST_MS) {
    private var runSince: Long? = null
    private var restUntil = 0L

    /** A request to measure, at [nowMs]: true when the watch should measure, or go on measuring. */
    fun ask(nowMs: Long): Boolean {
        if (nowMs < restUntil) return false
        val since = runSince ?: nowMs.also { runSince = it }
        if (nowMs - since < maxRunMs) return true
        runSince = null
        restUntil = nowMs + restMs
        return false
    }

    /** Nobody asks any more, or someone said so: whoever asks next starts a run of its own. */
    fun stopped() {
        runSince = null
    }

    companion object {
        const val MAX_RUN_MS = 15 * 60_000L
        const val REST_MS = 30 * 60_000L
    }
}

/**
 * What the phone knows of the rest of the watch's heart rate. The watch measures for [LiveHeartLimit.MAX_RUN_MS] and then rests, but
 * a window that never stops asking keeps sending its ask, and each one wakes the watch for nothing. A stop that comes right after an
 * ask is the watch stopping by itself, so it rests; a stop long after the last ask is the phone's own, and starts nothing.
 */
class LiveHeartAsks(private val restMs: Long = LiveHeartLimit.REST_MS) {
    private var lastAskMs: Long? = null
    private var restUntil = 0L

    /** The phone sent a request to measure at [nowMs]. */
    fun asked(nowMs: Long) {
        lastAskMs = nowMs
    }

    /** The watch said it stopped, at [nowMs]. */
    fun stopped(nowMs: Long) {
        val last = lastAskMs ?: return
        // Asks come every half minute and the watch stops by itself 75 s after the last, so a stop this close to one is its limit.
        if (nowMs - last < SELF_STOP_MS) restUntil = nowMs + restMs
    }

    /** The phone told the watch to stop: the stop that follows is an answer to that and not the watch's limit. */
    fun askedOff() {
        lastAskMs = null
    }

    /** False while the watch rests: an ask now would only wake it. */
    fun mayAsk(nowMs: Long): Boolean = nowMs >= restUntil

    /** The link went down: the watch starts from nothing. */
    fun reset() {
        lastAskMs = null
        restUntil = 0L
    }

    private companion object {
        const val SELF_STOP_MS = 60_000L
    }
}
