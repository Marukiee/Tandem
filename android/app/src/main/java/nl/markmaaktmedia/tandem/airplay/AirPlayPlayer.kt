package nl.markmaaktmedia.tandem.airplay

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioTrack
import android.net.wifi.WifiManager
import android.os.Build
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import java.util.concurrent.Executors
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.engine.ActionReceiver
import nl.markmaaktmedia.tandem.engine.Channels
import uniffi.tandem_core.TandemAirPlaySink

/**
 * Plays what an iPhone, iPad or Mac sends to this phone as an AirPlay speaker.
 *
 * Every call comes from a thread of the core and must not wait: [audio] only puts the sound in a queue, a writer thread feeds the
 * [AudioTrack], and the rest (opening the speaker, the locks, the notification) happens on one worker thread, in the order the calls came.
 * Like the player of other devices' sound it relies on the foreground service of Tandem for being allowed to play in the background.
 */
class AirPlayPlayer(
    private val context: Context,
    /** Asks the core to end a session: the person pressed Stop, or another app took the speaker. */
    private val stopSession: (ULong) -> Unit,
    /** What plays now, for the settings page. Called from the worker thread. */
    private val onPlaying: (AirPlaySessionState.Playing?) -> Unit,
) : TandemAirPlaySink {

    private inner class Play(val session: ULong) {
        val queue = AirPlayQueue()
        @Volatile var closed = false
        @Volatile var track: AudioTrack? = null
        var thread: Thread? = null
        var focus: AudioFocusRequest? = null
    }

    private val lock = Any()
    private val state = AirPlaySessionState()
    /** The one that plays. Written under [lock], read by [audio] without it. */
    @Volatile private var play: Play? = null

    private val worker = Executors.newSingleThreadExecutor { Thread(it, "tandem-airplay").apply { isDaemon = true } }
    private val audioManager = context.getSystemService(AudioManager::class.java)
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null

    // ---- From the core ---------------------------------------------------------

    override fun started(session: ULong, sender: String) {
        val next = Play(session)
        val (old, playing) = synchronized(lock) {
            val playing = state.started(session, sender)
            val old = play
            play = next
            old to playing
        }
        post {
            old?.let(::close)
            open(next)
            publish(playing)
        }
    }

    override fun audio(session: ULong, seq: UInt, pcm: ByteArray) {
        val p = play
        if (p != null && p.session == session) p.queue.push(pcm)
    }

    override fun flushed(session: ULong) {
        val p = play
        if (p != null && p.session == session) p.queue.flush()
    }

    override fun track(session: ULong, title: String, artist: String, album: String) {
        val playing = synchronized(lock) { state.track(session, title, artist) } ?: return
        post { if (synchronized(lock) { state.isCurrent(session) }) publish(playing) }
    }

    override fun ended(session: ULong) {
        end(session)
    }

    // ---- What the person does ----------------------------------------------------

    /** Ends [session] on this side at once, without waiting for the core to say so. */
    fun end(session: ULong) {
        val old = synchronized(lock) {
            if (!state.ended(session)) return
            play.also { play = null }
        }
        post {
            old?.let(::close)
            publish(null)
        }
    }

    /** Ends whatever plays and lets the worker go. The core is stopped by the caller. */
    fun shutdown() {
        val old = synchronized(lock) {
            state.clear()
            play.also { play = null }
        }
        worker.execute {
            runCatching { old?.let(::close) }
            runCatching { publish(null) }
        }
        worker.shutdown()
    }

    // ---- On the worker --------------------------------------------------------------

    private fun post(block: () -> Unit) {
        runCatching {
            worker.execute {
                try { block() } catch (e: Exception) { Log.w(TAG, "airplay step failed", e) }
            }
        }
    }

    private fun open(p: Play) {
        if (p.closed || play !== p) return
        val minimum = AudioTrack.getMinBufferSize(RATE, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT)
        val track = try {
            AudioTrack.Builder()
                .setAudioAttributes(attributes)
                .setAudioFormat(
                    AudioFormat.Builder().setEncoding(AudioFormat.ENCODING_PCM_16BIT).setSampleRate(RATE).setChannelMask(AudioFormat.CHANNEL_OUT_STEREO).build(),
                )
                .setBufferSizeInBytes(maxOf(minimum, RATE * AirPlayQueue.FRAME_BYTES * BUFFER_MS / 1000))
                .setTransferMode(AudioTrack.MODE_STREAM)
                .build()
        } catch (e: Exception) {
            Log.w(TAG, "could not open the speaker", e)
            // Nothing can play: end it, so the sender does not go on talking to a phone that is silent.
            stopSession(p.session)
            end(p.session)
            return
        }
        p.track = track
        holdFocus(p)
        holdAwake()
        p.thread = Thread({ write(p, track) }, "tandem-airplay-writer").apply {
            priority = Thread.MAX_PRIORITY
            start()
        }
    }

    private fun close(p: Play) {
        p.closed = true
        p.queue.close()
        p.focus?.let { runCatching { audioManager.abandonAudioFocusRequest(it) } }
        p.focus = null
        letSleep()
        val thread = p.thread
        // The writer releases the speaker itself; one that is stuck in a write is let go of from here.
        thread?.join(300)
        if (thread?.isAlive == true) runCatching { p.track?.release() }
    }

    /**
     * Moves the sound from the queue to the speaker. The speaker only starts to play when [PREFILL_MS] of sound is in it: the core
     * hands the sound over [LEAD_MS] early, and that much waiting in the speaker is what makes it heard on time.
     */
    private fun write(p: Play, track: AudioTrack) {
        var seen = p.queue.generation
        var frames = 0L
        var started = false
        var quiet = 0
        try {
            while (!p.closed) {
                val taken = p.queue.take(TAKE_MS)
                if (taken == null) {
                    if (p.queue.generation != seen) {
                        seen = p.queue.generation
                        track.pause(); track.flush(); frames = 0; started = false
                    }
                    // A short piece (a click, the end of a track) never fills the speaker: play it after a moment anyway.
                    if (!started && frames > 0 && ++quiet >= QUIET_TAKES) { track.play(); started = true }
                    continue
                }
                quiet = 0
                if (taken.generation != seen) {
                    seen = taken.generation
                    track.pause(); track.flush(); frames = 0; started = false
                }
                var offset = 0
                while (offset < taken.bytes.size && !p.closed && p.queue.generation == seen) {
                    val n = minOf(CHUNK_BYTES, taken.bytes.size - offset)
                    // Blocks while the speaker is full, which is the pace; a chunk is short, so a flush is seen within a few milliseconds.
                    val written = track.write(taken.bytes, offset, n)
                    if (written < 0) return
                    offset += written
                    frames += written / AirPlayQueue.FRAME_BYTES
                    if (!started && frames >= PREFILL_MS * RATE / 1000) { track.play(); started = true }
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "the speaker stopped", e)
        } finally {
            runCatching { track.stop() }
            runCatching { track.release() }
        }
    }

    // ---- Focus, locks -----------------------------------------------------------------

    private fun holdFocus(p: Play) {
        val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(attributes)
            .setOnAudioFocusChangeListener { change ->
                when (change) {
                    // Another app or a call took the speaker for good: this is over, and the sender is told.
                    AudioManager.AUDIOFOCUS_LOSS -> post { if (play === p) { stopSession(p.session); end(p.session) } }
                    // For a moment (a navigation voice): silent, and the sound that comes meanwhile is played as it was.
                    // A call is not short: Android reports it as a short loss, but the person is on the phone, so it ends like the above.
                    AudioManager.AUDIOFOCUS_LOSS_TRANSIENT, AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> post {
                        if (inCall()) { if (play === p) { stopSession(p.session); end(p.session) } }
                        else runCatching { p.track?.setVolume(0f) }
                    }
                    AudioManager.AUDIOFOCUS_GAIN -> post { runCatching { p.track?.setVolume(1f) } }
                }
            }
            .build()
        p.focus = request
        // Not getting the focus is no reason not to play: the sender asked for it.
        runCatching { audioManager.requestAudioFocus(request) }
    }

    private fun inCall(): Boolean = audioManager.mode.let {
        it == AudioManager.MODE_RINGTONE || it == AudioManager.MODE_IN_CALL || it == AudioManager.MODE_IN_COMMUNICATION
    }

    private fun holdAwake() {
        runCatching {
            // A timeout, so an end that never comes cannot keep the phone awake for good.
            wakeLock = context.getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "tandem:airplay")
                .apply { setReferenceCounted(false); acquire(MAX_HOLD_MS) }
            @Suppress("DEPRECATION")
            val mode = if (Build.VERSION.SDK_INT >= 34) WifiManager.WIFI_MODE_FULL_LOW_LATENCY else WifiManager.WIFI_MODE_FULL_HIGH_PERF
            wifiLock = context.applicationContext.getSystemService(WifiManager::class.java)
                .createWifiLock(mode, "tandem:airplay")
                .apply { setReferenceCounted(false); acquire() }
        }.onFailure { Log.w(TAG, "could not keep the phone awake", it) }
    }

    private fun letSleep() {
        runCatching { wakeLock?.takeIf { it.isHeld }?.release() }
        runCatching { wifiLock?.takeIf { it.isHeld }?.release() }
        wakeLock = null
        wifiLock = null
    }

    // ---- Notification --------------------------------------------------------------------

    private fun publish(playing: AirPlaySessionState.Playing?) {
        onPlaying(playing)
        val manager = context.getSystemService(NotificationManager::class.java)
        if (playing == null) return manager.cancel(NOTIFICATION_ID)
        if (!Channels.canPost(context)) return
        val stop = PendingIntent.getBroadcast(
            context, 0, Intent(context, ActionReceiver::class.java).setAction(ActionReceiver.STOP_AIRPLAY),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val line = AirPlaySessionState.trackLine(playing.title, playing.artist)
        val notification = NotificationCompat.Builder(context, Channels.AUDIO)
            .setSmallIcon(R.drawable.ic_stat_tandem)
            .setContentTitle(context.getString(R.string.airplay_playing, playing.sender))
            .apply { if (line.isNotEmpty()) setContentText(line) }
            .setCategory(NotificationCompat.CATEGORY_TRANSPORT)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .addAction(0, context.getString(R.string.action_stop), stop)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .build()
        manager.notify(NOTIFICATION_ID, notification)
    }

    companion object {
        private const val TAG = "AirPlayPlayer"
        private const val NOTIFICATION_ID = 0x7A02
        private const val RATE = 44100
        /** How much sound waits in the speaker before it plays, and how long the whole speaker buffer is. */
        private const val PREFILL_MS = 200
        private const val BUFFER_MS = 500
        /**
         * What the core is told: the sound is heard this long after it is handed over, which is the prefill and a guess for what the
         * audio path of the phone adds after the buffer. The queue itself is empty when things go well.
         */
        const val LEAD_MS = 250u
        private const val TAKE_MS = 20L
        /** So many takes without sound (200 ms) after a piece that did not fill the speaker. */
        private const val QUIET_TAKES = 10
        private const val CHUNK_BYTES = 4096
        private const val MAX_HOLD_MS = 6 * 60 * 60 * 1000L
        private val attributes: AudioAttributes =
            AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build()
    }
}
