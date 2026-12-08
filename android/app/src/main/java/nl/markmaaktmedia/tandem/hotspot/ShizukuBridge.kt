package nl.markmaaktmedia.tandem.hotspot

import android.content.ComponentName
import android.content.Context
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.IBinder
import android.os.Parcel
import android.util.Log
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import nl.markmaaktmedia.tandem.BuildConfig
import rikka.shizuku.Shizuku
import kotlin.coroutines.resume

enum class ShizukuState {
    /** The Shizuku app is not on this phone. */
    NotInstalled,

    /** Installed, but its service is not running (it dies with every restart of the phone). */
    NotRunning,

    /** Running, and Tandem has not been allowed yet. */
    NeedsPermission,

    /** The person pressed "Deny and do not ask again" in Shizuku. */
    Denied,

    /** Shizuku is older than version 11 and cannot hand out permissions the way we need. */
    TooOld,
    Ready,
}

class ShellResult(val ok: Boolean, val message: String, val clients: Int? = null, val tethered: Int? = null)

/**
 * Talks to Shizuku, if it is there. Everything is optional at run time: without the
 * Shizuku app every call answers "not available" and the manual route takes over.
 * Nothing here throws to the caller.
 */
class ShizukuBridge(private val context: Context) {
    private val _state = MutableStateFlow(ShizukuState.NotInstalled)
    val state: StateFlow<ShizukuState> = _state.asStateFlow()

    private var registered = false
    @Volatile private var binder: IBinder? = null
    /** The process Shizuku runs [ShellStarter] in: held, as Shizuku ends it when nothing holds it any more. */
    private var shellProcess: java.lang.Process? = null

    /**
     * Whether Tandem opened Shizuku for the person to start it, in this process. Shizuku hands its connection to an app only at
     * moments of its own, and on some phones (ColorOS) that does not reach an app that was already running: Tandem then sees it only
     * once it starts again, which the page offers after this.
     */
    private val _openedShizuku = MutableStateFlow(false)
    val openedShizuku: StateFlow<Boolean> = _openedShizuku.asStateFlow()

    private val args: Shizuku.UserServiceArgs by lazy {
        Shizuku.UserServiceArgs(ComponentName(context.packageName, ShellUserService::class.java.name))
            .daemon(false)
            .processNameSuffix("shell")
            .debuggable(BuildConfig.DEBUG)
            // A new version restarts the service, so it never runs old code after an update.
            .version(BuildConfig.VERSION_CODE)
    }

    private val onBinder = Shizuku.OnBinderReceivedListener { refresh() }
    private val onDead = Shizuku.OnBinderDeadListener {
        binder = null
        refresh()
    }
    private val onPermission = Shizuku.OnRequestPermissionResultListener { _, _ -> refresh() }

    /** Starts listening for Shizuku coming and going. Safe to call more than once. */
    fun register() {
        if (registered) return
        registered = true
        runCatching {
            Shizuku.addBinderReceivedListenerSticky(onBinder)
            Shizuku.addBinderDeadListener(onDead)
            Shizuku.addRequestPermissionResultListener(onPermission)
        }.onFailure { Log.w(TAG, "could not listen to Shizuku", it) }
        refresh()
    }

    fun unregister() {
        if (!registered) return
        registered = false
        runCatching {
            Shizuku.removeBinderReceivedListener(onBinder)
            Shizuku.removeBinderDeadListener(onDead)
            Shizuku.removeRequestPermissionResultListener(onPermission)
        }
    }

    /** Looks again. The settings screen calls this while it is open. */
    fun refresh(): ShizukuState {
        val now = read()
        _state.value = now
        return now
    }

    private fun read(): ShizukuState = try {
        when {
            !Shizuku.pingBinder() -> if (installed()) ShizukuState.NotRunning else ShizukuState.NotInstalled
            Shizuku.isPreV11() -> ShizukuState.TooOld
            Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED -> ShizukuState.Ready
            Shizuku.shouldShowRequestPermissionRationale() -> ShizukuState.Denied
            else -> ShizukuState.NeedsPermission
        }
    } catch (t: Throwable) {
        if (installed()) ShizukuState.NotRunning else ShizukuState.NotInstalled
    }

    private fun installed(): Boolean = try {
        context.packageManager.getPackageInfo(SHIZUKU_PACKAGE, 0)
        true
    } catch (_: Throwable) {
        false
    }

    /** Opens Shizuku's own permission dialog. The answer arrives through [state]. */
    fun requestPermission() {
        runCatching { Shizuku.requestPermission(REQUEST_CODE) }
    }

    fun launchShizuku(): Boolean {
        val intent = context.packageManager.getLaunchIntentForPackage(SHIZUKU_PACKAGE) ?: return false
        val opened = runCatching { context.startActivity(intent.addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK)) }.isSuccess
        if (opened && _state.value == ShizukuState.NotRunning) _openedShizuku.value = true
        return opened
    }

    // ---- Calls -----------------------------------------------------------------

    suspend fun start(): ShellResult = call(ShellUserService.TX_START)
    suspend fun stop(): ShellResult = call(ShellUserService.TX_STOP)

    suspend fun status(): ShellResult = call(ShellUserService.TX_STATUS)

    /** Lets Android skip its screen recording question for [pkg] (see [ShellUserService]). */
    suspend fun allowProjection(pkg: String): ShellResult = call(ShellUserService.TX_ALLOW_PROJECTION) { it.writeString(pkg) }

    /** Lets [pkg] see notifications with a code in them, or takes that back (see [nl.markmaaktmedia.tandem.messages.CodeGrant]). */
    suspend fun allowSensitiveNotifications(pkg: String, allow: Boolean): ShellResult = call(ShellUserService.TX_SENSITIVE_NOTIFICATIONS) {
        it.writeString(pkg)
        it.writeInt(if (allow) 1 else 0)
    }

    /** Every copy on this phone goes to [to] (see [ShellClipboard]); called again it only checks that it still does. */
    suspend fun watchClipboard(to: IBinder): ShellResult = call(ShellUserService.TX_CLIP_WATCH) { it.writeStrongBinder(to) }

    suspend fun unwatchClipboard(): ShellResult = call(ShellUserService.TX_CLIP_UNWATCH)

    /** The names of the Wi-Fi networks this phone has saved, one on each line. */
    suspend fun savedWifi(): ShellResult = call(ShellUserService.TX_WIFI_SAVED)

    /** The password of a saved network, as the message of the result (empty for an open one). Never logged. */
    suspend fun wifiPassword(ssid: String): ShellResult = call(ShellUserService.TX_WIFI_PASSWORD) { it.writeString(ssid) }

    /** The name and kind of this phone's own hotspot, as [HotspotNaming.encode] wrote it: no app can read it, the shell can. */
    suspend fun ownHotspot(): ShellResult = call(ShellUserService.TX_HOTSPOT_NAME)

    /** The password of this phone's own hotspot, if it is still called [ssid] (empty for an open one). Never logged. */
    suspend fun ownHotspotPassword(ssid: String): ShellResult = call(ShellUserService.TX_HOTSPOT_PASSWORD) { it.writeString(ssid) }

    /** Android's switch Show clipboard access: [show] true or false sets it, null only asks. The message of the answer is "1" or "0". */
    suspend fun clipboardMessage(show: Boolean?): ShellResult =
        call(ShellUserService.TX_CLIP_MESSAGE) { it.writeInt(when (show) { true -> 1; false -> 0; null -> -1 }) }

    /** Universal Call: the shell starts reading the call at [rate] and hands each block of the other person's voice to [to]. */
    suspend fun universalCallStart(rate: Int, to: IBinder): ShellResult = call(ShellUserService.TX_UNIVERSAL_CALL_START) {
        it.writeInt(rate)
        it.writeStrongBinder(to)
    }

    suspend fun universalCallStop(): ShellResult = call(ShellUserService.TX_UNIVERSAL_CALL_STOP)

    /** Where the call in front is: 1 answered, 3 dialing or ringing on the other side, 0 neither; null without Shizuku. */
    suspend fun callPhase(): Int? = call(ShellUserService.TX_CALL_PHASE).takeIf { it.ok }?.message?.toIntOrNull()

    /** The service that runs now, so Universal Call can hear it die. */
    fun shellBinder(): IBinder? = binder?.takeIf { it.isBinderAlive }

    /**
     * A block of a computer's microphone into the call. Fifty times a second, so it skips asking Shizuku how it is each time: the
     * service that the start just reached is used as it is, and only a gone one goes the long way.
     */
    fun universalCallPlay(pcm: ByteArray): Boolean {
        val service = binder?.takeIf { it.isBinderAlive } ?: return false
        val data = Parcel.obtain()
        val reply = Parcel.obtain()
        return try {
            data.writeByteArray(pcm)
            service.transact(ShellUserService.TX_UNIVERSAL_CALL_PLAY, data, reply, 0) && run {
                reply.readException()
                reply.readInt() == 0
            }
        } catch (_: Throwable) {
            false
        } finally {
            data.recycle()
            reply.recycle()
        }
    }

    /** Who Shizuku runs as: 0 for root, 2000 for the shell, null when it is not running. */
    fun serverUid(): Int? = try {
        if (Shizuku.pingBinder()) Shizuku.getUid() else null
    } catch (_: Throwable) {
        null
    }

    private suspend fun call(code: Int, write: (Parcel) -> Unit = {}): ShellResult = withContext(Dispatchers.IO) {
        if (refresh() != ShizukuState.Ready) return@withContext ShellResult(false, "Shizuku is not ready")
        val service = connect() ?: return@withContext ShellResult(false, "could not reach the Shizuku service")
        val data = Parcel.obtain()
        val reply = Parcel.obtain()
        try {
            write(data)
            if (!service.transact(code, data, reply, 0)) return@withContext ShellResult(false, "the service refused the call")
            reply.readException()
            if (code == ShellUserService.TX_STATUS) {
                val clients = reply.readInt().takeIf { it >= 0 }
                val tethered = reply.readInt().takeIf { it >= 0 }
                ShellResult(true, "ok", clients, tethered)
            } else {
                val result = reply.readInt()
                val message = reply.readString().orEmpty()
                ShellResult(result == 0, message)
            }
        } catch (t: Throwable) {
            Log.w(TAG, "shell call $code failed", t)
            // A dead service is dropped so the next call binds a fresh one.
            binder = null
            ShellResult(false, t.message ?: t.javaClass.simpleName)
        } finally {
            data.recycle()
            reply.recycle()
        }
    }

    private suspend fun connect(): IBinder? {
        binder?.takeIf { it.pingBinder() }?.let { return it }
        // Its own process first, which only needs Shizuku's server; Shizuku's way of starting a service is there for when that fails.
        startShell()?.let { return it }
        return withTimeoutOrNull(BIND_TIMEOUT_MS) {
            suspendCancellableCoroutine<IBinder?> { continuation ->
                val waiting = object : ServiceConnection {
                    override fun onServiceConnected(name: ComponentName, service: IBinder) {
                        binder = service
                        if (continuation.isActive) continuation.resume(service)
                    }

                    override fun onServiceDisconnected(name: ComponentName) {
                        binder = null
                    }
                }
                try {
                    Shizuku.bindUserService(args, waiting)
                } catch (t: Throwable) {
                    Log.w(TAG, "could not bind the Shizuku service", t)
                    if (continuation.isActive) continuation.resume(null)
                }
            }
        }
    }

    /** Has Shizuku run [ShellStarter] as a plain command, and waits for the binder it hands over. */
    private suspend fun startShell(): IBinder? {
        val arrived = ShellBinderProvider.expect()
        val started = try {
            shellProcess?.destroy()
            val user = android.os.Process.myUid() / 100_000
            // No --nice-name: a name longer than "app_process" writes over the arguments after it (seen on Android 16).
            val command = arrayOf(
                "/system/bin/app_process", "-Djava.class.path=${context.applicationInfo.sourceDir}", "/system/bin",
                ShellStarter::class.java.name, context.packageName, user.toString(),
            )
            // Hidden in Shizuku's API since version 13, and still the one call that goes straight to its server.
            val newProcess = Shizuku::class.java.getDeclaredMethod(
                "newProcess", Array<String>::class.java, Array<String>::class.java, String::class.java,
            ).apply { isAccessible = true }
            newProcess.invoke(null, command, null, null) as java.lang.Process
        } catch (t: Throwable) {
            Log.w(TAG, "could not start the shell process", t)
            return null
        }
        shellProcess = started
        val service = withTimeoutOrNull(BIND_TIMEOUT_MS) { arrived.await() }
        if (service == null) {
            // Ended first: reading what it said waits for its end.
            started.destroy()
            shellProcess = null
            Log.w(TAG, "the shell process did not answer: " + runCatching { started.errorStream.bufferedReader().readText().take(400) }.getOrDefault(""))
            return null
        }
        // What it writes goes nowhere, but is read all the same: a pipe nobody reads fills up and stops the process.
        for (stream in listOf(started.inputStream, started.errorStream)) {
            Thread({ runCatching { val buffer = ByteArray(4096); while (stream.read(buffer) >= 0) Unit } }, "tandem-shell-out").apply { isDaemon = true }.start()
        }
        binder = service
        return service
    }

    companion object {
        const val SHIZUKU_PACKAGE = "moe.shizuku.privileged.api"
        private const val REQUEST_CODE = 4711
        private const val BIND_TIMEOUT_MS = 8_000L
        private const val TAG = "ShizukuBridge"
    }
}
