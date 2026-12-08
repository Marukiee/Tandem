package nl.markmaaktmedia.tandem.hotspot

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.os.Binder
import android.os.IBinder
import android.os.Parcel
import android.util.Log
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Reads the call audio and plays sound back into the call, in the process Shizuku runs with the shell's identity (see [ShellUserService]).
 * Android only lets the app that is in the call read it: the shell holds CAPTURE_AUDIO_OUTPUT (and, since Android 14,
 * CAPTURE_VOICE_COMMUNICATION_OUTPUT), so this is where the voice of a call can be heard, and where MODIFY_PHONE_STATE lets
 * a track be routed to the call's own line. The app on the phone is silenced by Android during a call (all bytes zero), so the
 * reading happens here and the sound goes back through here too.
 *
 * The read samples go to [to], a binder of the app, which sends them on. The samples that come back (the microphone of a computer)
 * are written to a track with USAGE_VOICE_COMMUNICATION; with the shell's right it routes to the telephony device, so the person
 * in the call hears it as the phone's own microphone.
 */
internal class ShellCallRecorder {
    @Volatile private var record: AudioRecord? = null
    @Volatile private var track: AudioTrack? = null
    private val running = AtomicBoolean(false)

    /** True while the call audio is being read. */
    val isRunning: Boolean get() = running.get()
    @Volatile private var target: IBinder? = null
    @Volatile private var thread: Thread? = null
    @Volatile private var source: Int = -1

    /** Opens the call audio for reading: [wanted] first (2 uplink, 3 downlink, 4 both), then the others. 0 and what was read. */
    @Synchronized
    fun start(wanted: Int, rate: Int, to: IBinder): Pair<Int, String> {
        if (running.get()) return 0 to "already running"
        target = to
        for (trySource in listOf(wanted, 4, 3, 2).distinct()) {
            val opened = open(trySource, rate)
            if (opened != null) {
                source = trySource
                record = opened
                running.set(true)
                startReading()
                openTrack(rate)
                return 0 to "source $trySource"
            }
        }
        target = null
        return 1 to "no source worked"
    }

    private fun open(source: Int, rate: Int): AudioRecord? {
        val minimum = AudioRecord.getMinBufferSize(rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        if (minimum <= 0) return null
        return runCatching {
            AudioRecord(source, rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, minimum * 4).apply {
                if (state != AudioRecord.STATE_INITIALIZED) { release(); null } else this
            }
        }.getOrNull()
    }

    private fun startReading() {
        thread = Thread({
            val mic = record ?: return@Thread
            val buffer = ByteArray(320)
            while (running.get()) {
                val read = mic.read(buffer, 0, buffer.size)
                if (read <= 0) continue
                tell(buffer.copyOf(read))
            }
        }, "tandem-call-read").apply { isDaemon = true; start() }
    }

    private fun tell(pcm: ByteArray) {
        val to = target ?: return
        val data = Parcel.obtain()
        try {
            data.writeByteArray(pcm)
            to.transact(TX_PCM, data, null, IBinder.FLAG_ONEWAY)
        } catch (_: Throwable) {
            // The app is gone; the stop call ends the reading.
        } finally {
            data.recycle()
        }
    }

    /** Opens the track that plays back into the call; the shell's right routes it to the call line. */
    private fun openTrack(rate: Int) {
        if (track != null) return
        val minimum = AudioTrack.getMinBufferSize(rate, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT)
        track = runCatching {
            AudioTrack(
                AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build(),
                AudioFormat.Builder().setSampleRate(rate).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).setEncoding(AudioFormat.ENCODING_PCM_16BIT).build(),
                minimum * 4, AudioTrack.MODE_STREAM, 0
            ).apply { play() }
        }.getOrNull()
        Log.i(TAG, "back into the call: ${if (track != null) "yes" else "no"}")
    }

    /** Plays what comes back (the microphone of a computer) into the call; false when there is no track. */
    fun play(pcm: ByteArray): Boolean {
        val track = track ?: return false
        return runCatching { track.write(pcm, 0, pcm.size, AudioTrack.WRITE_BLOCKING); true }.getOrDefault(false)
    }

    /** Mutes the phone's own microphone, so the computer's is the only voice in the call. */
    fun mute(on: Boolean): Pair<Int, String> {
        val service = runCatching { audioService() }.getOrNull() ?: return 1 to "no audio service"
        // The argument list of setMicrophoneMute changed across Android versions: (on), (on, package), (on, package, user, tag).
        // The method is found by name and tried with each list the device may have, so a newer Android is not refused.
        var last: Throwable? = null
        for (tryArgs in listOf(arrayOf<Any?>(on), arrayOf<Any?>(on, "com.android.shell"), arrayOf<Any?>(on, "com.android.shell", 0, null))) {
            try {
                val method = service.javaClass.methods.first { it.name == "setMicrophoneMute" && it.parameterCount == tryArgs.size }
                method.invoke(service, *tryArgs)
                return 0 to "mic $on"
            } catch (t: Throwable) {
                last = t
            }
        }
        return 4 to (last?.message ?: last?.javaClass?.simpleName ?: "no method")
    }

    /** The system's audio service, which carries setMicrophoneMute for the shell. */
    private fun audioService(): Any {
        val binder = Class.forName("android.os.ServiceManager").getMethod("getService", String::class.java).invoke(null, "media.audio_fallback")
            ?: Class.forName("android.os.ServiceManager").getMethod("getService", String::class.java).invoke(null, "audio")
            ?: throw IllegalStateException("no audio service")
        return Class.forName("android.media.IAudioService\$Stub").getMethod("asInterface", IBinder::class.java).invoke(null, binder)!!
    }

    @Synchronized
    fun stop() {
        running.set(false)
        target = null
        thread?.interrupt()
        thread = null
        runCatching { record?.stop() }
        record?.release()
        record = null
        source = -1
        runCatching { track?.stop() }
        track?.release()
        track = null
        mute(false)
    }

    companion object {
        private const val TAG = "ShellCallRecorder"
        /** The call that brings read samples to the app: one byte array. */
        const val TX_PCM = 1
    }
}
