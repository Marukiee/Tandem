package nl.markmaaktmedia.tandem

import android.app.Application
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import nl.markmaaktmedia.tandem.data.TandemPrefs
import nl.markmaaktmedia.tandem.engine.EngineHost
import nl.markmaaktmedia.tandem.engine.reachable

/** The few things that live as long as the process. */
class Graph(app: Application) {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    val prefs = TandemPrefs(app)
    val host = EngineHost(app, prefs, scope)
    val media = nl.markmaaktmedia.tandem.media.MediaMirror(app, prefs, host, scope)
    val audio = nl.markmaaktmedia.tandem.audio.RemoteAudioPlayer(app, prefs, host, scope).also { host.audioSink = it }
    val live = nl.markmaaktmedia.tandem.live.LiveShare(app, host, scope)

    /** This phone as the next screen of a computer's shared mouse. */
    val pointerIn = nl.markmaaktmedia.tandem.live.PointerIn(app, host, prefs, scope)

    /** Tells the computers when this phone was moved, so one whose mouse goes to it finds its side again. */
    val movedTeller = nl.markmaaktmedia.tandem.live.MovedTeller(app, host, prefs, scope) { appVisible }
    val clipHistory = nl.markmaaktmedia.tandem.data.ClipHistory(app)

    /** The watch, with its own link: it has no network, so it cannot be a device in the circle. */
    val watch = nl.markmaaktmedia.tandem.watch.WatchBridge(app, host, prefs, scope, media.remote)
    val quickShare = nl.markmaaktmedia.tandem.quickshare.QuickShareHost(app, scope) { host.myName }

    /** This phone as an AirPlay speaker. */
    val airplay = nl.markmaaktmedia.tandem.airplay.AirPlayHost(app, scope, { host.myName }, { host.myId })

    /** This phone as the viewer of a Mac's screen. */
    val screen = nl.markmaaktmedia.tandem.screen.ScreenViewer(app, host).also { host.mediaViewer = it }

    /** Picked device icons, hot from the first frame so a list does not flash the default ones. */
    val deviceIcons: kotlinx.coroutines.flow.StateFlow<Map<String, String>> = prefs.deviceIcons.stateIn(
        scope, SharingStarted.Eagerly, runBlocking { prefs.deviceIcons.first() },
    )

    init {
        nl.markmaaktmedia.tandem.widget.BatteryWidgetStore.start(app, host, deviceIcons, media, scope)
        nl.markmaaktmedia.tandem.hotspot.ShizukuClipboard.start(app, host, prefs, scope)
        nl.markmaaktmedia.tandem.engine.InactiveStops.start(app, this)
        // Quick Share and the AirPlay speaker start once the engine runs, when the person left them on.
        scope.launch {
            host.state.first { it == nl.markmaaktmedia.tandem.engine.EngineState.Running }
            quickShare.startIfEnabled()
            airplay.startIfEnabled()
        }
        // The places in the Files app are the devices that share their files and can be reached, so it is told when they change.
        scope.launch {
            kotlinx.coroutines.flow.combine(host.devices, host.selfInactive) { list, self ->
                list.filter { it.reachable(self) && "files" in it.caps }.map { it.id }.toSet()
            }
                .distinctUntilChanged()
                .collect {
                    app.contentResolver.notifyChange(android.provider.DocumentsContract.buildRootsUri(app.packageName + ".documents"), null)
                }
        }
    }

    /** Set by the first-run flow so the home screen opens straight on pairing. */
    val startAtPair = kotlinx.coroutines.flow.MutableStateFlow(false)

    /** Set by the tile of Quick Share: the page of Quick Share is to be opened. */
    val openQuickShare = kotlinx.coroutines.flow.MutableStateFlow(false)

    /** Set when another device asks this phone to open Tandem's page of permissions. */
    val openAccess = kotlinx.coroutines.flow.MutableStateFlow(false)

    /** Set by the reminder of the tour: the tour is to be opened. */
    val openTour = kotlinx.coroutines.flow.MutableStateFlow(false)

    /** Set when another device asks this phone to open the sharing page of its settings. */
    val openSharing = kotlinx.coroutines.flow.MutableStateFlow(false)

    /** Set by the notification of a transfer that stopped halfway: the tab Transfers is to be shown. */
    val openTransfers = kotlinx.coroutines.flow.MutableStateFlow(false)

    /** Set when Tandem started again for Shizuku: its page is to be opened. */
    val openShizuku = kotlinx.coroutines.flow.MutableStateFlow(false)

    /** Set when a computer asks this phone to be its second screen: the id of that computer, for the screen to open on. */
    val openDisplay = kotlinx.coroutines.flow.MutableStateFlow<String?>(null)
    /** A computer offered to show its own display here: its viewer opens. */
    val openMirror = kotlinx.coroutines.flow.MutableStateFlow<String?>(null)

    /** Set by a ring of the battery widget: the id of the device whose page is to be opened. */
    val openDevice = kotlinx.coroutines.flow.MutableStateFlow<String?>(null)

    /** Whether the app is on the screen now, so an offer from a computer opens it at once and does not wait as a notification. */
    @Volatile var appVisible = false

    /** A tandem:// pairing link that opened the app from outside. */
    val pairLink = kotlinx.coroutines.flow.MutableStateFlow<String?>(null)
}

class TandemApp : Application() {
    lateinit var graph: Graph
        private set

    override fun onCreate() {
        super.onCreate()
        // The process of RestartActivity only opens Tandem again: no second engine, no listeners.
        if (getProcessName() != packageName) return
        // The one updater of the process: the installer's receiver (which Android may wake without the app) and the card use it too.
        nl.markmaaktmedia.markupdate.MarkUpdate.init(
            this,
            nl.markmaaktmedia.markupdate.MarkUpdateConfig(
                owner = "Marukiee", repo = "Tandem", apkAsset = "Tandem.apk",
                currentVersion = BuildConfig.VERSION_NAME, appName = "Tandem", notificationIcon = R.drawable.ic_stat_tandem,
                // The switch says every time the app opens. With the six hours of the library a release from ten minutes ago was not
                // seen on opening (2026-11-25). Five minutes still keeps a phone that is opened often from asking each time.
                checkIntervalMs = 5 * 60 * 1000L,
            ),
        )
        graph = Graph(this)
        nl.markmaaktmedia.tandem.share.QuickShareEntry.update(this)
    }
}

val android.content.Context.graph: Graph
    get() = (applicationContext as TandemApp).graph
