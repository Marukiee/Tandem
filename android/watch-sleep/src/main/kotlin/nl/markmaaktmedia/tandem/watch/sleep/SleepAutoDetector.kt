package nl.markmaaktmedia.tandem.watch.sleep


/** Who saw them fall asleep: our own look at a wrist that lies still, or the sleep detection of the watch itself. */
enum class SleepWitness { STILL, SYSTEM }

sealed interface AutoSleepDecision {
    /** Went to sleep around [sinceMs]: whoever saw it only knows that some time after it happened. */
    data class Start(val sinceMs: Long, val by: SleepWitness) : AutoSleepDecision

    /** Awake for a while in the night. The night goes on; the next [Again] is a new fall asleep. */
    data object Awake : AutoSleepDecision

    data class Again(val by: SleepWitness) : AutoSleepDecision
    data object Stop : AutoSleepDecision
}

/**
 * Decides when a night starts and ends, and when someone falls asleep again in it, so nobody has to press a button in bed. Two witnesses:
 * the sleep detection of the watch itself, which knows sleep from more than movement (someone can turn over in their sleep, and lie awake
 * without moving), and a slow stream of wrist movement, for a watch that says nothing or says it late. Whoever sees it first counts.
 * Pure logic, so a whole night can be tested without a watch. The thresholds are a first guess until they have been checked against real
 * nights: [onWitness] hears when each of them saw it, also the one that came second.
 */
class SleepAutoDetector(
    private val onWitness: ((by: SleepWitness, atMs: Long) -> Unit)? = null,
    private val onMinute: ((startMs: Long, moved: Boolean, usable: Boolean) -> Unit)? = null,
) {
    private var recording = false

    /** Within a night: asleep, or awake for a while. */
    private var asleep = false
    private var asleepSinceMs = Long.MIN_VALUE
    /** What the watch itself last said, and since when it is so. */
    private var systemAsleep = false
    private var systemSinceMs = Long.MIN_VALUE
    private var lastInteractionMs = Long.MIN_VALUE
    /** Who has seen this sleep already, so each is heard once. */
    private val seen = mutableSetOf<SleepWitness>()
    /** The minutes since they were last awake, for the stillness rule. [minutes] is what the end of a night is judged by. */
    private val sinceAwake = ArrayDeque<Boolean>()
    private var worn = true
    private var charging = false
    private var allowed = true
    private var quietUntilMs = 0L
    private var interacted = false

    private var minuteStart = -1L
    private var minuteMoved = false
    private var minuteUsable = true

    private val motion = WristMotion()

    private val minutes = ArrayDeque<Boolean>()
    private var offWristMinutes = 0
    private var chargingMinutes = 0

    val isRecording: Boolean get() = recording

    fun setWorn(on: Boolean) {
        worn = on
    }

    fun setCharging(on: Boolean) {
        charging = on
    }

    /** Whether the time of day allows a new night to start. A night that started goes on as long as it lasts. */
    fun setAllowed(on: Boolean) {
        allowed = on
    }

    /** The screen came on. Nobody does that in their sleep for long, and a wrist on a desk does not show it by moving. */
    fun onInteraction(nowMs: Long) {
        interacted = true
        lastInteractionMs = nowMs
    }

    /**
     * The watch says they sleep, or no longer, since [changedAtMs]. It says so when it suits its battery, so the news can be old, and
     * older news can come after newer.
     */
    fun onSystem(asleepNow: Boolean, changedAtMs: Long, nowMs: Long): AutoSleepDecision? {
        if (changedAtMs < systemSinceMs) return null
        systemAsleep = asleepNow
        systemSinceMs = changedAtMs
        if (asleepNow) return systemSaysAsleep(nowMs)
        // News from before they fell asleep says nothing about now.
        return if (recording && asleep && changedAtMs > asleepSinceMs) awake() else null
    }

    /**
     * Whether what the watch said still holds. News from before the screen last came on waits until the watch was left alone for a while:
     * they may have woken up since, or have turned over and lit the screen.
     */
    private fun systemSaysAsleep(nowMs: Long): AutoSleepDecision? {
        if (!systemAsleep || !worn || charging) return null
        if (lastInteractionMs > systemSinceMs && nowMs - lastInteractionMs < LEFT_ALONE_MS) return null
        return saw(SleepWitness.SYSTEM, nowMs, maxOf(systemSinceMs, nowMs - LONGEST_AGO_MS))
    }

    private fun saw(by: SleepWitness, nowMs: Long, sinceMs: Long): AutoSleepDecision? {
        if (!recording && (!allowed || nowMs < quietUntilMs)) return null
        if (seen.add(by)) onWitness?.invoke(by, nowMs)
        if (recording) {
            if (asleep) return null
            asleep = true
            asleepSinceMs = sinceMs
            return AutoSleepDecision.Again(by)
        }
        recording = true
        asleep = true
        asleepSinceMs = sinceMs
        minutes.clear()
        return AutoSleepDecision.Start(sinceMs, by)
    }

    private fun awake(): AutoSleepDecision {
        asleep = false
        seen.clear()
        sinceAwake.clear()
        return AutoSleepDecision.Awake
    }

    private fun over() {
        recording = false
        asleep = false
        seen.clear()
        minutes.clear()
        sinceAwake.clear()
        // They are up. Only the next time the watch says they fell asleep counts.
        systemAsleep = false
    }

    /** Someone stopped the recording by hand: they know they are awake, whatever their wrist does for a while. */
    fun onStoppedByHand(nowMs: Long) {
        over()
        quietUntilMs = nowMs + AFTER_MANUAL_STOP_MS
    }

    /** Forgets everything except what the watch is doing right now: nobody is listening for a while. */
    fun reset() {
        over()
        resetAfterGap()
    }

    /** Samples in g. May come in batches, but in order. */
    fun onSample(timeMs: Long, x: Float, y: Float, z: Float): AutoSleepDecision? {
        if (minuteStart >= 0 && timeMs - minuteStart > MAX_GAP_MS) resetAfterGap()
        if (minuteStart < 0) minuteStart = timeMs
        if (motion.add(timeMs, x, y, z)) minuteMoved = true
        if (!worn || charging) minuteUsable = false
        if (timeMs - minuteStart < MINUTE_MS) return null
        val decision = closeMinute(minuteStart)
        minuteStart += MINUTE_MS
        return decision
    }

    private fun resetAfterGap() {
        // Nothing is known about the time in between, so the wrist cannot be called still for that time.
        minutes.clear()
        sinceAwake.clear()
        minuteStart = -1
        minuteMoved = false
        minuteUsable = true
        motion.clear()
    }

    private fun closeMinute(startMs: Long): AutoSleepDecision? {
        val moved = minuteMoved || interacted
        val usable = minuteUsable
        onMinute?.invoke(startMs, moved, usable)
        offWristMinutes = if (worn) 0 else offWristMinutes + 1
        chargingMinutes = if (charging) chargingMinutes + 1 else 0
        minuteMoved = false
        interacted = false
        minuteUsable = true

        val endMs = startMs + MINUTE_MS
        // A minute off the wrist or on the charger says nothing about sleep, so it breaks the run.
        if (usable) {
            sinceAwake.addLast(moved)
            while (sinceAwake.size > START_STILL_MINUTES) sinceAwake.removeFirst()
        } else {
            sinceAwake.clear()
        }

        if (recording) {
            minutes.addLast(moved)
            while (minutes.size > STOP_WINDOW_MINUTES) minutes.removeFirst()
            val up = minutes.count { it } >= STOP_MOVED_MINUTES
            if (up || offWristMinutes >= STOP_OFF_WRIST_MINUTES || chargingMinutes >= STOP_CHARGING_MINUTES) {
                over()
                return AutoSleepDecision.Stop
            }
            // Up for a few minutes, or on the watch: too short to end the night, long enough to put music on again. While the watch itself
            // says they sleep, they are only turning over.
            if (asleep && !systemAsleep && minutes.takeLast(AWAKE_WINDOW_MINUTES).count { it } >= AWAKE_MOVED_MINUTES) return awake()
        }
        systemSaysAsleep(endMs)?.let { return it }

        val still = sinceAwake.size == START_STILL_MINUTES && sinceAwake.count { it } <= START_MAX_MOVED_MINUTES
        return if (still) saw(SleepWitness.STILL, endMs, endMs - START_STILL_MINUTES * MINUTE_MS) else null
    }

    companion object {
        /** The label of the mark in the raw log that says the night began before the recording did. */
        const val STILL_SINCE = "still_since"

        private const val MINUTE_MS = 60_000L
        private const val MAX_GAP_MS = 12 * MINUTE_MS
        private const val START_STILL_MINUTES = 25
        private const val START_MAX_MOVED_MINUTES = 2
        /** Moving in this many of the last minutes is being awake, though not up yet. Turning over is one minute, or two. */
        private const val AWAKE_WINDOW_MINUTES = 6
        private const val AWAKE_MOVED_MINUTES = 4
        /** How long the watch must be left alone before news from before the last touch counts. */
        private const val LEFT_ALONE_MS = 10 * MINUTE_MS
        /** The watch can say hours later that they fell asleep; a night is not said to have begun longer ago than this. */
        private const val LONGEST_AGO_MS = 3 * 60 * MINUTE_MS
        private const val STOP_WINDOW_MINUTES = 12
        private const val STOP_MOVED_MINUTES = 8
        private const val STOP_OFF_WRIST_MINUTES = 10
        private const val STOP_CHARGING_MINUTES = 2
        private const val AFTER_MANUAL_STOP_MS = 3 * 60 * MINUTE_MS

        /** Evenings and mornings only: a long sit on a weekday afternoon is not a night. The afternoon is for [NapDetector]. */
        fun inWindow(hourOfDay: Int): Boolean = hourOfDay >= 21 || hourOfDay < 11

        /** How long until [inWindow] changes. */
        fun minutesToWindowChange(hourOfDay: Int, minute: Int): Int {
            val hours = when {
                hourOfDay >= 21 -> 24 - hourOfDay + 11
                hourOfDay < 11 -> 11 - hourOfDay
                else -> 21 - hourOfDay
            }
            return hours * 60 - minute
        }
    }
}
