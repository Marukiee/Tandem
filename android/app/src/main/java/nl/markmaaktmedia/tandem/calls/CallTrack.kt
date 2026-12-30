package nl.markmaaktmedia.tandem.calls

import uniffi.tandem_core.TandemCallState

/** What Android says the phone app is doing, as in `TelephonyManager.EXTRA_STATE`. */
internal enum class LineState { IDLE, RINGING, OFFHOOK }

/**
 * Which call this phone is in, by the states Android says. Knows nothing about computers on purpose: a call that ended while none was in
 * reach used to be skipped along with the telling, so the phone went on saying that it was in that call to every computer that came back
 * (seen 2026-12-28).
 */
internal class CallTrack(private val newId: () -> String = { System.currentTimeMillis().toString() }) {
    /** The call going on, or the last one there was. Empty before the first. */
    var id = ""
        private set
    var incoming = false
        private set
    var answered = false
        private set
    var state = LineState.IDLE
        private set

    val idle: Boolean get() = state == LineState.IDLE
    val ringing: Boolean get() = state == LineState.RINGING
    val inCall: Boolean get() = state == LineState.OFFHOOK

    /** Android says [next]. Returns what the computers should hear, or null when it changes nothing for them. */
    fun on(next: LineState): TandemCallState? {
        val before = state
        state = next
        return when (next) {
            LineState.RINGING -> {
                if (before != LineState.RINGING) begin(incoming = true)
                TandemCallState.RINGING
            }
            LineState.OFFHOOK -> {
                if (before == LineState.IDLE) begin(incoming = false)
                answered = true
                TandemCallState.ACTIVE
            }
            LineState.IDLE -> when {
                before == LineState.IDLE -> null
                incoming && !answered -> TandemCallState.MISSED
                else -> TandemCallState.ENDED
            }
        }
    }

    private fun begin(incoming: Boolean) {
        id = newId()
        this.incoming = incoming
        answered = false
    }
}
