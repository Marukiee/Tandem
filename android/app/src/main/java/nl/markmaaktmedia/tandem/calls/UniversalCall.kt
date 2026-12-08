package nl.markmaaktmedia.tandem.calls

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.media.AudioManager
import android.os.Binder
import android.os.IBinder
import android.os.Parcel
import android.util.Log
import androidx.core.app.NotificationCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.launch
import nl.markmaaktmedia.tandem.MainActivity
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.engine.EngineHost
import nl.markmaaktmedia.tandem.hotspot.HotspotModule
import nl.markmaaktmedia.tandem.hotspot.ShellUniversalCall
import nl.markmaaktmedia.tandem.live.LiveNotifications
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/**
 * Universal Call on the phone: the sound of a call moves to one computer. The Shizuku process reads the other person's voice and plays
 * the computer's microphone into the call (see [ShellUniversalCall]); this side carries the samples, turns the phone's own microphone
 * off and puts everything back at the end.
 *
 * No service of its own: the reading happens in the Shizuku process, so the app records nothing and needs no microphone service, which
 * Android would not even start from the background. TandemService already keeps the app running. Start and stop take turns on one
 * thread, so a stop that comes while the start still waits for Shizuku is handled after it and not lost; the samples have threads of
 * their own, so they never wait on the main thread.
 */
class UniversalCall(
    private val context: Context,
    private val host: EngineHost,
    private val scope: CoroutineScope,
    /** The mute shown on the computers changes with Universal Call; the call card is told again. */
    private val onMuteChanged: () -> Unit,
) {
    private val control = Executors.newSingleThreadExecutor { Thread(it, "tandem-universal-call") }.asCoroutineDispatcher()
    private val audio: AudioManager get() = context.getSystemService(AudioManager::class.java)
    private val shizuku get() = HotspotModule.get(context).shizuku

    /** The computer that has the call, or null. */
    @Volatile var peer: String? = null
        private set
    /** Mute pressed on the computer during Universal Call: its microphone is not played into the call. */
    @Volatile var computerMuted = false
        private set
    /** The computer's microphone goes into the call. False when the Shizuku process found no way to play into it: then it only listens. */
    @Volatile private var speaking = false
    /** Whether the voice in the call is the computer's now. Only then is Mute about the computer; listening only, it is the phone's own. */
    val computerSpeaks: Boolean get() = peer != null && speaking
    /** The phone's own microphone before Universal Call, so the end leaves it as it was. */
    private var mutedBefore = false
    /** The volume of the call on the phone before Universal Call: turned down while the computer plays it, put back after. */
    private var volumeBefore: Int? = null
    /** The Shizuku process that reads the call: if it dies (another feature's failed call starts a new one), the call comes back. */
    private var shell: IBinder? = null
    private var shellGone: IBinder.DeathRecipient? = null
    /** True while the blocks of the current Universal Call may leave; the Shizuku process may hand over one more after the end. */
    private var sending: AtomicBoolean? = null
    private var player: Thread? = null
    private val incoming = ArrayBlockingQueue<ByteArray>(PLAY_QUEUE)
    /** The computers offered on the phone during the current call, so going back to the phone offers them again. */
    @Volatile private var offered: List<Pair<String, String>> = emptyList()

    init {
        instance = this
    }

    /** [to] asked for the call. Another computer that had it loses it. */
    fun start(to: String) {
        scope.launch(control) { begin(to) }
    }

    /** Back to the phone; [reason] goes to the computer when it ended early ("shizuku" or "audio"). [callEnded]: the call itself is over. */
    fun stop(reason: String? = null, callEnded: Boolean = false) {
        scope.launch(control) { end(reason, callEnded) }
    }

    /**
     * During a call, a notification on the phone with a button per computer: the phone's own call screen cannot get an entry for
     * Tandem in its list of speakers (Android keeps that for the system and real Bluetooth devices), so this is how the call moves
     * from the phone. [computers] are id and name; only computers that can take the call (Macs, for now).
     */
    fun offer(computers: List<Pair<String, String>>) {
        offered = computers
        if (peer == null) showOffer()
    }

    /** The call is over: nothing to offer. */
    fun withdraw() {
        offered = emptyList()
        runCatching { context.getSystemService(NotificationManager::class.java).cancel(OFFER_ID) }
    }

    private fun showOffer() {
        val computers = offered.take(MAX_OFFERED)
        val manager = context.getSystemService(NotificationManager::class.java)
        if (computers.isEmpty()) return runCatching { manager.cancel(OFFER_ID) }.let { }
        LiveNotifications.ensureChannels(context)
        val builder = NotificationCompat.Builder(context, LiveNotifications.CHANNEL_ACTIVE)
            .setSmallIcon(R.drawable.ic_stat_tandem)
            .setContentTitle(context.getString(R.string.universal_call_title))
            .setContentText(context.getString(R.string.universal_call_offer))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(NotificationCompat.CATEGORY_STATUS)
        computers.forEachIndexed { index, (id, name) ->
            val take = PendingIntent.getBroadcast(
                context, OFFER_ID + index,
                Intent(context, ActionReceiver::class.java).setAction(ACTION_TAKE).putExtra(EXTRA_PEER, id),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            builder.addAction(0, context.getString(R.string.universal_call_to, name), take)
        }
        runCatching { manager.notify(OFFER_ID, builder.build()) }
    }

    /** [id] went away or stopped playing the call: its Universal Call ends, someone else's does not. */
    fun peerGone(id: String) {
        scope.launch(control) { if (peer == id) end(null, callEnded = false) }
    }

    /** A block of [from]'s microphone. Only the computer that has the call is heard, and not while it is muted. */
    fun play(from: String, pcm: ByteArray) {
        if (peer != from || computerMuted || !speaking) return
        // A late network brings a bunch at once: the oldest go, so the voice does not fall further and further behind.
        while (!incoming.offer(pcm)) incoming.poll()
    }

    /** The Mute button of the card, during Universal Call: it is the computer's microphone that goes quiet, the phone's is already off. */
    fun toggleMute() {
        computerMuted = !computerMuted
        if (computerMuted) incoming.clear()
        onMuteChanged()
    }

    private suspend fun begin(to: String) {
        if (peer == to) return
        if (peer != null) end(null, callEnded = false)
        val engine = host.engine ?: return
        // Each block leaves as a datagram the moment the Shizuku process hands it over (on a binder thread), like the other sound of
        // Tandem: nothing waits for an answer, a lost block is a short gap. Sent as messages, each waited for the one before and the
        // delay grew.
        val live = AtomicBoolean(false)
        val seq = AtomicInteger()
        val limit = runCatching { engine.audioPayloadLimit(to).toInt() / 2 * 2 }.getOrDefault(0)
        val callback = object : Binder() {
            override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
                if (code != ShellUniversalCall.TX_PCM) return super.onTransact(code, data, reply, flags)
                val pcm = data.createByteArray()
                if (pcm != null && pcm.isNotEmpty() && live.get()) {
                    for (part in pieces(pcm, limit)) {
                        runCatching { engine.sendAudio(to, VOICE_STREAM.toUByte(), seq.getAndIncrement().toUInt(), part) }
                    }
                }
                return true
            }
        }
        val started = runCatching { shizuku.universalCallStart(RATE, callback) }.getOrNull()
        if (started?.ok != true) {
            val reason = if (started?.message == ShellUniversalCall.NO_AUDIO) REASON_AUDIO else REASON_SHIZUKU
            Log.w(TAG, "Universal Call did not start: ${started?.message}")
            runCatching { engine.sendCallAudioStop(to, VOICE_STREAM.toUByte(), reason) }
            return
        }
        Log.i(TAG, "Universal Call with $to: ${started.message}")
        peer = to
        computerMuted = false
        incoming.clear()
        speaking = !started.message.contains(ShellUniversalCall.CANNOT_PLAY)
        mutedBefore = audio.isMicrophoneMute
        // Only the computer's voice goes into the call. Done by the app, the same way as the Mute button of the card. When nothing can
        // be played into the call the phone's microphone stays on: muted, nobody would hear anything (seen on an Oppo, 2026-12-08).
        if (speaking) runCatching { audio.isMicrophoneMute = true }
        turnDown()
        runCatching { engine.sendCallAudioStart(to, VOICE_STREAM.toUByte(), RATE.toUInt()) }
        if (!speaking) runCatching { engine.sendCallAudioStop(to, MIC_STREAM.toUByte(), REASON_LISTEN) }
        sending = live
        live.set(true)
        player = Thread({ playLoop() }, "tandem-universal-call-play").apply { isDaemon = true; start() }
        shizuku.shellBinder()?.let { binder ->
            val recipient = IBinder.DeathRecipient { peerGone(to) }
            if (runCatching { binder.linkToDeath(recipient, 0) }.isSuccess) {
                shell = binder
                shellGone = recipient
            }
        }
        running = this
        runCatching { context.getSystemService(NotificationManager::class.java).cancel(OFFER_ID) }
        showNotification(to)
        onMuteChanged()
    }

    private suspend fun end(reason: String?, callEnded: Boolean) {
        val to = peer ?: return
        peer = null
        running = null
        shellGone?.let { recipient -> runCatching { shell?.unlinkToDeath(recipient, 0) } }
        shell = null
        shellGone = null
        player?.interrupt()
        player = null
        incoming.clear()
        sending?.set(false)
        sending = null
        runCatching { shizuku.universalCallStop() }
        if (speaking) runCatching { audio.isMicrophoneMute = micMutedAfter(callEnded, mutedBefore) }
        speaking = false
        turnBack()
        computerMuted = false
        context.getSystemService(NotificationManager::class.java).cancel(NOTIFICATION_ID)
        // Back on the phone during the call: the computers are offered again.
        if (!callEnded) showOffer()
        host.engine?.let { engine -> runCatching { engine.sendCallAudioStop(to, VOICE_STREAM.toUByte(), reason) } }
        onMuteChanged()
        Log.i(TAG, "Universal Call with $to ended")
    }

    /**
     * Android keeps playing the call on the phone too, and nothing lets an app take it away from there. The lowest volume is the
     * nearest thing; the person hears the call on the computer.
     */
    private fun turnDown() {
        val audio = audio
        volumeBefore = runCatching { audio.getStreamVolume(AudioManager.STREAM_VOICE_CALL) }.getOrNull()
        runCatching { audio.setStreamVolume(AudioManager.STREAM_VOICE_CALL, audio.getStreamMinVolume(AudioManager.STREAM_VOICE_CALL), 0) }
            .onFailure { Log.i(TAG, "the call volume stays: ${it.message}") }
    }

    private fun turnBack() {
        val before = volumeBefore ?: return
        volumeBefore = null
        runCatching { audio.setStreamVolume(AudioManager.STREAM_VOICE_CALL, before, 0) }
    }

    private fun playLoop() {
        while (!Thread.currentThread().isInterrupted) {
            val pcm = try {
                incoming.take()
            } catch (_: InterruptedException) {
                return
            }
            // Waits in the Shizuku process until the call has room, which keeps this at the pace of the call.
            shizuku.universalCallPlay(pcm)
        }
    }

    /** On the phone too: who has the call, and a button to take it back without the computer. */
    private fun showNotification(to: String) {
        LiveNotifications.ensureChannels(context)
        val name = host.device(to)?.name ?: context.getString(R.string.feature_device_fallback)
        val open = PendingIntent.getActivity(context, NOTIFICATION_ID, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val back = PendingIntent.getBroadcast(
            context, NOTIFICATION_ID, Intent(context, ActionReceiver::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(context, LiveNotifications.CHANNEL_ACTIVE)
            .setSmallIcon(R.drawable.ic_stat_tandem)
            .setContentTitle(context.getString(R.string.universal_call_title))
            .setContentText(context.getString(R.string.universal_call_active, name))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setContentIntent(open)
            .addAction(0, context.getString(R.string.universal_call_back), back)
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification) }
    }

    /** The buttons of the notifications: "Back to phone", and "On <computer>" during a call. */
    class ActionReceiver : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            when (intent.action) {
                ACTION_STOP -> running?.stop()
                ACTION_TAKE -> intent.getStringExtra(EXTRA_PEER)?.let { instance?.start(it) }
            }
        }
    }

    companion object {
        private const val TAG = "UniversalCall"
        /** `UNIVERSAL_CALL_VOICE_STREAM` and `UNIVERSAL_CALL_MIC_STREAM` in proto.rs. */
        const val VOICE_STREAM = 20
        const val MIC_STREAM = 21
        /** What the Shizuku process reads at and the computer sends at: plenty for a voice, and what a phone call carries anyway. */
        private const val RATE = 16_000
        /**
         * At most 80 ms of the computer's voice waiting: a queue that may grow becomes delay in the call after the first hiccup of the
         * network, and stays that.
         */
        private const val PLAY_QUEUE = 4
        const val REASON_SHIZUKU = "shizuku"
        const val REASON_AUDIO = "audio"
        /** On the microphone stream: the phone plays the call on the computer but cannot take the computer's microphone into it. */
        const val REASON_LISTEN = "listen"
        private const val NOTIFICATION_ID = 0x5543
        private const val OFFER_ID = 0x5544
        /** A notification has room for three buttons; two computers is already more than most people have. */
        private const val MAX_OFFERED = 3
        private const val ACTION_STOP = "nl.markmaaktmedia.tandem.UNIVERSAL_CALL_STOP"
        private const val ACTION_TAKE = "nl.markmaaktmedia.tandem.UNIVERSAL_CALL_TAKE"
        private const val EXTRA_PEER = "peer"

        /** The one that runs, for the button on the notification. */
        @Volatile private var running: UniversalCall? = null
        /** The one of the app, for the buttons of the offer and the datagrams of the computer's microphone. */
        @Volatile private var instance: UniversalCall? = null

        /** A datagram on [MIC_STREAM] from [from], straight from the network (see RemoteAudioPlayer). */
        fun heard(from: String, pcm: ByteArray) {
            instance?.play(from, pcm)
        }

        /** [pcm] in parts that each fit one datagram ([limit] bytes; nothing known is one part). */
        private fun pieces(pcm: ByteArray, limit: Int): List<ByteArray> =
            if (limit <= 0 || pcm.size <= limit) listOf(pcm)
            else (pcm.indices step limit).map { pcm.copyOfRange(it, minOf(it + limit, pcm.size)) }

        /**
         * The phone's microphone after Universal Call. Back to the phone during the call: as it was before. The call over: on, whatever
         * it was, because this runs after CallMonitor has already put a mute from afar back, and a microphone left off silences it
         * for every app on the phone.
         */
        internal fun micMutedAfter(callEnded: Boolean, mutedBefore: Boolean): Boolean = !callEnded && mutedBefore
    }
}
