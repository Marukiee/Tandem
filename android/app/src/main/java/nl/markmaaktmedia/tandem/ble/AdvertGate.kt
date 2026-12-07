package nl.markmaaktmedia.tandem.ble

/**
 * Keeps one Bluetooth advertisement in step with what the app wants, while the stack answers a start only later.
 *
 * A stop sent while the start is still on its way can miss: the stack brings the advertisement up after all, and then
 * nothing in the app holds it. On a ColorOS phone such sets kept going after Tandem itself was gone (AN-52). So a stop
 * that comes too early waits for the stack's answer and goes out then.
 *
 * Only bookkeeping: each call says what to tell the stack, and the caller does that. Not thread safe: the caller keeps
 * it on one thread or under its own lock.
 */
class AdvertGate {
    enum class Action { NONE, START, STOP }

    private enum class Phase { IDLE, STARTING, ON }

    private var phase = Phase.IDLE
    private var stopWhenStarted = false

    /** Started or on its way, and not about to be stopped. */
    val isActive: Boolean get() = phase != Phase.IDLE && !stopWhenStarted

    /** The stack has said it is up, and it is not about to be stopped. */
    val isOn: Boolean get() = phase == Phase.ON && !stopWhenStarted

    /** Waiting for the stack's answer to a start. */
    val isStarting: Boolean get() = phase == Phase.STARTING

    fun requestStart(): Action = when (phase) {
        Phase.IDLE -> {
            phase = Phase.STARTING
            Action.START
        }
        // The one on its way is wanted after all.
        Phase.STARTING -> {
            stopWhenStarted = false
            Action.NONE
        }
        Phase.ON -> Action.NONE
    }

    fun requestStop(): Action = when (phase) {
        Phase.IDLE -> Action.NONE
        Phase.STARTING -> {
            stopWhenStarted = true
            Action.NONE
        }
        Phase.ON -> {
            phase = Phase.IDLE
            Action.STOP
        }
    }

    /** The stack says it is up (or was already). */
    fun onStarted(): Action = when (phase) {
        Phase.STARTING -> if (stopWhenStarted) {
            stopWhenStarted = false
            phase = Phase.IDLE
            Action.STOP
        } else {
            phase = Phase.ON
            Action.NONE
        }
        Phase.ON -> Action.NONE
        // Up while nobody asked for it: stop it rather than leave it running.
        Phase.IDLE -> Action.STOP
    }

    /** The stack says it did not start: nothing is up, so nothing has to be stopped. */
    fun onFailed() {
        if (phase != Phase.STARTING) return
        phase = Phase.IDLE
        stopWhenStarted = false
    }
}
