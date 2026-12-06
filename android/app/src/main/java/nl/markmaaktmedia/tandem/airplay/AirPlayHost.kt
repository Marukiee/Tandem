package nl.markmaaktmedia.tandem.airplay

import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.wifi.WifiManager
import android.os.PowerManager
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.tandem_core.TandemAirPlay

/**
 * This phone as an AirPlay speaker: an iPhone, iPad or Mac on the same Wi-Fi can play its sound here. Off until the person turns it
 * on, because while it is on this phone shows up in the list of speakers of everyone on the network.
 *
 * The protocol is in the core; this keeps its service running while the setting is on and hands the sound to [AirPlayPlayer].
 */
class AirPlayHost(
    private val app: Application,
    private val scope: CoroutineScope,
    /** The name this phone has in Tandem, for when no name of its own was given. */
    private val phoneName: () -> String,
    /** Stays the same for this phone, so senders know it again. */
    private val deviceId: () -> String,
) {
    private val prefs = app.getSharedPreferences("airplay", Context.MODE_PRIVATE)
    private val _enabled = MutableStateFlow(prefs.getBoolean(ENABLED, false))
    val enabled: StateFlow<Boolean> = _enabled.asStateFlow()

    /** What the person typed, empty for the name of the phone. */
    private val _name = MutableStateFlow(AirPlayName.clean(prefs.getString(NAME, "").orEmpty()))
    val name: StateFlow<String> = _name.asStateFlow()

    /** Why it could not start, or null. */
    private val _problem = MutableStateFlow<String?>(null)
    val problem: StateFlow<String?> = _problem.asStateFlow()

    /** Who plays here, with the title and the artist when known, or null. */
    private val _playing = MutableStateFlow<AirPlaySessionState.Playing?>(null)
    val playing: StateFlow<AirPlaySessionState.Playing?> = _playing.asStateFlow()

    /** Starting, stopping and restarting never overlap, however fast the switch is toggled. */
    private val changing = Mutex()
    private var service: TandemAirPlay? = null
    private var player: AirPlayPlayer? = null
    private var multicast: WifiManager.MulticastLock? = null

    /** The name senders see now. */
    fun displayName(): String = AirPlayName.effective(_name.value, phoneName())

    /** Starts it when the person left it on. Called once the engine runs. */
    fun startIfEnabled() {
        if (!_enabled.value) return
        scope.launch { restart(start = true) }
    }

    fun setEnabled(on: Boolean) {
        prefs.edit().putBoolean(ENABLED, on).apply()
        _enabled.value = on
        scope.launch { restart(start = on) }
    }

    /** Empty for the name of the phone. A speaker that runs starts again under the new name, which ends what plays. */
    fun setName(typed: String) {
        val stored = AirPlayName.toStore(typed, phoneName())
        if (stored == _name.value) return
        prefs.edit().putString(NAME, stored).apply()
        _name.value = stored
        if (_enabled.value) scope.launch { restart(start = true) }
    }

    /** The Stop button: ends what plays, here at once and for the sender through the core. */
    fun stopPlaying() {
        val now = _playing.value ?: return
        player?.end(now.session)
        scope.launch(Dispatchers.IO) { runCatching { service?.stopSession(now.session) } }
    }

    private suspend fun restart(start: Boolean) = changing.withLock {
        withContext(Dispatchers.IO) {
            stopService()
            if (start && _enabled.value) startService()
        }
    }

    private fun startService() {
        // Multicast packets are dropped by the radio unless an app asks for them: without this no sender finds this phone.
        // Held with the screen on only (see [screen]), as Quick Share does, and while something plays the Wi-Fi lock of the player
        // keeps the radio awake.
        val lock = (app.getSystemService(Context.WIFI_SERVICE) as WifiManager).createMulticastLock("tandem-airplay").apply {
            setReferenceCounted(false)
            if (app.getSystemService(PowerManager::class.java).isInteractive) acquire()
        }
        val live = AirPlayPlayer(app, { session -> stopCore(session) }) { _playing.value = it }
        try {
            service = TandemAirPlay.start(displayName(), deviceId(), AirPlayPlayer.LEAD_MS, live)
            player = live
            multicast = lock
            _problem.value = null
            app.registerReceiver(screen, IntentFilter().apply {
                addAction(Intent.ACTION_SCREEN_ON)
                addAction(Intent.ACTION_SCREEN_OFF)
            })
        } catch (e: Exception) {
            failed(e, lock, live)
        } catch (e: LinkageError) {
            failed(e, lock, live)
        }
    }

    private fun failed(e: Throwable, lock: WifiManager.MulticastLock, live: AirPlayPlayer) {
        Log.w(TAG, "airplay did not start", e)
        _problem.value = e.message ?: e.toString()
        runCatching { if (lock.isHeld) lock.release() }
        live.shutdown()
        service = null
        player = null
    }

    private fun stopService() {
        runCatching { app.unregisterReceiver(screen) }
        runCatching { service?.stop() }
        runCatching { service?.close() }
        service = null
        player?.shutdown()
        player = null
        runCatching { multicast?.takeIf { it.isHeld }?.release() }
        multicast = null
        _playing.value = null
        if (!_enabled.value) _problem.value = null
    }

    private fun stopCore(session: ULong) {
        runCatching { service?.stopSession(session) }
    }

    /** With the screen off the Wi-Fi may filter multicast, which costs far less; the speaker is found again when the screen goes on. */
    private val screen = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val held = multicast ?: return
            runCatching { if (intent.action == Intent.ACTION_SCREEN_ON) held.acquire() else if (held.isHeld) held.release() }
        }
    }

    private companion object {
        const val TAG = "TandemAirPlay"
        const val ENABLED = "enabled"
        const val NAME = "name"
    }
}
