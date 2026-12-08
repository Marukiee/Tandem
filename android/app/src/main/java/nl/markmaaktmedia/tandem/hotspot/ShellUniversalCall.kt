package nl.markmaaktmedia.tandem.hotspot

import android.content.AttributionSource
import android.content.Context
import android.content.ContextWrapper
import android.media.AudioAttributes
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioTrack
import android.media.MediaRecorder
import android.os.Build
import android.os.IBinder
import android.os.Looper
import android.os.Parcel
import android.os.Process
import android.util.Log

/**
 * Universal Call in the process Shizuku runs with the shell's identity (see [ShellUserService]): reads the other person's voice in a
 * phone call and plays a computer's microphone into it. The app cannot do either: during a call Android silences what an app records,
 * and only a holder of CAPTURE_AUDIO_OUTPUT or CALL_AUDIO_INTERCEPTION may read a call or play into it. The shell holds both.
 *
 * Two ways each, the first that opens wins:
 * - Android's own (13 and later, where the device says it can): `getCallDownlinkExtractionAudioRecord` and `getCallUplinkInjectionAudioTrack`.
 * - The older one: recording `VOICE_DOWNLINK`, and a voice track sent to the telephony output by hand. Without that output nothing
 *   is played, since the sound would come out of the phone itself instead of going into the call.
 * Which way ran goes back in the answer of [start] and into the log: only a real call on a real phone shows what a device allows.
 *
 * Only the other person's voice is read. The computer is this side of the call, and reading both sides would play its own voice back to it.
 */
internal class ShellUniversalCall {
    private val lock = Any()
    private var record: AudioRecord? = null
    @Volatile private var track: AudioTrack? = null
    private var target: IBinder? = null
    private var thread: Thread? = null
    @Volatile private var routeChecked = false
    private val appGone = IBinder.DeathRecipient { onAppGone() }

    val isRunning: Boolean get() = synchronized(lock) { record != null }

    /** Starts reading the call at [rate] (16 bit mono) and sends each block to [to]; 0 and which ways opened, or 2 and [NO_AUDIO]. */
    fun start(rate: Int, to: IBinder): Pair<Int, String> {
        synchronized(lock) {
            if (record != null) {
                // Tandem started again while this ran: the old receiver is gone, the new one gets the samples.
                follow(to)
                return 0 to "running"
            }
            val audio = audioManager()
            val (opened, read) = openRecord(audio, rate) ?: return 2 to NO_AUDIO
            record = opened
            val (playing, play) = openTrack(audio, rate)
            track = playing
            routeChecked = false
            follow(to)
            startReading(opened, rate)
            val how = "read=$read play=$play"
            Log.i(TAG, "Universal Call: $how")
            return 0 to how
        }
    }

    /** Plays a block of the computer's microphone into the call. Waits for room in the track, which keeps the pace of the call. */
    fun play(pcm: ByteArray): Boolean {
        val track = track ?: return false
        val written = runCatching { track.write(pcm, 0, pcm.size, AudioTrack.WRITE_BLOCKING) }.getOrDefault(-1)
        if (written > 0 && !routeChecked) {
            routeChecked = true
            Log.i(TAG, "Universal Call plays into: ${track.routedDevice?.type ?: "unknown"} (telephony is ${AudioDeviceInfo.TYPE_TELEPHONY})")
        }
        return written > 0
    }

    /** Ends reading and playing. False when nothing ran. */
    fun stop(): Boolean = synchronized(lock) {
        val was = record != null
        thread?.interrupt()
        thread = null
        runCatching { record?.stop() }
        runCatching { record?.release() }
        record = null
        val playing = track
        track = null
        runCatching { playing?.stop() }
        runCatching { playing?.release() }
        runCatching { target?.unlinkToDeath(appGone, 0) }
        target = null
        was
    }

    /**
     * Tandem is gone (it crashed, or was stopped) while a call was on a computer. Tandem turned the phone's microphone off for it; nobody
     * else would turn it back on, and the other person would hear nothing for the rest of the call.
     */
    fun onAppGone() {
        if (!stop()) return
        val unmuted = unmute()
        Log.w(TAG, "Tandem went away during Universal Call; microphone back: $unmuted")
    }

    private fun follow(to: IBinder) {
        runCatching { target?.unlinkToDeath(appGone, 0) }
        target = to
        runCatching { to.linkToDeath(appGone, 0) }.onFailure { onAppGone() }
    }

    private fun openRecord(audio: AudioManager?, rate: Int): Pair<AudioRecord, String>? {
        val format = AudioFormat.Builder().setSampleRate(rate).setChannelMask(AudioFormat.CHANNEL_IN_MONO).setEncoding(AudioFormat.ENCODING_PCM_16BIT).build()
        val official = if (audio != null && Build.VERSION.SDK_INT >= 33) runCatching {
            AudioManager::class.java.getMethod("getCallDownlinkExtractionAudioRecord", AudioFormat::class.java).invoke(audio, format) as AudioRecord
        }.onFailure { Log.i(TAG, "Android's own reading did not open: ${it.cause?.message ?: it.message}") }.getOrNull() else null
        if (official != null && recording(official)) return official to "android"
        val minimum = AudioRecord.getMinBufferSize(rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        if (minimum <= 0) return null
        val opened = runCatching {
            AudioRecord.Builder()
                .setAudioSource(MediaRecorder.AudioSource.VOICE_DOWNLINK)
                .setAudioFormat(format)
                .setBufferSizeInBytes(minimum * 4)
                .apply { shellContext()?.let { setContext(it) } }
                .build()
        }.onFailure { Log.i(TAG, "the downlink did not open: ${it.message}") }.getOrNull()
        return if (opened != null && recording(opened)) opened to "downlink" else null
    }

    /** Starts [record]; true when it really records, otherwise it is released. */
    private fun recording(record: AudioRecord): Boolean {
        val ok = record.state == AudioRecord.STATE_INITIALIZED &&
            runCatching { record.startRecording() }.isSuccess &&
            record.recordingState == AudioRecord.RECORDSTATE_RECORDING
        if (!ok) runCatching { record.release() }
        return ok
    }

    /**
     * The voice track sent to the telephony output by hand comes first. Only that one gets Android's in-call music output (the policy
     * gives AUDIO_OUTPUT_FLAG_INCALL_MUSIC to a voice track with the telephony output chosen explicitly), which is what the phone mixes
     * into the call. Android's own injection track went to a plain media output instead on an Oppo (ColorOS 17, 2026-12-08): its
     * driver refused it while dialing and the other person heard nothing after the answer either.
     */
    private fun openTrack(audio: AudioManager?, rate: Int): Pair<AudioTrack?, String> {
        val format = AudioFormat.Builder().setSampleRate(rate).setChannelMask(AudioFormat.CHANNEL_OUT_MONO).setEncoding(AudioFormat.ENCODING_PCM_16BIT).build()
        val (routed, why) = routedTrack(audio, rate, format)
        if (routed != null) return routed to "telephony"
        val official = if (audio != null && Build.VERSION.SDK_INT >= 33) runCatching {
            AudioManager::class.java.getMethod("getCallUplinkInjectionAudioTrack", AudioFormat::class.java).invoke(audio, format) as AudioTrack
        }.onFailure { Log.i(TAG, "Android's own playing did not open: ${it.cause?.message ?: it.message}") }.getOrNull() else null
        if (official != null && playing(official)) return official to "android"
        return null to "none ($why)"
    }

    private fun routedTrack(audio: AudioManager?, rate: Int, format: AudioFormat): Pair<AudioTrack?, String> {
        val telephony = telephonyOutput(audio) ?: return null to "no telephony output"
        val minimum = AudioTrack.getMinBufferSize(rate, AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val track = runCatching {
            AudioTrack.Builder()
                .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
                .setAudioFormat(format)
                // Twice the least Android takes: every bit more is delay in the call, which was too much at four times.
                .setBufferSizeInBytes(minimum * 2)
                .setTransferMode(AudioTrack.MODE_STREAM)
                .build()
        }.getOrNull() ?: return null to "no track"
        // Only with MODIFY_PHONE_STATE does Android keep this choice during a call (the CTS test RoutingTest checks just that).
        track.setPreferredDevice(telephony)
        return if (playing(track)) track to "telephony" else null to "track did not play"
    }

    private fun playing(track: AudioTrack): Boolean {
        val ok = track.state == AudioTrack.STATE_INITIALIZED && runCatching { track.play() }.isSuccess
        if (!ok) runCatching { track.release() }
        return ok
    }

    private fun startReading(record: AudioRecord, rate: Int) {
        // 20 ms a block: short enough for a call, and half the packets of 10 ms.
        val buffer = ByteArray(rate / 50 * 2)
        thread = Thread({
            while (!Thread.currentThread().isInterrupted) {
                val read = record.read(buffer, 0, buffer.size)
                if (read < 0) {
                    // The call ended (Android takes the reading away with it) or the record was stopped.
                    Log.i(TAG, "reading the call ended: $read")
                    break
                }
                if (read > 0) tell(buffer.copyOf(read))
            }
        }, "tandem-universal-call").apply { isDaemon = true; start() }
    }

    private fun tell(pcm: ByteArray) {
        val to = synchronized(lock) { target } ?: return
        val data = Parcel.obtain()
        try {
            data.writeByteArray(pcm)
            to.transact(TX_PCM, data, null, IBinder.FLAG_ONEWAY)
        } catch (_: Throwable) {
            // A dead app ends this through its death notice.
        } finally {
            data.recycle()
        }
    }

    /** The phone's microphone back on, through the audio service, as the shell may. */
    private fun unmute(): Boolean {
        val service = runCatching {
            val binder = Class.forName("android.os.ServiceManager").getMethod("getService", String::class.java).invoke(null, Context.AUDIO_SERVICE) as IBinder
            Class.forName("android.media.IAudioService\$Stub").getMethod("asInterface", IBinder::class.java).invoke(null, binder)!!
        }.getOrNull() ?: return false
        // The arguments of setMicrophoneMute changed across Android versions: (on, package, user, tag) now, (on, package, user) before.
        val user = Process.myUid() / 100_000
        for (args in listOf(arrayOf<Any?>(false, SHELL_PACKAGE, user, null), arrayOf<Any?>(false, SHELL_PACKAGE, user))) {
            val method = service.javaClass.methods.firstOrNull { it.name == "setMicrophoneMute" && it.parameterCount == args.size } ?: continue
            if (runCatching { method.invoke(service, *args) }.isSuccess) return true
        }
        return false
    }

    /**
     * An audio manager in this process. Under the shell's name first, so Android's own call functions check the shell's rights. The
     * bare one is the last resort: the call functions only talk to the audio service, which knows the shell by its uid anyway. On an
     * Oppo with ColorOS 17 the first two gave nothing (2026-12-08) and nobody saw why, so each failure goes into the log.
     */
    private fun audioManager(): AudioManager? {
        val shell = shellContext()
        val ways = listOf<Pair<String, () -> AudioManager?>>(
            "shell context" to { shell?.let { AudioManager::class.java.getConstructor(Context::class.java).newInstance(it) } },
            "system service" to { shell?.getSystemService(AudioManager::class.java) },
            "bare" to { AudioManager::class.java.getConstructor().newInstance() },
        )
        for ((way, make) in ways) {
            val made = runCatching { make() }.onFailure { Log.i(TAG, "audio manager ($way) did not open: ${it.cause ?: it}") }.getOrNull()
            if (made != null) {
                Log.i(TAG, "audio manager: $way")
                return made
            }
        }
        return null
    }

    /** The output that goes into the call. Asked of Android without an audio manager first, since that does not need one. */
    @Suppress("UNCHECKED_CAST")
    private fun telephonyOutput(audio: AudioManager?): AudioDeviceInfo? {
        val outputs = runCatching {
            AudioManager::class.java.getMethod("getDevicesStatic", Int::class.javaPrimitiveType).invoke(null, AudioManager.GET_DEVICES_OUTPUTS) as Array<AudioDeviceInfo>
        }.onFailure { Log.i(TAG, "the outputs could not be listed: ${it.cause ?: it}") }.getOrNull()
            ?: runCatching { audio?.getDevices(AudioManager.GET_DEVICES_OUTPUTS) }.getOrNull()
        return outputs?.firstOrNull { it.type == AudioDeviceInfo.TYPE_TELEPHONY }
    }

    /** The system's context under the shell's name: the system context calls itself "android", which is not the shell's package. */
    private fun shellContext(): Context? = runCatching {
        // ActivityThread wants a main looper; the process that runs this has one, a plain app_process may not.
        if (Looper.getMainLooper() == null) runCatching { Looper.prepareMainLooper() }
        val threadClass = Class.forName("android.app.ActivityThread")
        val thread = threadClass.getMethod("currentActivityThread").invoke(null) ?: threadClass.getMethod("systemMain").invoke(null)
        val base = threadClass.getMethod("getSystemContext").invoke(thread) as Context
        object : ContextWrapper(base) {
            override fun getOpPackageName(): String = SHELL_PACKAGE
            override fun getPackageName(): String = SHELL_PACKAGE
            override fun getAttributionTag(): String? = null
            override fun getAttributionSource(): AttributionSource = AttributionSource.Builder(Process.myUid()).setPackageName(SHELL_PACKAGE).build()
        }
    }.onFailure { Log.i(TAG, "no shell context: ${it.cause ?: it}") }.getOrNull()

    companion object {
        private const val TAG = "ShellUniversalCall"
        private const val SHELL_PACKAGE = "com.android.shell"
        /** The call that brings a block of the other person's voice to the app: one byte array. */
        const val TX_PCM = 1
        /** The answer of [start] when the call could not be read: the app tells the computer so. */
        const val NO_AUDIO = "the call could not be read"
        /** In the answer of [start] when nothing can be played into the call: the computer only listens. */
        const val CANNOT_PLAY = "play=none"
    }
}
