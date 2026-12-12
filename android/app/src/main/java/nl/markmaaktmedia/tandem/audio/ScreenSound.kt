package nl.markmaaktmedia.tandem.audio

import android.content.Context
import android.media.AudioDeviceInfo
import android.media.AudioManager
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import nl.markmaaktmedia.tandem.graph
import nl.markmaaktmedia.tandem.live.PhoneSound

/**
 * The sound that belongs to a screen. Looking at the screen of a computer, this phone asks for its sound when the person wants it
 * here, or when headphones are in and the person says yes this time; [RemoteAudioPlayer] plays it. The other way round, a computer
 * that looks at this phone's screen can ask for its sound, which this phone then shares through [PhoneSound].
 */
object ScreenSound {
    private val asked = MutableStateFlow<Set<String>>(emptySet())

    /** The devices whose sound plays here because this phone asked for it, for the choice in the viewer to show. */
    val playingHere: StateFlow<Set<String>> = asked

    /** The computer whose sound the question on screen is about, until it is answered. */
    val question = MutableStateFlow<String?>(null)

    /** The computer that looks at this phone and has its sound. */
    @Volatile private var soundTo: String? = null

    /** Whether this phone asked `device` for its sound: then it plays, also when Speaker for your computer is off. */
    fun asked(device: String) = device in asked.value

    fun viewStarted(context: Context, peer: String) {
        val graph = context.graph
        graph.scope.launch {
            val own = graph.prefs.screenSoundDevices.first()[peer]
            if ((own ?: graph.prefs.screenSound.first()) == "here") ask(context, peer, true)
            else if (own == null && graph.prefs.screenSoundAsk.first() && headphones(context)) question.value = peer
        }
    }

    fun viewEnded(context: Context, peer: String) {
        if (question.value == peer) question.value = null
        if (asked(peer)) ask(context, peer, false)
    }

    fun ask(context: Context, peer: String, on: Boolean) {
        asked.update { if (on) it + peer else it - peer }
        val engine = context.graph.host.engine ?: return
        context.graph.scope.launch(Dispatchers.IO) { runCatching { engine.requestSound(peer, on) } }
    }

    /**
     * Picked in the viewer: the sound of `peer` here or there, now and the next time its screen opens, as the answer to the question
     * with "Don't ask again" is kept. The question, if it is still up, is answered by it.
     */
    fun choose(context: Context, peer: String, here: Boolean) {
        if (question.value == peer) question.value = null
        if (here != asked(peer)) ask(context, peer, here)
        context.graph.scope.launch { context.graph.prefs.rememberScreenSound(peer, if (here) "here" else "there") }
    }

    /** Bluetooth headphones, or something in the jack or the USB port. */
    private fun headphones(context: Context): Boolean {
        val kinds = setOf(
            AudioDeviceInfo.TYPE_BLUETOOTH_A2DP, AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_USB_HEADSET,
        )
        return context.getSystemService(AudioManager::class.java).getDevices(AudioManager.GET_DEVICES_OUTPUTS).any { it.type in kinds }
    }

    // ---- This phone's sound, for a computer that looks at it ---------------------------------------------------------------------

    /**
     * A computer that looks at this phone wants its sound, or no longer. [PhoneSound] picks the way: without a question where it
     * can, otherwise the same question as for the screen, at once with Tandem in front or as a heads-up to tap.
     */
    fun requested(context: Context, from: String, on: Boolean) {
        if (!on) {
            if (soundTo == from) stopSharing(context)
            return
        }
        // Its sound plays here: sent back, the two would echo each other.
        if (context.graph.audio.isPlayingFrom(from)) return
        soundTo = from
        PhoneSound.start(context, from, asked = true)
    }

    /** The computer stopped looking at this phone: its sound stops too. */
    fun hostEnded(context: Context, peer: String) {
        if (soundTo == peer) stopSharing(context)
    }

    private fun stopSharing(context: Context) {
        val peer = soundTo ?: return
        soundTo = null
        // The person may have sent the sound somewhere else since: that goes on.
        PhoneSound.stopFor(context, peer)
    }
}
