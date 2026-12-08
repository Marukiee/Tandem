package nl.markmaaktmedia.tandem.screen

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import nl.markmaaktmedia.tandem.engine.EngineHost
import uniffi.tandem_core.TandemMediaAccept
import uniffi.tandem_core.TandemMediaCodec
import uniffi.tandem_core.TandemMediaEnd
import uniffi.tandem_core.TandemMediaFacing
import uniffi.tandem_core.TandemMediaInput
import uniffi.tandem_core.TandemMediaKind
import uniffi.tandem_core.TandemMediaResize
import uniffi.tandem_core.TandemMediaStats
import uniffi.tandem_core.TandemMediaUpdate
import uniffi.tandem_core.TandemMediaViewer
import uniffi.tandem_core.TandemMediaWant

/** Where a remote desktop session is, in words the screen can turn into something to read. */
sealed interface ViewerState {
    data object Idle : ViewerState

    /** The request is out. */
    data object Connecting : ViewerState

    /** The Mac has had the request for a moment and has not said yes: someone is probably being asked there. */
    data object WaitingForApproval : ViewerState

    data object Streaming : ViewerState

    /** The session was lost and a new one is being set up, [attempt] being the number of the try. */
    data class Reconnecting(val attempt: Int) : ViewerState

    /** Over, for a reason that a retry does not change by itself. */
    data class Ended(val outcome: Outcome) : ViewerState

    /** Tried [SessionPolicy.MAX_ATTEMPTS] times. */
    data object Lost : ViewerState

    /** The decoder of this phone gave up. */
    data class DecoderFailed(val why: String) : ViewerState
}

/** What the Mac gave: the size of its picture and whether this phone may use its mouse and keyboard. */
data class StreamInfo(val width: Int, val height: Int, val fps: Int, val bitrate: Int, val control: Boolean)

/** The numbers behind the stats overlay, once a second. */
data class ViewStats(
    val decoder: DecoderStats = DecoderStats(),
    val core: TandemMediaStats? = null,
    /** Bits per second that arrived in the last second. */
    val receivedBps: Long = 0,
    val rttMs: Int? = null,
)

/**
 * The phone as the viewer of a Mac's screen. Lives as long as the app, so turning the phone or a screen that comes and
 * goes does not end the session; only leaving the viewer does.
 *
 * The core keeps a session alive for ten seconds after the connection drops and brings the picture back by itself. This
 * class covers what is left: a session that did end (the Mac slept, the app there restarted, the link was gone for
 * longer) is set up again, quickly at first and then calmer, asking for less each time, until it works or the tries run
 * out. A "no" from the Mac, or the person there pressing Stop, is never retried.
 */
class ScreenViewer(
    private val context: Context,
    private val host: EngineHost,
    private val prefs: ScreenPrefs = ScreenPrefs(context),
) : TandemMediaViewer {
    private val main = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    private val _state = MutableStateFlow<ViewerState>(ViewerState.Idle)
    val state: StateFlow<ViewerState> = _state.asStateFlow()

    private val _info = MutableStateFlow<StreamInfo?>(null)
    val info: StateFlow<StreamInfo?> = _info.asStateFlow()

    /** A picture of this session has been on the screen. */
    private val _picture = MutableStateFlow(false)
    val picture: StateFlow<Boolean> = _picture.asStateFlow()

    private val _stats = MutableStateFlow(ViewStats())
    val stats: StateFlow<ViewStats> = _stats.asStateFlow()

    /** No picture for a while although the link is up. */
    private val _stalled = MutableStateFlow(false)
    val stalled: StateFlow<Boolean> = _stalled.asStateFlow()

    /** The device this is about, or null when idle. */
    @Volatile var peer: String? = null
        private set

    /** This is not a look at the screen of that device but a screen of its own, made by it for this phone, next to the ones it has. */
    @Volatile var extend = false
        private set

    @Volatile private var session = 0UL
    @Volatile private var control = false

    private val _unlockAsk = MutableStateFlow(false)
    /** The computer is locked and offers to unlock with the password it keeps, once a fingerprint here says it is its person. */
    val unlockAsk: StateFlow<Boolean> = _unlockAsk.asStateFlow()
    /** A fingerprint said yes while this computer is open here: a lock again, or a session made again after a while in another app,
     *  unlocks without asking. Closing the screen, opening another computer or a long time away forgets it. */
    private var unlockApproved = false
    /** When the screen went out of view, 0 while it is in view. */
    private var awaySince = 0L
    @Volatile private var lastFrameAt = 0L
    private var attempt = 0
    private var requestJob: Job? = null
    private var tickJob: Job? = null
    private var retryJob: Job? = null
    private var pauseJob: Job? = null
    private var turnJob: Job? = null
    @Volatile private var turnedAt = 0L
    private var lastKeyframeAsk = 0L
    private var lastBytes = 0L
    private val heldButtons = HashSet<Int>()

    private val decoder = ScreenDecoder(
        needKeyframe = { askKeyframe() },
        firstPicture = { main.launch { _picture.value = true; attempt = 0 } },
        failed = { why -> main.launch { fail(why) } },
    )

    val pointerMapper = PointerMapper(prefs.pointerSpeed)

    // ---- What the screen asks for ----------------------------------------------------------

    /** Starts looking at a Mac. Called again for the same one (a rotation, a recomposition), it keeps what runs. */
    fun open(id: String, extend: Boolean = false) {
        pauseJob?.cancel()
        if (peer != id) unlockApproved = false
        val running = _state.value
        if (peer == id && this.extend == extend && (running is ViewerState.Streaming || running is ViewerState.Connecting ||
                running is ViewerState.WaitingForApproval || running is ViewerState.Reconnecting)
        ) return
        shutDown(tell = true)
        this.extend = extend
        peer = id
        attempt = 0
        decoder.reset()
        startTick()
        request()
    }

    /** The person left. The Mac is told and stops sharing. */
    fun close() {
        pauseJob?.cancel()
        unlockApproved = false
        shutDown(tell = true)
        peer = null
        _state.value = ViewerState.Idle
    }

    /**
     * The device was set inactive, or this phone was: no picture comes through any more, so the window goes as if it was stopped there,
     * and nothing tries again. Nothing is sent, the core would refuse it.
     */
    fun endFor(id: String) {
        if (peer != id) return
        pauseJob?.cancel()
        shutDown(tell = false)
        _state.value = ViewerState.Ended(Outcome.StoppedByMac)
    }

    /** The screen is not in front. A short visit to another app keeps the session; a long one ends it. */
    fun pause() {
        pauseJob?.cancel()
        awaySince = SystemClock.elapsedRealtime()
        pauseJob = main.launch {
            delay(PAUSE_LIMIT_MS)
            val id = peer ?: return@launch
            shutDown(tell = true)
            peer = id
            _state.value = ViewerState.Idle
        }
    }

    fun resume() {
        pauseJob?.cancel()
        // Long enough away that someone else may hold the phone now: the next unlock asks again.
        if (awaySince != 0L && SystemClock.elapsedRealtime() - awaySince > UNLOCK_AWAY_MS) unlockApproved = false
        awaySince = 0L
        val id = peer
        if (id != null && _state.value == ViewerState.Idle) open(id, extend)
    }

    /** After a "no", a stop on the Mac or a lost connection: once more, from the start. */
    fun retry() {
        val id = peer ?: return
        val again = extend
        shutDown(tell = true)
        peer = null
        open(id, again)
    }

    fun setSurface(surface: Surface?) = decoder.setSurface(surface)

    // ---- Input ---------------------------------------------------------------------------------

    val canControl: Boolean get() = control

    fun send(input: TandemMediaInput) {
        val current = session
        if (current == 0UL || !control) return
        when (input) {
            is TandemMediaInput.Button -> if (input.down) heldButtons += input.button.toInt() else heldButtons -= input.button.toInt()
            else -> Unit
        }
        runCatching { host.engine?.mediaSendInput(current, input) }
    }

    var directTouch: Boolean
        get() = prefs.directTouch
        set(value) {
            prefs.directTouch = value
        }

    // ---- Requests and retries --------------------------------------------------------------

    private fun request() {
        val id = peer ?: return
        val engine = host.engine
        if (engine == null) {
            scheduleRetry()
            return
        }
        _state.value = if (attempt > 0) ViewerState.Reconnecting(attempt) else ViewerState.Connecting
        _picture.value = false
        decoder.announceAgain()
        _info.value = null
        control = false
        try {
            session = engine.mediaRequest(id, want())
        } catch (e: Exception) {
            Log.w(TAG, "request failed", e)
            session = 0UL
            scheduleRetry()
            return
        }
        val mine = session
        requestJob?.cancel()
        requestJob = main.launch {
            delay(WAITING_AFTER_MS)
            if (session == mine && _state.value is ViewerState.Connecting) _state.value = ViewerState.WaitingForApproval
        }
    }

    private fun want(): TandemMediaWant {
        val metrics = context.resources.displayMetrics
        val long = maxOf(metrics.widthPixels, metrics.heightPixels)
        val short = minOf(metrics.widthPixels, metrics.heightPixels)
        val unmetered = isUnmetered()
        if (extend) {
            // A screen of its own, as many pixels as this one has, so every pixel of the phone is one of the other computer. It stands the way
            // the phone is held when the computer turns it along (see `turned`), and lies down when it cannot. What the link cannot carry comes
            // off the rate afterwards, not off the size, which cannot change under the person's hands.
            val (width, height) = extendSize()
            return TandemMediaWant(
                kind = TandemMediaKind.SCREEN,
                codecs = listOf(TandemMediaCodec.H264),
                maxWidth = width.toUInt(),
                maxHeight = height.toUInt(),
                maxFps = if (unmetered) 60u else 30u,
                maxBitrate = 0u,
                control = true,
                facing = TandemMediaFacing.ANY,
                extend = true,
            )
        }
        val width = (long * 1.25f).toInt().coerceIn(1280, if (unmetered) 2560 else 1920)
        val height = (short * 1.25f).toInt().coerceIn(720, if (unmetered) 1600 else 1200)
        val bitrate = SessionPolicy.maxBitrate(if (unmetered) 12_000_000 else 4_000_000, attempt)
        return TandemMediaWant(
            kind = TandemMediaKind.SCREEN,
            codecs = listOf(TandemMediaCodec.H264),
            maxWidth = width.toUInt(),
            maxHeight = height.toUInt(),
            maxFps = if (unmetered) 60u else 30u,
            maxBitrate = bitrate.toUInt(),
            control = true,
            facing = TandemMediaFacing.ANY,
            extend = false,
        )
    }

    /** The computer turns the screen it made for this phone along with the phone. */
    val turns: Boolean
        get() = extend && peer.let { id -> host.devices.value.firstOrNull { it.id == id }?.caps?.contains(SessionPolicy.TURN_CAP) == true }

    private fun extendSize(): Pair<Int, Int> {
        val real = (context.getSystemService(Context.WINDOW_SERVICE) as android.view.WindowManager).maximumWindowMetrics.bounds
        return SessionPolicy.extendSize(real.width(), real.height(), turns)
    }

    /**
     * The screen was built again, which is what a turn of the phone does. A computer that turns its screen along is asked for the new shape,
     * a moment later, so a phone turned there and back again asks nothing.
     */
    fun turned() {
        if (!turns) return
        turnJob?.cancel()
        turnJob = main.launch {
            delay(TURN_SETTLE_MS)
            askTurn()
        }
    }

    /** Lately turned, so a movement that the turn was is not taken for the phone being put somewhere else. */
    fun turnedLately(): Boolean = SystemClock.elapsedRealtime() - turnedAt < TURN_MOVE_MS

    private fun askTurn() {
        val current = session
        val shown = _info.value ?: return
        if (current == 0UL || !turns) return
        val (width, height) = extendSize()
        if (!SessionPolicy.needsTurn(shown.width, shown.height, width, height)) return
        turnedAt = SystemClock.elapsedRealtime()
        runCatching { host.engine?.mediaResize(current, TandemMediaResize(width.toUInt(), height.toUInt(), 0u, 0u)) }
            .onFailure { Log.w(TAG, "the turn was not asked for", it) }
    }

    private fun isUnmetered(): Boolean {
        val manager = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return true
        val caps = manager.getNetworkCapabilities(manager.activeNetwork) ?: return true
        return caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
    }

    /** A new try, after a pause that grows, and once the Mac can be reached again. */
    private fun scheduleRetry() {
        val id = peer ?: return
        attempt++
        if (attempt > SessionPolicy.MAX_ATTEMPTS) {
            session = 0UL
            _state.value = ViewerState.Lost
            return
        }
        _state.value = ViewerState.Reconnecting(attempt)
        retryJob?.cancel()
        retryJob = main.launch {
            delay(SessionPolicy.retryDelayMs(attempt))
            // No use asking a Mac that is not there. The wait is part of the try: a Mac that does not come back within
            // a minute counts as one that failed.
            val online = withTimeoutOrNull(ONLINE_WAIT_MS) {
                host.devices.first { list -> list.firstOrNull { it.id == id }?.online == true }
            }
            if (peer != id) return@launch
            if (online == null) scheduleRetry() else request()
        }
    }

    private fun fail(why: String) {
        Log.w(TAG, "decoder gave up: $why")
        val current = session
        session = 0UL
        if (current != 0UL) runCatching { host.engine?.mediaStop(current) }
        _state.value = ViewerState.DecoderFailed(why)
    }

    /** Stops what runs. [tell] sends the stop to the Mac, which is what makes the indicator there go away. */
    private fun shutDown(tell: Boolean) {
        requestJob?.cancel()
        retryJob?.cancel()
        tickJob?.cancel()
        turnJob?.cancel()
        val current = session
        session = 0UL
        control = false
        if (current != 0UL && tell) {
            // A button that is held must not stay held on the Mac when the viewer goes.
            for (button in heldButtons) runCatching { host.engine?.mediaSendInput(current, TandemMediaInput.Button(button.toUByte(), false, 1u)) }
            runCatching { host.engine?.mediaStop(current) }
        }
        heldButtons.clear()
        pointerMapper.reset()
        _unlockAsk.value = false
        _picture.value = false
        _stalled.value = false
        _info.value = null
    }

    /** The fingerprint said yes. */
    fun unlockConfirmed() {
        _unlockAsk.value = false
        unlockApproved = true
        send(TandemMediaInput.Unlock)
    }

    /** No fingerprint: the lock screen is there to type on, as without this. */
    fun unlockDeclined() {
        _unlockAsk.value = false
    }

    // ---- From the core ------------------------------------------------------------------------

    override fun onAccepted(session: ULong, accept: TandemMediaAccept) {
        main.launch {
            if (session != this@ScreenViewer.session) return@launch
            requestJob?.cancel()
            control = accept.control
            _info.value = StreamInfo(accept.width.toInt(), accept.height.toInt(), accept.fps.toInt(), accept.bitrate.toInt(), accept.control)
            lastFrameAt = SystemClock.elapsedRealtime()
            _state.value = ViewerState.Streaming
            // Turned while the computer was still asking its person: the screen it made stands the old way.
            askTurn()
        }
    }

    override fun onUpdate(session: ULong, update: TandemMediaUpdate) {
        main.launch {
            if (session != this@ScreenViewer.session) return@launch
            update.control?.let { control = it }
            when (update.unlock) {
                true -> if (unlockApproved) send(TandemMediaInput.Unlock) else _unlockAsk.value = true
                false -> _unlockAsk.value = false
                null -> Unit
            }
            val old = _info.value ?: return@launch
            _info.value = old.copy(
                width = update.width?.toInt() ?: old.width,
                height = update.height?.toInt() ?: old.height,
                fps = update.fps?.takeIf { it > 0u }?.toInt() ?: old.fps,
                control = update.control ?: old.control,
            )
            // Turned back while the computer was still making the first turn: its new shape is already the wrong way.
            askTurn()
        }
    }

    override fun onFrame(session: ULong, ptsUs: ULong, keyframe: Boolean, discontinuity: Boolean, data: ByteArray) {
        if (session != this.session) return
        val now = SystemClock.elapsedRealtime()
        lastFrameAt = now
        decoder.queue(VideoFrame(ptsUs.toLong(), keyframe, discontinuity, data, now))
    }

    override fun onEnded(session: ULong, reason: TandemMediaEnd) {
        main.launch {
            if (session != this@ScreenViewer.session) return@launch
            this@ScreenViewer.session = 0UL
            control = false
            requestJob?.cancel()
            val outcome = SessionPolicy.outcome(reason)
            Log.i(TAG, "session ended: $reason -> $outcome")
            if (outcome == Outcome.Retry) {
                scheduleRetry()
            } else {
                tickJob?.cancel()
                _state.value = ViewerState.Ended(outcome)
            }
        }
    }

    // ---- Keyframes and the numbers -------------------------------------------------------------

    private fun askKeyframe() {
        val current = session
        if (current == 0UL) return
        val now = SystemClock.elapsedRealtime()
        if (now - lastKeyframeAsk < 250) return
        lastKeyframeAsk = now
        runCatching { host.engine?.mediaRequestKeyframe(current) }
    }

    private fun startTick() {
        tickJob?.cancel()
        tickJob = main.launch {
            while (true) {
                delay(1000)
                val now = SystemClock.elapsedRealtime()
                val current = session
                val engine = host.engine
                val decoderStats = decoder.stats()
                val core = if (current != 0UL) engine?.mediaStats(current) else null
                val received = decoderStats.bytesIn
                val bps = if (lastBytes in 1..received) (received - lastBytes) * 8 else 0
                lastBytes = received
                _stats.value = ViewStats(decoderStats, core, bps, core?.rttMs?.toInt())
                if (_state.value == ViewerState.Streaming) {
                    val quiet = now - lastFrameAt
                    // A still screen is repeated by the Mac about once a second, so a longer silence is not stillness.
                    if (quiet > NUDGE_MS) askKeyframe()
                    _stalled.value = quiet > STALL_MS
                } else {
                    _stalled.value = false
                }
            }
        }
    }

    private companion object {
        const val TAG = "ScreenViewer"
        // A device that does not ask takes a few seconds as well, and this end cannot tell the two apart: only after this long is a question likely.
        const val WAITING_AFTER_MS = 8000L
        const val ONLINE_WAIT_MS = 60_000L
        const val PAUSE_LIMIT_MS = 20_000L
        const val UNLOCK_AWAY_MS = 5 * 60_000L
        const val NUDGE_MS = 2500L
        const val STALL_MS = 4000L
        const val TURN_SETTLE_MS = 300L

        /** A little longer than `MoveWatcher` waits for a phone to lie still, after a turn in the hand. */
        const val TURN_MOVE_MS = 4000L
    }
}

/** Small things the viewer remembers. Not in the shared preferences of the app: nothing else reads them. */
class ScreenPrefs(context: Context) {
    private val store = context.getSharedPreferences("screen_viewer", Context.MODE_PRIVATE)

    var directTouch: Boolean
        get() = store.getBoolean("direct_touch", false)
        set(value) = store.edit().putBoolean("direct_touch", value).apply()

    var pointerSpeed: Float
        get() = store.getFloat("pointer_speed", 1f)
        set(value) = store.edit().putFloat("pointer_speed", value).apply()
}
