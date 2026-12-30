package nl.markmaaktmedia.tandem.watch.protocol

/**
 * Pausing the players of the computers when someone falls asleep, until it worked. One command could get lost: a computer that is just out
 * of reach keeps playing all night. Said again while a player still says it plays, for a while and no longer. A player that did stop is
 * left alone from then on: when it plays again, someone who is awake started it. Pure logic, so it can be tested without a phone.
 */
class SleepPause {
    data class Player(val device: String, val id: String, val playing: Boolean)

    private var untilMs = 0L
    /** Players that still have to stop, and the computer each is on. */
    private val pending = mutableMapOf<String, String>()

    /** The computers that said what they play at the moment of falling asleep. Of another one, the first word may still be music. */
    private val heard = mutableSetOf<String>()
    private val saidAtMs = HashMap<String, Long>()

    /** The wearer fell asleep. Returns the players to pause now. */
    fun begin(nowMs: Long, players: List<Player>): List<String> {
        stop()
        untilMs = nowMs + FOR_MS
        heard += players.map { it.device }
        players.filter { it.playing }.forEach { pending[it.id] = it.device }
        return due(nowMs, players)
    }

    /** They woke up, or the night is over. */
    fun stop() {
        untilMs = 0
        pending.clear()
        heard.clear()
        saidAtMs.clear()
    }

    /** Whether it is worth looking again later. */
    fun waiting(nowMs: Long): Boolean = nowMs < untilMs

    /** What to pause (again), now that the computers say this. */
    fun due(nowMs: Long, players: List<Player>): List<String> {
        if (!waiting(nowMs)) return emptyList()
        val late = players.filter { it.device !in heard }
        heard += late.map { it.device }
        late.filter { it.playing }.forEach { pending[it.id] = it.device }
        // A computer that dropped out says nothing at all, and is exactly the one that may have missed it: its players stay on the list.
        val here = players.map { it.device }.toSet()
        val playing = players.filter { it.playing }.map { it.id }.toSet()
        pending.entries.removeAll { (id, device) -> device in here && id !in playing }
        val say = pending.keys.filter { id -> id in playing && saidAtMs[id].let { it == null || nowMs - it >= AGAIN_MS } }
        say.forEach { saidAtMs[it] = nowMs }
        return say
    }

    companion object {
        /** Long enough for a computer that was away for a moment, too short to stop the music of someone who was not asleep after all. */
        const val FOR_MS = 10 * 60_000L
        const val AGAIN_MS = 20_000L
    }
}
