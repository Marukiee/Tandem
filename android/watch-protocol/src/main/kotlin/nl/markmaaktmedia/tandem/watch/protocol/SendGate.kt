package nl.markmaaktmedia.tandem.watch.protocol

import kotlin.math.abs
import kotlin.reflect.KClass

/**
 * What the phone sends to the watch only when the watch would learn something from it. Every message that arrives hands the watch's
 * processor a job, and a watch that sleeps most of the day pays for each of them: the phone's battery changing a tenth of a degree,
 * a computer's round trip time moving, or an app posting the same text again are no news on a wrist.
 *
 * It remembers what the watch will have once the queue is empty, so it lives as long as one link: the watch asks for everything after
 * each connect, and [reset] makes that ask start from nothing.
 *
 * A watch that says when its screen is off (see [screen]) gets what is only worth seeing for when someone looks held back until the
 * screen goes on, and then only the newest of each. A watch that never says gets everything as before.
 */
class SendGate {
    private class Seen(val message: Message, val atMs: Long)

    /** The last of each kind of state that went to the queue. */
    private val state = HashMap<KClass<out Message>, Seen>()

    /** The notifications the watch has, by key, as they were last sent. */
    private val posted = HashMap<String, Seen>()

    /** Null until the watch says, so an older watch is never held back. */
    var watchScreen: Boolean? = null
        private set

    private var heldTargets: Message.PointerTargets? = null
    private var heldBatteries: Message.DeviceBatteries? = null
    private var heldPlayers: Message.MediaPlayers? = null

    /** The covers by player, oldest first. */
    private val heldArt = LinkedHashMap<String, Message.MediaArt>()

    /** The quiet notifications by key, in the order they came. */
    private val heldNotes = LinkedHashMap<String, Message.Notification>()

    /** The time of the last message, which [screen] has no clock for; a little late only makes a player look changed and go. */
    private var lastMs = 0L

    /**
     * The watch says its screen went [on] or off. Going on gives back what was held, to send now and in this order; the pointer
     * targets come first because the mouse page is what someone opens first, and the covers go after the players they belong to.
     */
    fun screen(on: Boolean): List<Message> {
        watchScreen = on
        if (!on) return emptyList()
        val held = listOfNotNull(heldTargets, heldBatteries, heldPlayers) + heldArt.values + heldNotes.values
        heldTargets = null
        heldBatteries = null
        heldPlayers = null
        heldArt.clear()
        heldNotes.clear()
        // Through admit like any other, so what the watch already has is dropped here.
        return held.filter { admit(it, lastMs) }
    }

    /** True when [message] is worth sending, and then counts as what the watch will have. */
    fun admit(message: Message, nowMs: Long): Boolean {
        lastMs = nowMs
        return !(watchScreen == false && hold(message)) && admitNow(message, nowMs)
    }

    /** Keeps [message] for the screen when it is only worth seeing then; false when it has to go at once. */
    private fun hold(message: Message): Boolean {
        when (message) {
            is Message.PointerTargets -> heldTargets = message
            is Message.DeviceBatteries -> heldBatteries = message
            is Message.MediaPlayers -> heldPlayers = message
            is Message.MediaArt -> {
                heldArt[message.playerId] = message
                if (heldArt.size > MAX_HELD_ART) heldArt.remove(heldArt.keys.first())
            }
            is Message.Notification -> {
                val key = message.notification.key
                // A loud one goes now, and an older quiet one of the same key must not come after it.
                if (!message.notification.silent) {
                    heldNotes.remove(key)
                    return false
                }
                heldNotes[key] = message
                if (heldNotes.size > MAX_HELD_NOTES) heldNotes.remove(heldNotes.keys.first())
            }
            // What waited never reached the watch, so there is nothing to remove there. Unless the watch has an older one of that key
            // (it buzzed first and was quietly changed since): that one has to go from the wrist, so the removal is sent.
            is Message.NotificationRemoved -> return heldNotes.remove(message.key) != null && !posted.containsKey(message.key)
            else -> return false
        }
        return true
    }

    private fun admitNow(message: Message, nowMs: Long): Boolean = when (message) {
        is Message.Notification -> admitNotification(message, nowMs)
        // A removal of something the watch never got (a timer, a service, an app that is left out) is no news either.
        is Message.NotificationRemoved -> posted.remove(message.key) != null
        is Message.MediaPlayers -> admitState(message, nowMs) { before, now, elapsed ->
            PlayerRules.unchanged((before as Message.MediaPlayers).players, now.players, elapsed)
        }
        is Message.DeviceBatteries, is Message.PointerTargets, is Message.StepGoal, is Message.HeartAllDay,
        is Message.SmartWakeAlarm, is Message.Ringing,
        -> admitState(message, nowMs) { before, now, _ -> before == now }
        else -> true
    }

    /** The queue let go of [message] before it left, so the watch does not have it and the same one has to go again. */
    fun dropped(message: Message) {
        if (message is Message.Notification) posted.remove(message.notification.key) else state.remove(message::class)
    }

    /** A new link: the watch knows nothing and asks for everything. */
    fun reset() {
        state.clear()
        posted.clear()
        watchScreen = null
        lastMs = 0
        heldTargets = null
        heldBatteries = null
        heldPlayers = null
        heldArt.clear()
        heldNotes.clear()
    }

    private fun <T : Message> admitState(message: T, nowMs: Long, same: (Message, T, Long) -> Boolean): Boolean {
        val before = state[message::class]
        if (before != null && same(before.message, message, nowMs - before.atMs)) return false
        state[message::class] = Seen(message, nowMs)
        return true
    }

    private fun admitNotification(message: Message.Notification, nowMs: Long): Boolean {
        val now = message.notification
        val before = (posted[now.key]?.message as? Message.Notification)?.notification
        if (before != null && sameForWatch(before, now)) return false
        // What is compared next time is the last one that went out, so a progress bar that creeps up still shows every few steps.
        posted[now.key] = Seen(message, nowMs)
        return true
    }

    private fun sameForWatch(before: NotificationMsg, now: NotificationMsg): Boolean =
        before.copy(ts = 0, silent = false, progress = null) == now.copy(ts = 0, silent = false, progress = null) &&
            // One that did not buzz may be the first to; the other way round it only repeats.
            !(before.silent && !now.silent) &&
            // Posted again later with the same words is a new message, and the time on its card should say so.
            abs(now.ts - before.ts) < REPOST_MS &&
            sameProgress(before.progress, now.progress)

    private fun sameProgress(before: Int?, now: Int?): Boolean = when {
        before == null || now == null -> before == now
        // The end of a download is the one step that is never skipped.
        else -> abs(now - before) < PROGRESS_STEP && (now < 100 || before == 100)
    }

    private companion object {
        const val REPOST_MS = 2 * 60_000L
        const val PROGRESS_STEP = 10
        const val MAX_HELD_ART = 3
        const val MAX_HELD_NOTES = 20
    }
}
