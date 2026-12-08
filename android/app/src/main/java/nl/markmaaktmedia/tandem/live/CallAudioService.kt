package nl.markmaaktmedia.tandem.live

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.os.IBinder
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlinx.coroutines.runBlocking
import nl.markmaaktmedia.tandem.MainActivity
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.graph

/**
 * Routes call audio between phone and one computer.
 * Phone captures the call voice link (VOICE_COMMUNICATION) and sends it to the Mac (stream 20).
 * The Mac plays sound on the phone through playback injection (stream 21).
 */
class CallAudioService : android.app.Service() {
    @Volatile private var running = false
    @Volatile private var peer: String? = null
    @Volatile private var streamNum: Byte = 0
    @Volatile private var sampleRate: Int = 16_000
    private val shizuku by lazy { nl.markmaaktmedia.tandem.hotspot.ShizukuBridge(this@CallAudioService) }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_START -> begin(
                intent.getStringExtra(EXTRA_PEER).orEmpty(),
                intent.getByteExtra(EXTRA_STREAM, 0.toByte()).toByte(),
                intent.getIntExtra(EXTRA_SAMPLE_RATE, 16_000),
            )

            ACTION_STOP -> finish()
            ACTION_CAPTURE_START -> captureBegin(intent.getStringExtra(EXTRA_PEER).orEmpty())
            ACTION_CAPTURE_STOP -> captureEnd()
        }
        return android.app.Service.START_NOT_STICKY
    }

    private fun begin(to: String, streamVal: Byte, rate: Int) {
        if (to.isEmpty()) return
        peer = to
        streamNum = streamVal
        sampleRate = rate
        val name = graph.host.device(to)?.name ?: getString(R.string.feature_device_fallback)
        try {
            ServiceCompat.startForeground(this, NOTIFICATION_ID + 1, notification(this, name), android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        } catch (e: Exception) {
            Log.w(TAG, "could not go to the foreground", e)
            return finish()
        }
        Thread({ pump(to, streamNum, sampleRate) }, "tandem-call-audio").apply {
            priority = Thread.MAX_PRIORITY
            start()
        }
    }

    private fun pump(to: String, streamVal: Byte, rate: Int) {
        running = true
        val engine = graph.host.engine ?: return finishIf(to)
        val record = try {
            val minimum = AudioRecord.getMinBufferSize(rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
            AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION, rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, minimum * 4)
        } catch (e: Exception) {
            Log.w(TAG, "could not open the voice link", e)
            null
        }
        if (record == null || record.state != AudioRecord.STATE_INITIALIZED) {
            record?.release()
            return finishIf(to)
        }
        try {
            val limit = engine.audioPayloadLimit(to).toInt() / 2 * 2
            val size = if (limit >= PACKET) PACKET else limit.coerceAtLeast(2)
            val buffer = ByteArray(size)
            var seq = 0u
            var failures = 0
            record.startRecording()
            while (running) {
                val read = record.read(buffer, 0, size)
                if (read <= 0) {
                    if (read < 0) break
                    continue
                }
                try {
                    runBlocking { engine.sendCallAudioData(to, streamVal.toUByte(), seq++, buffer.copyOf(read / 2 * 2)) }
                    failures = 0
                } catch (e: Exception) {
                    if (++failures > 500) break
                }
            }
        } catch (e: Exception) {
            Log.w(TAG, "the call audio stopped", e)
        } finally {
            runCatching { record.stop() }
            record.release()
            finishIf(to)
        }
    }

    private fun finishIf(to: String?) {
        if (peer == to && !running) finish()
    }

    /** Start Shizuku capture of the voice link (CAPTURE_AUDIO_OUTPUT). */
    private fun captureBegin(peerVal: String) {
        peer = peerVal
        running = true
        val name = graph.host.device(peerVal)?.name ?: getString(R.string.feature_device_fallback)
        try {
            ServiceCompat.startForeground(this, NOTIFICATION_ID + 2, notification(this, "$name (Shizuku)"), android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        } catch (e: Exception) {
            Log.w(TAG, "could not go to the foreground for capture", e)
            return finish()
        }
        Thread({ pumpCapture(peerVal) }, "tandem-capture").apply {
            priority = Thread.MAX_PRIORITY
            start()
        }
    }

    /** Plays the sound of the computer into the call, through the shell that holds the right to the call line. */
    fun playIntoCall(data: ByteArray) {
        runBlocking { runCatching { shizuku.playbackAudio(data) } }
    }

    private fun pumpCapture(to: String) {
        running = true
        active = this
        val engine = graph.host.engine ?: return captureEnd()
        var seq = 0u
        // The shell reads the call; every block of samples comes back here and goes to the Mac.
        val callback = object : android.os.Binder() {
            override fun onTransact(code: Int, data: android.os.Parcel, reply: android.os.Parcel?, flags: Int): Boolean {
                if (code != nl.markmaaktmedia.tandem.hotspot.ShellCallRecorder.TX_PCM) return super.onTransact(code, data, reply, flags)
                val pcm = data.createByteArray()
                if (pcm != null && pcm.isNotEmpty() && running) {
                    runBlocking { runCatching { engine.sendCallAudioData(to, 20u, seq++, pcm) } }
                }
                return true
            }
        }
        // The phone's own microphone steps aside; the computer's voice becomes the call's.
        val started = runBlocking { runCatching { shizuku.captureAudioStart(4, callback) }.getOrNull() }
        if (started?.ok != true) {
            // The shell did not open the call audio (no Shizuku, or no right). Say so and give the call back.
            Log.w(TAG, "capture did not start: ${started?.message ?: "failed"}")
            runBlocking { runCatching { shizuku.setMicMute(false) } }
            return captureEnd()
        }
        runBlocking { runCatching { shizuku.setMicMute(true) } }
        while (running) {
            try {
                Thread.sleep(100)
            } catch (_: InterruptedException) {
                break
            }
        }
    }

    /** Stops the reading and the mute, and tells the Mac. Runs once. */
    private fun captureEnd() {
        // A stop that arrives when nothing runs only ends this fresh start; it must not stay up waiting for a foreground.
        if (!running && peer == null) return finish()
        running = false
        active = null
        val myPeer = peer ?: return finish()
        peer = null
        runBlocking {
            runCatching { shizuku.setMicMute(false) }
            runCatching { shizuku.captureAudioStop() }
            graph.host.engine?.let { engine -> runCatching { engine.sendCallAudioStop(myPeer, 20u) } }
        }
        finish()
    }

    private fun finish() {
        running = false
        peer = null
        active = null
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        runCatching { playbackTrack?.stop() }
        runCatching { playbackTrack?.release() }
        playbackTrack = null
        stopSelf()
    }

    private fun startPlayback(rate: Int) {
        if (playbackTrack != null) return
        val minBufferSize = android.media.AudioTrack.getMinBufferSize(
            rate, android.media.AudioFormat.CHANNEL_OUT_MONO, android.media.AudioFormat.ENCODING_PCM_16BIT
        )
        playbackTrack = android.media.AudioTrack(
            android.media.AudioAttributes.Builder()
                .setUsage(android.media.AudioAttributes.USAGE_VOICE_COMMUNICATION)
                .setContentType(2)
                .build(),
            android.media.AudioFormat.Builder()
                .setSampleRate(rate)
                .setChannelMask(android.media.AudioFormat.CHANNEL_OUT_MONO)
                .setEncoding(android.media.AudioFormat.ENCODING_PCM_16BIT)
                .build(),
            minBufferSize * 4,
            android.media.AudioTrack.MODE_STREAM,
            0
        ).apply {
            play()
        }
        Log.d(TAG, "playback started: rate=$rate bufferSize=$minBufferSize")
    }

    override fun onDestroy() {
        running = false
        super.onDestroy()
    }

    companion object {
        /** The service that reads the call right now, so Mac audio can go into the call. */
        @Volatile var active: CallAudioService? = null

        @Volatile var playbackTrack: android.media.AudioTrack? = null

        private const val TAG = "CallAudio"
        private const val NOTIFICATION_ID = 0x4341
        const val ACTION_START = "nl.markmaaktmedia.tandem.CALL_AUDIO_START"
        const val ACTION_STOP = "nl.markmaaktmedia.tandem.CALL_AUDIO_STOP"
        const val ACTION_CAPTURE_START = "nl.markmaaktmedia.tandem.CAPTURE_AUDIO_START"
        const val ACTION_CAPTURE_STOP = "nl.markmaaktmedia.tandem.CAPTURE_AUDIO_STOP"
        const val EXTRA_PEER = "peer"
        const val EXTRA_STREAM = "stream"
        const val EXTRA_SAMPLE_RATE = "sampleRate"
        private const val RATE = 16_000
        private const val PACKET = 320

        fun start(context: Context, peer: String, streamNum: Byte, sampleRate: Int) {
            if (peer.isEmpty()) return
            val intent = Intent(context, CallAudioService::class.java).setAction(ACTION_START)
                .putExtra(EXTRA_PEER, peer)
                .putExtra(EXTRA_STREAM, streamNum.toInt())
                .putExtra(EXTRA_SAMPLE_RATE, sampleRate)
            ContextCompat.startForegroundService(context, intent)
        }

        fun stop(context: Context, peer: String, streamNum: Byte) {
            if (peer.isEmpty()) return
            val intent = Intent(context, CallAudioService::class.java).setAction(ACTION_STOP)
            ContextCompat.startForegroundService(context, intent)
        }

        fun addData(context: Context, peer: String, streamNum: Byte, seq: Int, data: ByteArray) {
            // Stream 21 is the microphone of the computer: it goes into the call, not to the phone's speaker.
            if (streamNum == 21.toByte()) {
                active?.playIntoCall(data)
                return
            }
            val track = playbackTrack
            if (track == null || track.state != android.media.AudioTrack.STATE_INITIALIZED) return
            try {
                track.write(data, 0, data.size, android.media.AudioTrack.WRITE_BLOCKING)
            } catch (e: Exception) {
                Log.w(TAG, "playback write failed", e)
            }
        }

        /** Capture the voice link via Shizuku (CAPTURE_AUDIO_OUTPUT) instead of VOICE_COMMUNICATION. */
        fun captureStart(context: Context, peer: String) {
            if (peer.isEmpty()) return
            val intent = Intent(context, CallAudioService::class.java).setAction(ACTION_CAPTURE_START)
                .putExtra(EXTRA_PEER, peer)
            ContextCompat.startForegroundService(context, intent)
        }

        /** Stop Shizuku capture and go back to the phone's speakers. */
        fun captureStop(context: Context, peer: String) {
            if (peer.isEmpty()) return
            val intent = Intent(context, CallAudioService::class.java).setAction(ACTION_CAPTURE_STOP)
            ContextCompat.startForegroundService(context, intent)
        }

        private fun notification(context: Context, peerName: String): android.app.Notification {
            val open = PendingIntent.getActivity(
                context, 31, Intent(context, MainActivity::class.java),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            val stopPending = PendingIntent.getService(
                context, 32, Intent(context, CallAudioService::class.java).setAction(ACTION_STOP),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            return nl.markmaaktmedia.tandem.live.LiveNotifications.active(
                context = context,
                text = context.getString(R.string.call_audio_sending, peerName),
                open = open,
                stop = stopPending,
            )
        }
    }
}
