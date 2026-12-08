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
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import nl.markmaaktmedia.tandem.MainActivity
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.engine.EngineHost
import nl.markmaaktmedia.tandem.hotspot.HotspotModule
import nl.markmaaktmedia.tandem.hotspot.ShellUniversalCall
import nl.markmaaktmedia.tandem.live.LiveNotifications
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.Executors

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
    /** The phone's own microphone before Universal Call, so the end leaves it as it was. */
    private var mutedBefore = false
    /** The Shizuku process that reads the call: if it dies (another feature's failed call starts a new one), the call comes back. */
    private var shell: IBinder? = null
    private var shellGone: IBinder.DeathRecipient? = null
    private var sender: Job? = null
    private var outgoing: Channel<ByteArray>? = null
    private var player: Thread? = null
    private val incoming = ArrayBlockingQueue<ByteArray>(PLAY_QUEUE)

    /** [to] asked for the call. Another computer that had it loses it. */
    fun start(to: String) {
        scope.launch(control) { begin(to) }
    }

    /** Back to the phone; [reason] goes to the computer when it ended early ("shizuku" or "audio"). [callEnded]: the call itself is over. */
    fun stop(reason: String? = null, callEnded: Boolean = false) {
        scope.launch(control) { end(reason, callEnded) }
    }

    /** [id] went away or stopped playing the call: its Universal Call ends, someone else's does not. */
    fun peerGone(id: String) {
        scope.launch(control) { if (peer == id) end(null, callEnded = false) }
    }

    /** A block of [from]'s microphone. Only the computer that has the call is heard, and not while it is muted. */
    fun play(from: String, pcm: ByteArray) {
        if (peer != from || computerMuted) return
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
        // Filled by the Shizuku process on a binder thread; sent in order by one coroutine, so a slow network never holds the reading.
        val out = Channel<ByteArray>(OUT_QUEUE, BufferOverflow.DROP_OLDEST)
        val callback = object : Binder() {
            override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
                if (code != ShellUniversalCall.TX_PCM) return super.onTransact(code, data, reply, flags)
                data.createByteArray()?.takeIf { it.isNotEmpty() }?.let { out.trySend(it) }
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
        mutedBefore = audio.isMicrophoneMute
        // Only the computer's voice goes into the call. Done by the app, the same way as the Mute button of the card.
        runCatching { audio.isMicrophoneMute = true }
        runCatching { engine.sendCallAudioStart(to, VOICE_STREAM.toUByte(), RATE.toUInt()) }
        outgoing = out
        sender = scope.launch(Dispatchers.IO) {
            var seq = 0u
            for (pcm in out) runCatching { engine.sendCallAudioData(to, VOICE_STREAM.toUByte(), seq++, pcm) }
        }
        player = Thread({ playLoop() }, "tandem-universal-call-play").apply { isDaemon = true; start() }
        shizuku.shellBinder()?.let { binder ->
            val recipient = IBinder.DeathRecipient { peerGone(to) }
            if (runCatching { binder.linkToDeath(recipient, 0) }.isSuccess) {
                shell = binder
                shellGone = recipient
            }
        }
        running = this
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
        outgoing?.close()
        outgoing = null
        sender?.cancel()
        sender = null
        runCatching { shizuku.universalCallStop() }
        runCatching { audio.isMicrophoneMute = micMutedAfter(callEnded, mutedBefore) }
        computerMuted = false
        context.getSystemService(NotificationManager::class.java).cancel(NOTIFICATION_ID)
        host.engine?.let { engine -> runCatching { engine.sendCallAudioStop(to, VOICE_STREAM.toUByte(), reason) } }
        onMuteChanged()
        Log.i(TAG, "Universal Call with $to ended")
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
            context, NOTIFICATION_ID, Intent(context, StopReceiver::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE,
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

    /** "Back to phone" on the notification. */
    class StopReceiver : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == ACTION_STOP) running?.stop()
        }
    }

    companion object {
        private const val TAG = "UniversalCall"
        /** `UNIVERSAL_CALL_VOICE_STREAM` and `UNIVERSAL_CALL_MIC_STREAM` in proto.rs. */
        const val VOICE_STREAM = 20
        const val MIC_STREAM = 21
        /** What the Shizuku process reads at and the computer sends at: plenty for a voice, and what a phone call carries anyway. */
        private const val RATE = 16_000
        /** About a second of 20 ms blocks each way. */
        private const val OUT_QUEUE = 50
        private const val PLAY_QUEUE = 50
        const val REASON_SHIZUKU = "shizuku"
        const val REASON_AUDIO = "audio"
        private const val NOTIFICATION_ID = 0x5543
        private const val ACTION_STOP = "nl.markmaaktmedia.tandem.UNIVERSAL_CALL_STOP"

        /** The one that runs, for the button on the notification. */
        @Volatile private var running: UniversalCall? = null

        /**
         * The phone's microphone after Universal Call. Back to the phone during the call: as it was before. The call over: on, whatever
         * it was, because this runs after CallMonitor has already put a mute from afar back, and a microphone left off silences it
         * for every app on the phone.
         */
        internal fun micMutedAfter(callEnded: Boolean, mutedBefore: Boolean): Boolean = !callEnded && mutedBefore
    }
}
