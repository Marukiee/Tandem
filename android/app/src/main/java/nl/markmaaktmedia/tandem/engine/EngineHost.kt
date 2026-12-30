package nl.markmaaktmedia.tandem.engine

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.PersistableBundle
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.withContext
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import nl.markmaaktmedia.tandem.BuildConfig
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.data.TandemPrefs
import uniffi.tandem_core.TandemCaptureWhy
import uniffi.tandem_core.TandemConfig
import uniffi.tandem_core.TandemDevice
import uniffi.tandem_core.TandemEngine
import uniffi.tandem_core.TandemEvent
import uniffi.tandem_core.TandemEventSink
import uniffi.tandem_core.TandemOutgoingFile
import uniffi.tandem_core.TandemPlatform
import uniffi.tandem_core.TandemShareOrigin
import uniffi.tandem_core.TandemStatus
import uniffi.tandem_core.tandemInitLogging
import java.io.File
import nl.markmaaktmedia.tandem.graph

/** A set of files that go over together (one offer): how many there are and how many are done, so a screen can say "5 of 23" and not only what runs now. */
data class TransferBatch(
    val key: String,
    val peer: String,
    val incoming: Boolean,
    val total: Int,
    val done: Int = 0,
    val updatedAt: Long = System.currentTimeMillis(),
)

/** What a send came to: the devices it went to now, and the devices it waits for in the queue (P3). It is not "sent" for those. */
data class SendResult(val sent: Int = 0, val queued: Int = 0, val cancelled: Boolean = false) {
    companion object {
        /** The person said Cancel at the question about room. */
        val CANCELLED = SendResult(cancelled = true)
    }
}

data class TransferItem(
    val id: String,
    val peer: String,
    val name: String,
    val done: Long,
    val total: Long,
    val incoming: Boolean,
    val state: State,
    val location: String? = null,
    val error: String? = null,
    val speed: Double = 0.0,
    val updatedAt: Long = System.currentTimeMillis(),
    /** Where a file that was sent came from on this phone, as far as it can still be reached. */
    val source: String? = null,
) {
    enum class State { Active, Done, Failed }

    val fraction: Float get() = if (total <= 0) (if (state == State.Done) 1f else 0f) else (done.toFloat() / total).coerceIn(0f, 1f)
}

sealed interface EngineState {
    data object Stopped : EngineState
    data object Starting : EngineState
    data object Running : EngineState
    data class Failed(val reason: String) : EngineState
}

/**
 * Owns the Rust engine for the whole process and turns its events into state the
 * screens can collect. The foreground service keeps the process alive; the screens
 * come and go.
 */
class EngineHost(
    private val context: Context,
    private val prefs: TandemPrefs,
    private val scope: CoroutineScope,
) {
    private val _state = MutableStateFlow<EngineState>(EngineState.Stopped)
    val state: StateFlow<EngineState> = _state.asStateFlow()

    private val _devices = MutableStateFlow<List<TandemDevice>>(emptyList())
    val devices: StateFlow<List<TandemDevice>> = _devices.asStateFlow()

    private val _selfInactive = MutableStateFlow(false)

    /** This phone is set inactive for the circle: nothing goes to or from the other devices but ringing (see Inactive.kt). */
    val selfInactive: StateFlow<Boolean> = _selfInactive.asStateFlow()

    private val _healthRecords = MutableStateFlow<List<uniffi.tandem_core.TandemHealthRecord>>(emptyList())
    val healthRecords: StateFlow<List<uniffi.tandem_core.TandemHealthRecord>> = _healthRecords.asStateFlow()

    // The history of what was sent and received outlives the app: it is read back at start, so an
    // update (which restarts the app) no longer empties the Shared tab.
    private val historyFile = File(context.filesDir, "transfers.json")
    private val _transfers = MutableStateFlow(loadHistory())
    val transfers: StateFlow<List<TransferItem>> = _transfers.asStateFlow()
    private val _batches = MutableStateFlow<Map<String, TransferBatch>>(emptyMap())
    val batches: StateFlow<Map<String, TransferBatch>> = _batches.asStateFlow()

    private fun batchStarted(offer: ULong, peer: String, incoming: Boolean, total: Int) {
        if (total < 2) return
        val key = "$offer-${if (incoming) "in" else "out"}"
        _batches.update { it + (key to TransferBatch(key, peer, incoming, total)) }
        // A set that never starts (refused on the other side) goes after the wait for an answer.
        dropIdleBatchesLater(peer, STALE_BATCH_MS)
    }

    private fun batchProgressed(offer: ULong, incoming: Boolean) {
        val key = "$offer-${if (incoming) "in" else "out"}"
        _batches.update { map ->
            val batch = map[key] ?: return@update map
            val next = batch.copy(done = batch.done + 1, updatedAt = System.currentTimeMillis())
            if (next.done >= next.total) map - key else map + (key to next)
        }
    }

    /** A batch nobody finished (it was cancelled, or the other device went away) does not stay on the screen for ever. */
    fun dropStaleBatches() {
        val old = System.currentTimeMillis() - STALE_BATCH_MS
        _batches.update { map -> map.filterValues { it.updatedAt >= old || transfers.value.any { t -> t.state == TransferItem.State.Active && t.peer == it.peer } } }
    }

    /**
     * Looks again at the sets of [peer] after [afterMs]: one with nothing of it running any more and nothing new for that long is over,
     * also when a file of it never counted as done (skipped, refused or failed on the other side). Before, this was only looked at while
     * something was running, so the last set stayed on the card of its device ("Sending file 2 of 2", seen 2026-11-14).
     */
    private fun dropIdleBatchesLater(peer: String, afterMs: Long) {
        scope.launch {
            kotlinx.coroutines.delay(afterMs + 500)
            val quiet = System.currentTimeMillis() - afterMs
            _batches.update { map ->
                map.filterValues { b ->
                    b.peer != peer || b.updatedAt > quiet || transfers.value.any { t -> t.state == TransferItem.State.Active && t.peer == b.peer }
                }
            }
        }
    }

    init {
        @OptIn(kotlinx.coroutines.FlowPreview::class)
        scope.launch(Dispatchers.IO) {
            _transfers.drop(1).debounce(600).collect { saveHistory(it) }
        }
    }

    private fun loadHistory(): List<TransferItem> = runCatching {
        val array = org.json.JSONArray(historyFile.takeIf { it.exists() }?.readText() ?: return@runCatching emptyList())
        (0 until array.length()).map { array.getJSONObject(it) }.map { o ->
            TransferItem(
                id = o.getString("id"), peer = o.getString("peer"), name = o.getString("name"),
                done = o.optLong("size"), total = o.optLong("size"), incoming = o.getBoolean("incoming"),
                state = if (o.optBoolean("failed")) TransferItem.State.Failed else TransferItem.State.Done,
                location = o.optString("location").ifEmpty { null }, error = o.optString("error").ifEmpty { null },
                updatedAt = o.optLong("at"), source = o.optString("source").ifEmpty { null },
            )
        }
    }.getOrDefault(emptyList())

    /** Only what has finished: a transfer that was running when the app stopped cannot be picked up as it was. */
    private fun saveHistory(list: List<TransferItem>) {
        runCatching {
            val array = org.json.JSONArray()
            list.filter { it.state != TransferItem.State.Active }.take(60).forEach {
                array.put(
                    org.json.JSONObject().put("id", it.id).put("peer", it.peer).put("name", it.name).put("size", it.total)
                        .put("incoming", it.incoming).put("failed", it.state == TransferItem.State.Failed)
                        .put("location", it.location ?: "").put("error", it.error ?: "").put("at", it.updatedAt)
                        .put("source", it.source ?: ""),
                )
            }
            historyFile.writeText(array.toString())
        }
    }

    private val _events = MutableSharedFlow<TandemEvent>(extraBufferCapacity = 512)

    // Progress comes many times a second and only its newest word matters: on its own flow that keeps the latest, so a slow
    // collector never fills the room the other events need and makes them drop.
    private val _progress = MutableSharedFlow<TandemEvent>(extraBufferCapacity = 64, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    val events: Flow<TandemEvent> = merge(_events, _progress)

    private val _removed = MutableStateFlow(false)

    @Volatile
    var engine: TandemEngine? = null
        private set

    /** Where the Mac's sound goes. Set before the engine starts; the engine hands it every packet. */
    @Volatile
    var audioSink: uniffi.tandem_core.TandemAudioSink? = null

    /** Where the frames of a Mac's screen go. Set before the engine starts, like the audio sink. */
    @Volatile
    var mediaViewer: uniffi.tandem_core.TandemMediaViewer? = null

    /** The question before sending files to a device with too little free space (P5). */
    val spaceAsker = SpaceAsker(scope)

    /** Incoming transfers that stopped halfway, waiting on Go on or Throw away (P2). */
    val halfway = HalfwayTransfers(context, this, scope)

    /** What runs, waits for a yes, waits in the queue or failed, in and out (P3b). */
    val underway = UnderwayTransfers(context, this, scope)

    val myId: String get() = engine?.id().orEmpty()
    val myName: String get() = engine?.name().orEmpty()

    /** What this phone is, the same on every backup, so a reset phone finds itself again in one. */
    val backupModel: String get() = "${Build.MANUFACTURER} ${Build.MODEL}".trim()

    /** This phone's part of a backup of all devices: what it is and its settings, never its identity or pairings. */
    suspend fun backupEntry(): org.json.JSONObject = nl.markmaaktmedia.tandem.data.Backup.entry(
        myId, myName.ifEmpty { prefs.deviceName.first() ?: defaultName() }, backupModel,
        nl.markmaaktmedia.tandem.ui.screens.settings.appLanguage(), prefs.settingsJson(),
    )

    /**
     * Asks the connected devices for their settings and waits for them, four seconds at most: one older than this never answers.
     * Returns what came, and the names of the devices that are not in it.
     */
    suspend fun collectBackup(): Pair<List<String>, List<String>> {
        val all = _devices.value
        val offline = all.filter { !reachable(it) }.map { it.name }
        val online = all.filter { reachable(it) }
        val engine = engine
        if (engine == null || online.isEmpty()) return emptyList<String>() to offline
        val ask = kotlin.random.Random.nextLong(1, Long.MAX_VALUE).toULong()
        val parts = java.util.concurrent.ConcurrentHashMap<String, String>()
        kotlinx.coroutines.coroutineScope {
            val listening = launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) {
                events.collect { e -> if (e is TandemEvent.BackupPart && e.id == ask) parts[e.from] = e.settings }
            }
            val reached = runCatching { engine.askBackup(online.map { it.id }, ask) }.getOrDefault(emptyList())
            kotlinx.coroutines.withTimeoutOrNull(4_000) { while (parts.size < reached.size) kotlinx.coroutines.delay(100) }
            listening.cancel()
        }
        val silent = online.filter { !parts.containsKey(it.id) }.map { it.name }
        return parts.values.toList() to offline + silent
    }

    fun start() {
        if (_state.value == EngineState.Starting || _state.value == EngineState.Running) return
        _state.value = EngineState.Starting
        scope.launch(Dispatchers.IO) {
            try {
                tandemInitLogging(BuildConfig.DEBUG)
                val name = prefs.deviceName.first() ?: defaultName()
                val config = TandemConfig(
                    dataDir = File(context.filesDir, "tandem").apply { mkdirs() }.absolutePath,
                    deviceName = name,
                    platform = TandemPlatform.ANDROID,
                    model = Build.MODEL,
                    appVersion = BuildConfig.VERSION_NAME,
                    port = 47820.toUShort(),
                    enableMdns = true,
                    caps = listOf("clipboard", "share", "notify", "call", "input", "battery", "hotspot", "screenshot", "media", "capture", "screen.view", "screen.extend.view", "side.listen", "pointer.in", "pointer.ping", "ring", "wifi.share", "wifi.join", "focus.share", "focus.follow", "audio.play", "audio.send", "audio.mic") +
                        nl.markmaaktmedia.tandem.live.LiveShare.caps(context) + nl.markmaaktmedia.tandem.messages.SmsBridge.caps(context),
                )
                val started = TandemEngine.start(config, AndroidVault(context), AndroidFiles(context), Sink())
                engine = started
                // The traffic log asks the app what it knows only as it closes a line, from work the engine does anyway: no receiver, no timer.
                started.setTrafficContextSource(TrafficContext(context))
                started.setTrafficMirror(context.getExternalFilesDir("traffic")?.absolutePath.orEmpty())
                tellMetered()
                screenChanged(context.getSystemService(android.os.PowerManager::class.java)?.isInteractive != false)
                audioSink?.let { started.setAudioSink(it) }
                mediaViewer?.let { started.setMediaViewer(it) }
                // This app shows the queue (P3b), so files sent to a device that is away may wait for it.
                started.setQueueOffline(true)
                _state.value = EngineState.Running
                refreshDevices()
                refreshHealth()
                halfway.refresh()
                underway.refresh()
            } catch (e: Exception) {
                Log.e(TAG, "engine failed to start", e)
                _state.value = EngineState.Failed(e.message ?: e.toString())
            }
        }
    }

    fun stop() {
        val current = engine ?: return
        engine = null
        _state.value = EngineState.Stopped
        scope.launch(Dispatchers.IO) { runCatching { current.shutdown() }; runCatching { current.close() } }
    }

    fun refreshHealth() {
        engine?.let { _healthRecords.value = it.healthRecords() }
    }

    fun refreshDevices() {
        engine?.let {
            // First, so whoever reads the new list also reads whether this phone is inactive. The list may not change when only that does.
            _selfInactive.value = it.isInactive(it.id())
            _devices.value = inKeptOrder(it.devices()) + listOfNotNull(demoDevice)
        }
    }

    /**
     * The devices in the order they had before, from one start to the next. The core puts the connected ones first, and at a start
     * they connect one by one, so every row jumped about (2026-11-25). A new device goes at the end, a removed one leaves the order.
     */
    private fun inKeptOrder(devices: List<TandemDevice>): List<TandemDevice> {
        val store = context.getSharedPreferences("device_order", Context.MODE_PRIVATE)
        val kept = store.getString("order", "").orEmpty().split(',').filter { it.isNotEmpty() }
        val present = devices.map { it.id }.toSet()
        val order = kept.filter { it in present }.toMutableList()
        devices.forEach { if (it.id !in order) order += it.id }
        if (order != kept) store.edit().putString("order", order.joinToString(",")).apply()
        val rank = order.withIndex().associate { it.value to it.index }
        return devices.sortedBy { rank[it.id] ?: Int.MAX_VALUE }
    }

    /** A made-up computer to look at its page without pairing one. Only in builds for testing; gone when the app restarts. */
    private var demoDevice: TandemDevice? = null

    fun showDemoDevice() {
        if (!nl.markmaaktmedia.tandem.BuildConfig.DEBUG) return
        demoDevice = TandemDevice(
            id = "demo-mac", name = "MacBook Pro", platform = uniffi.tandem_core.TandemPlatform.MAC_OS, online = true,
            route = uniffi.tandem_core.TandemRoute.LAN, rttMs = 17u,
            status = uniffi.tandem_core.TandemStatus(
                battery = uniffi.tandem_core.TandemBattery(level = 80u, charging = false, powerSave = false),
                network = uniffi.tandem_core.TandemNetwork(kind = uniffi.tandem_core.TandemNetKind.WIFI, ssid = null, metered = false, roaming = false, signal = null),
                hotspot = null, dnd = null, locked = null, freeStorage = null, asleep = null, wakeMac = null, muted = false,
            ),
            appVersion = "0.3.32", caps = listOf("media"), vouchedByRemoved = false, clipboardEnabled = true, autoAccept = false,
            notificationsEnabled = true, ble = false, features = emptyList(),
        )
        context.graph.media.showDemo("demo-mac")
        refreshDevices()
    }

    fun device(id: String): TandemDevice? = _devices.value.firstOrNull { it.id == id }

    private fun defaultName(): String {
        val user = runCatching { Settings.Global.getString(context.contentResolver, "device_name") }.getOrNull()
        return user?.takeIf { it.isNotBlank() } ?: Build.MODEL
    }

    // ---- Events ---------------------------------------------------------------

    private inner class Sink : TandemEventSink {
        override fun onEvent(event: TandemEvent) {
            // An exception here becomes a panic in the core that ends the one task handing events to the app: nothing would arrive again
            // until Tandem restarts. Only the kind of event and of the exception and where it was thrown are logged: the event and the
            // message of an exception can hold what the person copied or was sent.
            try {
                handle(event)
            } catch (e: Throwable) {
                val where = e.stackTrace.take(6).joinToString(" < ") { "${it.fileName}:${it.lineNumber}" }
                Log.e(TAG, "handling ${event::class.java.simpleName} failed: ${e::class.java.simpleName} at $where")
            }
            if (event is TandemEvent.Progress) {
                _progress.tryEmit(event)
            } else if (!_events.tryEmit(event)) {
                // Full means a collector is far behind: wait for room instead of losing the event.
                scope.launch { _events.emit(event) }
            }
        }
    }

    private fun handle(event: TandemEvent) {
        if (event is TandemEvent.Disconnected) context.graph.pointerIn.deviceGone(event.id)
        when (event) {
            is TandemEvent.DevicesChanged, is TandemEvent.Connected, is TandemEvent.Disconnected,
            is TandemEvent.CircleChanged, is TandemEvent.Paired -> {
                refreshDevices()
                // The sender is here again: Go on may work now.
                if (event is TandemEvent.Connected) halfway.refresh()
                if (event is TandemEvent.Connected || event is TandemEvent.Disconnected) underway.refresh(soon = true)
            }

            // The queue moved an offer (it went out, or came back in the queue) without anything else saying so.
            is TandemEvent.TransfersChanged -> underway.refresh()

            is TandemEvent.HealthChanged -> refreshHealth()

            is TandemEvent.RemovedFromCircle -> _removed.value = true

            // Another device named this phone (R-I33): kept as its own name, or the next start would bring the old one back.
            is TandemEvent.SelfRenamed -> scope.launch { prefs.setDeviceName(event.name) }

            is TandemEvent.PointerShare -> context.graph.pointerIn.onShare(event.from, event.msg)
            is TandemEvent.Input -> context.graph.pointerIn.onInput(event.from, event.input)

            is TandemEvent.TailscaleNeeded -> scope.launch(Dispatchers.IO) {
                if (context.graph.prefs.autoTailscale.first()) TailscaleAuto.connect(context)
            }

            is TandemEvent.Clipboard -> {
                applyRemoteClipboard(event.text)
                context.graph.clipHistory.record(event.text, device(event.from)?.name.orEmpty())
            }

            is TandemEvent.ShareText -> {
                // Only a web link opens by itself: another kind could start anything on this phone.
                val web = Uri.parse(event.text).scheme?.lowercase() in setOf("http", "https")
                if (event.open && event.isUrl && web) {
                    openLink(event.text)
                } else {
                    applyRemoteClipboard(event.text)
                }
            }

            is TandemEvent.ShareOffered -> {
                batchStarted(event.offer, event.from, true, event.items.size)
                underway.refresh()
            }
            is TandemEvent.Progress -> {
                updateTransfer(event)
                underway.refresh(soon = true)
            }
            is TandemEvent.Finished -> {
                underway.refresh()
                if (!event.incoming) AndroidFiles.finished(event.offer, event.index.toInt(), event.peer, event.error)
                finishTransfer(event)
                batchProgressed(event.offer, event.incoming)
                dropIdleBatchesLater(event.peer, IDLE_BATCH_MS)
            }
            else -> Unit
        }
    }

    /**
     * Android refuses to start a screen from the background without permission to draw over apps, and says nothing.
     * So with the app out of sight it goes through BackgroundStart, and without that permission the link waits in a notification
     * and on the clipboard. A browser is another app, so whether it came up is not known: with the permission it counts as opened.
     */
    private fun openLink(url: String) {
        val view = android.content.Intent(android.content.Intent.ACTION_VIEW, Uri.parse(url))
            .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)
        if (context.graph.live.inForeground) {
            if (runCatching { context.startActivity(view) }.isSuccess) return
        }
        BackgroundStart.open(context, view, opened = { true }) { linkWaits(url, view) }
    }

    private fun linkWaits(url: String, view: android.content.Intent) {
        applyRemoteClipboard(url)
        if (!Channels.canPost(context)) return
        context.getSystemService(android.app.NotificationManager::class.java).notify(
            url.hashCode(),
            androidx.core.app.NotificationCompat.Builder(context, Channels.INCOMING)
                .setSmallIcon(nl.markmaaktmedia.tandem.R.drawable.ic_stat_tandem)
                .setContentTitle(context.getString(nl.markmaaktmedia.tandem.R.string.link_waiting_title))
                .setContentText(context.getString(nl.markmaaktmedia.tandem.R.string.link_waiting_text, url))
                .setContentIntent(android.app.PendingIntent.getActivity(context, url.hashCode(), view, android.app.PendingIntent.FLAG_IMMUTABLE))
                .setAutoCancel(true)
                .build(),
        )
    }

    private fun applyRemoteClipboard(text: String) {
        val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val fitting = fitForClipboard(text)
        manager.setPrimaryClip(ClipData.newPlainText("Tandem", fitting))
        lastRemoteClip = fitting
        nl.markmaaktmedia.tandem.share.ClipboardPictures.movedOn()
    }

    /** A code from a message on another phone. Marked as sensitive, so a keyboard or the clipboard preview does not show it. */
    fun putCode(code: String) {
        val clip = ClipData.newPlainText("Tandem", code)
        clip.description.extras = android.os.PersistableBundle().apply { putBoolean(android.content.ClipDescription.EXTRA_IS_SENSITIVE, true) }
        lastRemoteClip = code
        (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(clip)
        nl.markmaaktmedia.tandem.share.ClipboardPictures.movedOn()
    }

    /** Text from another device that was put on the clipboard somewhere else in the app: the Shizuku watcher must not send it back. */
    fun noteRemoteClip(text: String) {
        lastRemoteClip = text
    }

    /** The text we just wrote to the clipboard ourselves, so we do not send it back. */
    @Volatile
    var lastRemoteClip: String? = null
        private set

    private fun key(offer: ULong, index: UInt, incoming: Boolean) = "$offer-$index-${if (incoming) "in" else "out"}"

    private fun updateTransfer(e: TandemEvent.Progress) {
        val id = key(e.offer, e.index, e.incoming)
        val now = System.currentTimeMillis()
        _transfers.update { list ->
            val existing = list.firstOrNull { it.id == id }
            // The last word of progress can come just after the end: it must not make a finished file look busy again forever.
            if (existing != null && existing.state != TransferItem.State.Active) return@update list
            val done = e.done.toLong()
            val item = if (existing != null) {
                val seconds = (now - existing.updatedAt) / 1000.0
                var speed = existing.speed
                if (seconds > 0.05 && done >= existing.done) {
                    val instant = (done - existing.done) / seconds
                    speed = if (speed == 0.0) instant else speed * 0.7 + instant * 0.3
                }
                existing.copy(done = done, total = e.total.toLong(), state = TransferItem.State.Active, speed = speed, updatedAt = now)
            } else {
                TransferItem(id, e.peer, e.name, done, e.total.toLong(), e.incoming, TransferItem.State.Active, updatedAt = now, source = sourceOf(e.incoming, e.name, e.total.toLong()))
            }
            if (existing != null) list.map { if (it.id == id) item else it } else (listOf(item) + list).take(60)
        }
    }

    private fun finishTransfer(e: TandemEvent.Finished) {
        // A transfer the person threw away ends as cancelled; they chose that, so it gets no row.
        if (e.incoming && e.error == "cancelled" && halfway.swallows(e.offer, e.peer)) return
        val id = key(e.offer, e.index, e.incoming)
        _transfers.update { list ->
            val old = list.firstOrNull { it.id == id }
            val item = (old ?: TransferItem(id, e.peer, e.name, e.size.toLong(), e.size.toLong(), e.incoming, TransferItem.State.Done)).copy(
                state = if (e.error == null) TransferItem.State.Done else TransferItem.State.Failed,
                error = e.error,
                location = e.location,
                source = old?.source ?: sourceOf(e.incoming, e.name, e.size.toLong()),
                done = if (e.error == null) maxOf(e.size.toLong(), old?.total ?: 0) else old?.done ?: 0,
                total = maxOf(e.size.toLong(), old?.total ?: 0),
                speed = 0.0,
                updatedAt = System.currentTimeMillis(),
            )
            if (old != null) list.map { if (it.id == id) item else it } else (listOf(item) + list).take(60)
        }
    }

    /** Takes one finished transfer off the list. The file itself stays where it is. */
    fun removeTransfer(id: String) {
        _transfers.update { list -> list.filterNot { it.id == id && it.state != TransferItem.State.Active } }
    }

    fun clearFinishedTransfers() {
        _transfers.update { list -> list.filter { it.state == TransferItem.State.Active } }
    }

    // ---- Actions --------------------------------------------------------------

    /**
     * Sends content shared into the app. Returns how many devices it went to and how many it waits for in the queue (P3), apart, or
     * [SendResult.CANCELLED] when a device is short of space and the person said Cancel. With [askSpace] that question comes first (P5), only for files a person
     * picked: not for a drag, a copy or a screenshot, which the other side refuses by itself if they do not fit.
     *
     * A device that is away gets the offer in the queue, and the files are copied first: the grant of a file of another app does not
     * outlive a restart of this app, and the offer may wait for days. The copy is in the data folder of the core, which cleans it up
     * a day after the offer is over.
     */
    suspend fun sendUris(uris: List<Uri>, chosen: List<String>, origin: TandemShareOrigin, hold: Boolean = true, askSpace: Boolean = false): SendResult {
        val engine = engine ?: return SendResult()
        // An inactive device that is away would get the files in the queue, where they wait for good: it refuses them when it is back.
        val targets = chosen.filterNot { quiet(it) }
        if (uris.isEmpty() || targets.isEmpty()) return SendResult()
        val away = origin.queues() && targets.any { device(it)?.online != true }
        // Opening a file of another app can mean fetching it first (a photo only in the cloud): never on the main thread.
        val files = withContext(Dispatchers.IO) { uris.mapNotNull { describe(it, hold, copy = away) } }
        // What describe copied just now: it is gone again when nothing is sent.
        val copies = files.map { it.source }.filter { isQueueCopy(it) }
        if (files.isEmpty()) return SendResult()
        if (askSpace && origin == TandemShareOrigin.Files) {
            val short = withContext(Dispatchers.IO) { runCatching { engine.shortOfSpace(targets, files) }.getOrDefault(emptyList()) }
            if (short.isNotEmpty() && !spaceAsker.ask(short.map { device(it)?.name ?: it })) {
                if (hold) AndroidFiles.abandoned(files.map { it.source })
                deleteCopies(copies)
                return SendResult.CANCELLED
            }
        }
        return sendDescribed(engine, files, targets, origin, hold, copies)
    }

    /** Sends files that are already described (the sources of a transfer that failed, for Send again). */
    suspend fun sendOutgoing(files: List<TandemOutgoingFile>, chosen: List<String>, origin: TandemShareOrigin): SendResult {
        val engine = engine ?: return SendResult()
        val targets = chosen.filterNot { quiet(it) }
        if (files.isEmpty() || targets.isEmpty()) return SendResult()
        // To a device that is away the offer waits for days: a file of another app is copied first, as sendUris does, since its grant
        // does not outlive a restart of this app.
        val away = origin.queues() && targets.any { device(it)?.online != true }
        val made = mutableListOf<String>()
        val ready = if (away) {
            withContext(Dispatchers.IO) {
                files.map { file ->
                    val copy = file.source.takeIf { it.startsWith("content://") }?.let { copyForQueue(Uri.parse(it), file.name, file.size.toLong()) }
                    if (copy != null) made += copy
                    if (copy != null) file.copy(source = copy) else file
                }
            }
        } else {
            files
        }
        return sendDescribed(engine, ready, targets, origin, hold = true, copies = made)
    }

    private suspend fun sendDescribed(engine: TandemEngine, files: List<TandemOutgoingFile>, targets: List<String>, origin: TandemShareOrigin, hold: Boolean, copies: List<String> = emptyList()): SendResult {
        val report = try {
            engine.sendFiles(targets, files, origin)
        } catch (e: Exception) {
            if (hold) AndroidFiles.abandoned(files.map { it.source })
            deleteCopies(copies)
            throw e
        }
        // A device in the queue still needs the files: without them a shared file is let go at once and ends as gone when it comes back.
        if (hold) AndroidFiles.offered(report.offer, files.map { it.source }, report.sentTo, report.queued)
        report.sentTo.firstOrNull()?.let { batchStarted(report.offer, it, false, files.size * report.sentTo.size) }
        underway.refresh()
        if (report.queued.isNotEmpty()) {
            // It waits in the queue: no warning that it failed, only where it is.
            val names = report.queued.joinToString(", ") { device(it)?.name ?: context.getString(R.string.halfway_other_device) }
            android.os.Handler(android.os.Looper.getMainLooper()).post {
                android.widget.Toast.makeText(context, context.getString(R.string.queue_waits_toast, names), android.widget.Toast.LENGTH_LONG).show()
            }
        }
        return SendResult(sent = report.sentTo.size, queued = report.queued.size)
    }

    private fun isQueueCopy(path: String) = path.startsWith(File(context.filesDir, "tandem/outgoing").absolutePath + "/")

    /** Removes copies made for a send that did not happen: the core only cleans up files of an offer it knows, a day after it is over. */
    private fun deleteCopies(paths: List<String>) {
        paths.filter { isQueueCopy(it) }.forEach { runCatching { File(it).delete() } }
    }

    /** The kinds of offer that wait for a device that is away (`transfer::queues` in the core): a copy, a capture or a drag belong to a moment. */
    private fun TandemShareOrigin.queues() = when (this) {
        is TandemShareOrigin.Files, is TandemShareOrigin.Screenshot, is TandemShareOrigin.Photo, is TandemShareOrigin.Other -> true
        else -> false
    }

    /** Sends what another device asked for, tagged with its request so it knows what the file answers. */
    suspend fun sendCapture(file: File, mime: String, target: String, request: Long): Boolean {
        val engine = engine ?: return false
        if (quiet(target)) return false
        val outgoing = TandemOutgoingFile(source = file.absolutePath, name = file.name, size = file.length().toULong(), mime = mime)
        return engine.sendFiles(listOf(target), listOf(outgoing), TandemShareOrigin.Capture(request.toULong())).sentTo.isNotEmpty()
    }

    /** Tells the device that asked that there will be no picture, so its waiting screen closes. */
    suspend fun cancelCapture(target: String, request: Long, why: TandemCaptureWhy) {
        runCatching { engine?.cancelCapture(target, request.toULong(), why) }
    }

    /** The sources of the files that were offered, by name and size: the events about them say no more than that. */
    private val outgoingSources = java.util.concurrent.ConcurrentHashMap<String, String>()

    private fun sourceOf(incoming: Boolean, name: String, size: Long): String? =
        if (incoming) null else outgoingSources["$name|$size"]

    private fun describe(uri: Uri, hold: Boolean, copy: Boolean = false): TandemOutgoingFile? {
        val resolver = context.contentResolver
        var name = uri.lastPathSegment?.substringAfterLast('/') ?: "file"
        var size = 0L
        if (uri.scheme == "content") {
            resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) {
                    cursor.getString(0)?.let { name = it }
                    if (!cursor.isNull(1)) size = cursor.getLong(1)
                }
            }
        }
        var source = uri.toString()
        // What the history can still open of a file that was sent: the file of the other app, not the private copy.
        val original = source
        if (hold) {
            runCatching {
                val descriptor = resolver.openFileDescriptor(uri, "r") ?: return@runCatching
                AndroidFiles.hold(source, descriptor)
                if (size <= 0) size = descriptor.statSize.coerceAtLeast(0)
            }.onFailure { Log.w(TAG, "could not open $uri", it) }
        }
        val mime = resolver.getType(uri) ?: "application/octet-stream"
        // A file shared without a name (a picture from some apps) would arrive without an extension and open with nothing.
        if (name.substringAfterLast('.', "").isEmpty()) {
            android.webkit.MimeTypeMap.getSingleton().getExtensionFromMimeType(mime)?.let { name = "$name.$it" }
        }
        if (copy) copyForQueue(uri, name, size)?.let {
            source = it
            // The copy is what is sent from now on: the descriptor of the original would stay open for good.
            if (hold) AndroidFiles.abandoned(listOf(original))
        }
        if (outgoingSources.size > 200) outgoingSources.clear()
        outgoingSources["$name|$size"] = original
        return TandemOutgoingFile(source = source, name = name, size = size.toULong(), mime = mime)
    }

    /**
     * Copies a file for an offer that waits for a device that is away, and returns where the copy is. Null when there is no room for it
     * (the file is then sent from where it is, which works until this app restarts) or the file could not be read.
     */
    private fun copyForQueue(uri: Uri, name: String, size: Long): String? {
        val folder = File(context.filesDir, "tandem/outgoing").apply { mkdirs() }
        if (size > 0 && folder.usableSpace < size + COPY_SPARE) {
            Log.w(TAG, "no room to copy $name for the queue")
            return null
        }
        val copy = File(folder, "${System.currentTimeMillis()}-${name.replace('/', '_')}")
        return try {
            (context.contentResolver.openInputStream(uri) ?: return null).use { input -> copy.outputStream().use { input.copyTo(it, 256 * 1024) } }
            copy.absolutePath
        } catch (e: Exception) {
            Log.w(TAG, "could not copy $name for the queue", e)
            copy.delete()
            null
        }
    }

    /** What is on this phone's clipboard. Android only lets it be read while a window of the app has focus. */
    sealed interface LocalClip {
        data class Text(val text: String) : LocalClip
        /** A picture or files that were copied, as the content they point to. */
        data class Files(val uris: List<Uri>) : LocalClip
    }

    fun readClipboard(): LocalClip? {
        val clip = context.getSystemService(android.content.ClipboardManager::class.java).primaryClip ?: return null
        val uris = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }.filter { it.scheme == "content" || it.scheme == "file" }
        if (uris.isNotEmpty()) return LocalClip.Files(uris)
        return clip.getItemAt(0)?.coerceToText(context)?.toString()?.takeIf { it.isNotBlank() }?.let { LocalClip.Text(it) }
    }

    /** Sends the clipboard as it is: text as text, a picture or files as files that land on the other clipboard. */
    suspend fun sendClipboard(targets: List<String>, clip: LocalClip): Int = when (clip) {
        is LocalClip.Text -> sendClipboard(targets, clip.text)
        is LocalClip.Files -> {
            val size = clip.uris.sumOf { uri ->
                runCatching { context.contentResolver.openAssetFileDescriptor(uri, "r")?.use { it.length } }.getOrNull() ?: 0L
            }
            // The other side takes a clipboard without asking, so only what is small enough; larger goes as files it is asked about.
            sendUris(clip.uris, targets, if (size <= CLIPBOARD_FILES_LIMIT) TandemShareOrigin.Clipboard else TandemShareOrigin.Files).sent
        }
    }

    /** Sends the clipboard to the chosen devices. */
    suspend fun sendClipboard(chosen: List<String>, text: String): Int {
        val engine = engine ?: return 0
        val targets = chosen.filterNot { quiet(it) }
        if (targets.isEmpty()) return 0
        context.graph.clipHistory.record(text, "")
        return engine.sendClipboard(targets, text, isUrl = text.startsWith("http://") || text.startsWith("https://")).size
    }

    fun onLocalClipboard(text: String) {
        if (text == lastRemoteClip) return
        scope.launch(Dispatchers.IO) {
            engine?.clipboardChanged(text, isUrl = text.startsWith("http://") || text.startsWith("https://"))
        }
    }

    /** The screen went on or off: with it off the others check on this phone seldom, so it is not woken every half minute. */
    fun screenChanged(on: Boolean) {
        // The data first: what the core does when the screen goes on depends on it.
        refreshMetered()
        engine?.setQuiet(!on)
    }

    @Volatile private var costly = false

    /**
     * What the core waits on: on mobile data it asks about large files first and does not go looking for a device that has been gone
     * for days. Read again at every callback of the network and when the screen changes, and said to the core only when it differs
     * (a VPN that reconnects shows a moment of a network without mobile data under it, which must not count as free).
     */
    fun refreshMetered() {
        val connectivity = context.getSystemService(android.net.ConnectivityManager::class.java) ?: return
        val capabilities = runCatching { connectivity.getNetworkCapabilities(connectivity.activeNetwork) }.getOrNull()
        val now = NetworkCost.costly(NetworkCost.of(capabilities), costly)
        if (now != costly || !toldMetered) {
            costly = now
            toldMetered = true
            engine?.setMetered(now)
        }
    }

    @Volatile private var toldMetered = false

    private fun tellMetered() {
        // A new engine does not know yet.
        toldMetered = false
        refreshMetered()
    }

    fun pushStatus(status: TandemStatus) {
        val current = engine ?: return
        scope.launch(Dispatchers.IO) { runCatching { current.updateStatus(status) } }
    }

    fun onNetworkChanged() {
        refreshMetered()
        engine?.networkChanged()
        networkMoved.tryEmit(Unit)
    }

    val networkMoved = kotlinx.coroutines.flow.MutableSharedFlow<Unit>(extraBufferCapacity = 1, onBufferOverflow = kotlinx.coroutines.channels.BufferOverflow.DROP_OLDEST)

    companion object {
        /** A set that waits this long for an answer, with nothing running, is not coming. */
        private const val STALE_BATCH_MS = 90_000L
        /** After a file of a set is done, this long with nothing of it running means the set is over. */
        private const val IDLE_BATCH_MS = 15_000L
        private const val TAG = "EngineHost"
        /** What must stay free after a copy for the queue. */
        private const val COPY_SPARE = 200L * 1024 * 1024


        /** The same as on the Mac: what a copy may send by itself. */
        const val CLIPBOARD_FILES_LIMIT = 50L * 1024 * 1024
    }
}
