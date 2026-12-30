package nl.markmaaktmedia.tandem.calls

import nl.markmaaktmedia.tandem.engine.reachableDevices
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioManager
import android.net.Uri
import android.os.Bundle
import android.provider.ContactsContract
import android.telecom.TelecomManager
import android.telephony.SmsManager
import android.telephony.TelephonyManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import nl.markmaaktmedia.tandem.data.TandemPrefs
import nl.markmaaktmedia.tandem.engine.EngineHost
import nl.markmaaktmedia.tandem.engine.Permissions
import nl.markmaaktmedia.tandem.mirror.MirrorListener
import uniffi.tandem_core.TandemCall
import uniffi.tandem_core.TandemCallAction
import uniffi.tandem_core.TandemCallState
import uniffi.tandem_core.TandemEvent

/**
 * Shows incoming calls on your other devices and lets you answer or decline there.
 *
 * The call itself is mirrored: who is calling, what state it is in and whether the microphone is
 * muted. The sound stays on the phone, unless a computer asks for it with Universal Call
 * (see [UniversalCall], which needs Shizuku; docs/PARITY.md says why).
 */
class CallMonitor(
    private val context: Context,
    private val host: EngineHost,
    private val prefs: TandemPrefs,
    private val scope: CoroutineScope,
) {
    private val call = CallTrack()
    private var number: String? = null
    private var name: String? = null
    /** Says every minute that the call goes on, so a computer that missed the end lets its card go (see [keepAlive]). */
    private var alive: kotlinx.coroutines.Job? = null
    /** A number a computer asked this phone to call, and when: the call that starts right after is that one. */
    @Volatile private var dialed: Pair<String, Long>? = null
    /** The computer that asked for that number: a call started on a Mac is talked on that Mac (Universal Call). */
    @Volatile private var dialedBy: String? = null
    /**
     * One change of the call state at a time. Android sends a ringing call twice in a row, once without the number and once with it,
     * and handled side by side both saw a phone that was not ringing yet: two calls, two cards on the computers (seen 2026-10-27).
     */
    private val order = Mutex()
    private val audio: AudioManager get() = context.getSystemService(AudioManager::class.java)
    /** Muted from a computer, so it is undone when the call ends: left on, it would silence the microphone for everything on the phone. */
    private var mutedFromAfar = false
    /** The ringer as it was before a computer silenced it, so it is not left at 0 for every later call. */
    private val silencedRinger = SilencedRinger()
    /**
     * A call this phone makes that the other side has not answered yet. Android only says "off the hook"; with Shizuku the radio's own
     * state says when it is answered, so the card shows Calling until then and Universal Call can play the ringing tone.
     */
    private var dialingOut = false
    /** The Mac a call that just started should go to (see [dialedBy]). */
    private var takeOnStart: String? = null
    private var answerWatch: kotlinx.coroutines.Job? = null

    /** The sound of the call on a computer, when one asks for it. */
    val universal = UniversalCall(context, host, scope) { scope.launch { order.withLock { tellMute() } } }
    /** What the computers last heard, so a change is told once. */
    private var saidMuted = false

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val state = when (intent.getStringExtra(TelephonyManager.EXTRA_STATE)) {
                TelephonyManager.EXTRA_STATE_IDLE -> LineState.IDLE
                TelephonyManager.EXTRA_STATE_RINGING -> LineState.RINGING
                TelephonyManager.EXTRA_STATE_OFFHOOK -> LineState.OFFHOOK
                else -> return
            }
            val incomingNumber = intent.getStringExtra(TelephonyManager.EXTRA_INCOMING_NUMBER)
            scope.launch { order.withLock { onState(state, incomingNumber) } }
        }
    }

    /** The mute button of the phone app does not change the call state: this is how the cards on the computers keep up with it. */
    private val muteWatcher = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            scope.launch { order.withLock { tellMute() } }
        }
    }

    fun start() {
        context.registerReceiver(receiver, IntentFilter(TelephonyManager.ACTION_PHONE_STATE_CHANGED), Context.RECEIVER_EXPORTED)
        context.registerReceiver(muteWatcher, IntentFilter(AudioManager.ACTION_MICROPHONE_MUTE_CHANGED), Context.RECEIVER_NOT_EXPORTED)
    }

    fun stop() {
        runCatching { context.unregisterReceiver(receiver) }
        runCatching { context.unregisterReceiver(muteWatcher) }
        universal.stop()
    }

    private suspend fun onState(state: LineState, incomingNumber: String?) {
        // Before anything below can return: with every computer gone the microphone still has to come back.
        if (state == LineState.IDLE) {
            universal.stop(callEnded = true)
            universal.withdraw()
            dialingOut = false
            answerWatch?.cancel()
        }
        if (state == LineState.IDLE && mutedFromAfar) {
            mutedFromAfar = false
            runCatching { audio.isMicrophoneMute = false }
        }
        // Silenced for this call only: it is put back when the call ends or goes on to another state.
        if (state != call.state) putRingerBack()
        val starts = state == LineState.OFFHOOK && call.idle
        // Kept up whether or not anyone can hear of it: `send` decides about that.
        val say = call.on(state)
        val targets = host.reachableDevices().map { it.id }

        when (state) {
            LineState.RINGING -> {
                if (incomingNumber != null) {
                    number = incomingNumber
                    name = lookup(incomingNumber)
                }
                send(targets, TandemCallState.RINGING)
            }
            LineState.OFFHOOK -> {
                // Without a computer in reach there is nobody to offer the call to, and no card that waits for the answer.
                val told = targets.isNotEmpty() && mayTell()
                if (starts) {
                    // A call this phone makes brings no number with it; one a computer asked for a moment ago is that one.
                    var fromComputer: String? = null
                    dialed?.takeIf { System.currentTimeMillis() - it.second < DIALED_MS }?.let { (to, _) ->
                        number = to
                        name = lookup(to)
                        fromComputer = dialedBy
                    }
                    dialed = null
                    dialedBy = null
                    takeOnStart = fromComputer
                    dialingOut = told && nl.markmaaktmedia.tandem.hotspot.HotspotModule.get(context).shizuku.refresh() ==
                        nl.markmaaktmedia.tandem.hotspot.ShizukuState.Ready
                    if (dialingOut) watchForAnswer(call.id)
                }
                send(targets, liveState())
                if (told) offerUniversalCall()
                // Started on a Mac: the call goes to that Mac at once, ringing included. Started or answered on the phone, it stays.
                takeOnStart?.let { mac ->
                    takeOnStart = null
                    val shizukuReady = nl.markmaaktmedia.tandem.hotspot.HotspotModule.get(context).shizuku.state.value ==
                        nl.markmaaktmedia.tandem.hotspot.ShizukuState.Ready
                    if (told && shizukuReady && host.device(mac)?.platform == uniffi.tandem_core.TandemPlatform.MAC_OS) universal.start(mac)
                }
            }
            LineState.IDLE -> if (say != null) {
                send(targets, say)
                number = null
                name = null
            }
        }
        if (call.idle) {
            alive?.cancel()
            alive = null
        } else {
            if (alive == null) alive = keepAlive()
            if (number == null && name == null) fromNotification(state)
        }
    }

    /** Whether the computers hear about calls at all. */
    private suspend fun mayTell(): Boolean = prefs.callMirror.first() && Permissions.phone(context)

    /**
     * The end of a call is said once, to the computers in reach at that moment: one that missed it (a link that hiccuped, an app that
     * restarted) kept its card counting on. While the call lasts, every minute says it still goes on; a computer that hears nothing for
     * a few minutes lets the card go. Android is asked before saying so: an end this app was never told of would be told as a call that
     * never stops.
     */
    private fun keepAlive() = scope.launch {
        while (true) {
            kotlinx.coroutines.delay(KEEP_ALIVE_MS)
            order.withLock {
                if (call.idle) return@launch
                if (overByNow()) {
                    // In a coroutine of its own: the end cancels this one.
                    scope.launch { order.withLock { if (!call.idle && overByNow()) onState(LineState.IDLE, null) } }
                } else {
                    send(host.reachableDevices().map { it.id }, if (call.ringing) TandemCallState.RINGING else liveState())
                }
            }
        }
    }

    /** Whether Android says now that this phone is in no call. False when it does not say. */
    @Suppress("DEPRECATION") // The replacement is per SIM; this one is about the whole phone, as the broadcast is.
    private fun overByNow(): Boolean =
        runCatching { context.getSystemService(TelephonyManager::class.java).callState == TelephonyManager.CALL_STATE_IDLE }.getOrDefault(false)

    /**
     * Without a number, who the call is with comes from the notification of the phone app (see [MirrorListener.callTitle]), which can come a
     * moment after the call state: looked at a few times, and the card on the computers gets the name as soon as there is one.
     */
    private fun fromNotification(state: LineState) {
        val id = call.id
        scope.launch {
            for (wait in listOf(0L, 600L, 1_500L, 3_000L)) {
                kotlinx.coroutines.delay(wait)
                // In turn with the changes of the call: said after its end, the name would bring the card back.
                order.withLock {
                    if (call.id != id || call.state != state || number != null || name != null) return@launch
                    val title = MirrorListener.callTitle() ?: return@withLock
                    if (title.any(Char::isLetter)) name = title else {
                        number = title
                        name = lookup(title)
                    }
                    send(host.reachableDevices().map { it.id }, if (call.ringing) TandemCallState.RINGING else liveState())
                    return@launch
                }
            }
        }
    }

    /** A device that was out of reach during a call is told how the call is now: its card had gone, or would count on after the end. */
    fun resend(device: String) {
        scope.launch {
            order.withLock {
                when {
                    // The call ended while this device was away, or the end did not reach it: it is told now, so no card stays behind.
                    call.idle -> if (call.id.isNotEmpty()) send(listOf(device), TandemCallState.ENDED)
                    call.ringing -> send(listOf(device), TandemCallState.RINGING)
                    else -> send(listOf(device), liveState())
                }
            }
        }
    }

    /**
     * What the card shows as muted. During Universal Call the phone's microphone is off for it, which is no news: what counts is
     * whether the computer's microphone goes into the call.
     */
    private fun shownMuted(): Boolean = if (universal.computerSpeaks) universal.computerMuted else audio.isMicrophoneMute

    private suspend fun send(targets: List<String>, state: TandemCallState) {
        if (targets.isEmpty() || !mayTell()) return
        val muted = shownMuted()
        saidMuted = muted
        runCatching {
            host.engine?.sendCall(
                targets,
                TandemCall(call.id, state, call.incoming, number, name, System.currentTimeMillis().toULong(), muted),
            )
        }
    }

    /** Only during a call: outside one there is no card, and the microphone is none of its business. */
    private suspend fun tellMute() {
        if (!call.inCall || shownMuted() == saidMuted) return
        send(host.reachableDevices().map { it.id }, liveState())
    }

    /** In a call with Shizuku: the Macs within reach can be chosen on the phone too (see [UniversalCall.offer]). */
    private fun offerUniversalCall() {
        if (nl.markmaaktmedia.tandem.hotspot.HotspotModule.get(context).shizuku.state.value != nl.markmaaktmedia.tandem.hotspot.ShizukuState.Ready) return
        val macs = host.reachableDevices().filter { it.platform == uniffi.tandem_core.TandemPlatform.MAC_OS }.map { it.id to it.name }
        universal.offer(macs)
    }

    /** Off the hook: still ringing on the other side for a call this phone makes, otherwise in the call. */
    private fun liveState(): TandemCallState = if (dialingOut) TandemCallState.DIALING else TandemCallState.ACTIVE

    /** Asks the radio twice a second until the call [id] is answered, then the cards start counting. */
    private fun watchForAnswer(id: String) {
        answerWatch?.cancel()
        answerWatch = scope.launch {
            val shizuku = nl.markmaaktmedia.tandem.hotspot.HotspotModule.get(context).shizuku
            var ringing = false
            for (attempt in 0 until ANSWER_POLLS) {
                kotlinx.coroutines.delay(ANSWER_POLL_MS)
                // Still ringing (3): ask again. Answered (1), or no answer from Shizuku: count from now. Nothing known (0) is a moment
                // before the radio reports, but after three seconds it is a phone whose radio says nothing: count from now as before.
                val phase = shizuku.callPhase()
                if (phase == 3) ringing = true
                if (phase == 3 || (phase == 0 && (ringing || attempt < 6))) continue
                break
            }
            order.withLock {
                if (call.id != id || !dialingOut) return@withLock
                dialingOut = false
                send(host.reachableDevices().map { it.id }, TandemCallState.ACTIVE)
            }
        }
    }

    private fun lookup(number: String): String? = runCatching {
        val uri = Uri.withAppendedPath(ContactsContract.PhoneLookup.CONTENT_FILTER_URI, Uri.encode(number))
        context.contentResolver.query(uri, arrayOf(ContactsContract.PhoneLookup.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }
    }.getOrNull()

    /** An action pressed on the other device. */
    fun handle(event: TandemEvent.CallAction) {
        val telecom = context.getSystemService(TelecomManager::class.java)
        runCatching {
            when (val action = event.action) {
                TandemCallAction.Answer -> telecom.acceptRingingCall()
                TandemCallAction.Reject, TandemCallAction.Hangup -> @Suppress("DEPRECATION") telecom.endCall()
                TandemCallAction.Silence -> silence()
                is TandemCallAction.RejectWithMessage -> {
                    val to = number
                    @Suppress("DEPRECATION") telecom.endCall()
                    if (to != null) SmsManager.getDefault().sendTextMessage(to, null, action.message, null, null)
                }
                TandemCallAction.MuteMic -> if (event.id == call.id && call.inCall) {
                    if (universal.computerSpeaks) {
                        universal.toggleMute()
                    } else {
                        val muted = !audio.isMicrophoneMute
                        audio.isMicrophoneMute = muted
                        mutedFromAfar = muted
                        scope.launch { order.withLock { tellMute() } }
                    }
                }
                // Answered is enough: "Answer here" on a Mac asks right after the answer, which can arrive before this phone has
                // finished noting the new state. Not in a call at all (a late request), nothing starts.
                TandemCallAction.UniversalCallStart -> if (event.id == call.id && (call.answered || call.inCall) &&
                    audio.mode == AudioManager.MODE_IN_CALL
                ) {
                    universal.start(event.from)
                }
                TandemCallAction.UniversalCallStop -> universal.peerGone(event.from)
            }
        }
    }

    private companion object {
        /** How long after a computer asked for it a call that starts is the one it asked for. */
        const val DIALED_MS = 20_000L
        /** How often a call that goes on says so: the Mac lets a card go after three minutes without it. */
        const val KEEP_ALIVE_MS = 60_000L

        /** Two minutes of asking: by then the network has ended a call nobody answers. */
        const val ANSWER_POLLS = 240
        const val ANSWER_POLL_MS = 500L
    }

    private fun silence() {
        val audio = context.getSystemService(android.media.AudioManager::class.java)
        runCatching {
            val before = audio.getStreamVolume(android.media.AudioManager.STREAM_RING)
            audio.setStreamVolume(android.media.AudioManager.STREAM_RING, 0, 0)
            silencedRinger.silenced(before, audio.getStreamVolume(android.media.AudioManager.STREAM_RING))
        }
    }

    private fun putRingerBack() {
        runCatching {
            val back = silencedRinger.restore(audio.getStreamVolume(AudioManager.STREAM_RING)) ?: return
            audio.setStreamVolume(AudioManager.STREAM_RING, back, 0)
        }
    }

    /** The Mac asked to dial a number. */
    fun dial(number: String, from: String? = null) {
        if (!Permissions.phone(context)) return
        // Only a number: a code with * or # would change the line of the phone (forwarding, barring) at the word of another device.
        if (!mayDialFromAfar(number)) return
        dialed = number to System.currentTimeMillis()
        dialedBy = from
        val telecom = context.getSystemService(TelecomManager::class.java)
        runCatching { telecom.placeCall(Uri.fromParts("tel", number, null), Bundle()) }
    }
}
