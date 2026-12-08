package nl.markmaaktmedia.tandem.hotspot

import android.os.Binder
import android.os.Parcel
import android.os.Process
import android.system.Os
import java.util.concurrent.TimeUnit
import kotlin.system.exitProcess

/**
 * The part of Tandem that Shizuku runs with the shell's identity (root's becomes the shell's), in its own process: the hotspot, the app-op
 * that lets Android skip its screen recording question for Tandem, hearing every copy (see [ShellClipboard]), the saved Wi-Fi and the own hotspot (see [ShellWifi])
 * and the sound of a phone call for Universal Call (see [ShellUniversalCall]).
 *
 * It is a bare Binder instead of an AIDL service: a few calls do not justify the AIDL toolchain, and Shizuku only asks for an
 * IBinder. Shizuku creates it through the no-argument constructor, so R8 must keep that (see proguard-rules.pro).
 */
class ShellUserService : Binder() {
    init {
        // Shizuku started with root runs this as root, but every call here names the shell's package, and Android checks that a package
        // belongs to its caller: as root the clipboard refuses each read and clears itself for it, so copies vanished (seen 2026-10-26).
        // Everything here works as the shell, so a root process becomes the shell before anything else.
        if (Process.myUid() == 0) runCatching {
            Os.setgid(SHELL_UID)
            Os.setuid(SHELL_UID)
        }
    }

    private val tethering = ShellTethering()
    private val clipboard = ShellClipboard()
    private val wifi = ShellWifi()
    private val universalCall = ShellUniversalCall()

    override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
        when (code) {
            TX_START -> {
                val outcome = tethering.start()
                reply?.writeNoException()
                reply?.writeInt(outcome.code)
                reply?.writeString(outcome.message)
            }
            TX_STOP -> {
                val outcome = tethering.stop()
                reply?.writeNoException()
                reply?.writeInt(outcome.code)
                reply?.writeString(outcome.message)
            }
            TX_STATUS -> {
                val status = tethering.status()
                reply?.writeNoException()
                reply?.writeInt(status.clients)
                reply?.writeInt(status.tethered)
            }
            TX_ALLOW_PROJECTION -> {
                val (result, message) = allowProjection(data.readString().orEmpty())
                reply?.writeNoException()
                reply?.writeInt(result)
                reply?.writeString(message)
            }
            TX_SENSITIVE_NOTIFICATIONS -> {
                val pkg = data.readString().orEmpty()
                val (result, message) = allowSensitiveNotifications(pkg, data.readInt() == 1)
                reply?.writeNoException()
                reply?.writeInt(result)
                reply?.writeString(message)
            }
            TX_CLIP_WATCH -> {
                val to = data.readStrongBinder()
                val (result, message) = if (to == null) 1 to "no one to tell" else clipboard.watch(to)
                reply?.writeNoException()
                reply?.writeInt(result)
                reply?.writeString(message)
            }
            TX_CLIP_MESSAGE -> {
                val (result, message) = clipboardMessage(data.readInt())
                reply?.writeNoException()
                reply?.writeInt(result)
                reply?.writeString(message)
            }
            TX_WIFI_SAVED -> {
                val (result, message) = runCatching { 0 to wifi.saved().joinToString("\n") { it.ssid } }.getOrElse { 5 to (it.message ?: it.javaClass.simpleName) }
                reply?.writeNoException()
                reply?.writeInt(result)
                reply?.writeString(message)
            }
            TX_WIFI_PASSWORD -> {
                val ssid = data.readString().orEmpty()
                val (result, message) = runCatching {
                    val saved = wifi.saved().firstOrNull { it.ssid == ssid }
                    when {
                        saved == null -> 6 to "not saved"
                        // An open network has no password, and that is an answer too.
                        else -> 0 to saved.password.orEmpty()
                    }
                }.getOrElse { 5 to (it.message ?: it.javaClass.simpleName) }
                reply?.writeNoException()
                reply?.writeInt(result)
                reply?.writeString(message)
            }
            TX_HOTSPOT_NAME -> {
                val (result, message) = runCatching { 0 to HotspotNaming.encode(wifi.hotspot()) }.getOrElse { 5 to (it.message ?: it.javaClass.simpleName) }
                reply?.writeNoException()
                reply?.writeInt(result)
                reply?.writeString(message)
            }
            TX_HOTSPOT_PASSWORD -> {
                val ssid = data.readString().orEmpty()
                val (result, message) = runCatching {
                    val own = wifi.hotspot()
                    // The name is checked again: the person may have renamed the hotspot since the Mac was told, and the password of
                    // another hotspot is not what was asked for.
                    if (own.ssid != ssid) 6 to "not the hotspot" else 0 to own.password.orEmpty()
                }.getOrElse { 5 to (it.message ?: it.javaClass.simpleName) }
                reply?.writeNoException()
                reply?.writeInt(result)
                reply?.writeString(message)
            }
            TX_CLIP_UNWATCH -> {
                clipboard.unwatch()
                reply?.writeNoException()
                reply?.writeInt(0)
                reply?.writeString("ok")
            }
            TX_UNIVERSAL_CALL_START -> {
                val rate = data.readInt()
                val to = data.readStrongBinder()
                val (result, message) = if (to == null || rate !in 8_000..48_000) 1 to "no one to tell" else universalCall.start(rate, to)
                reply?.writeNoException()
                reply?.writeInt(result)
                reply?.writeString(message)
            }
            TX_UNIVERSAL_CALL_STOP -> {
                val stopped = universalCall.stop()
                reply?.writeNoException()
                reply?.writeInt(0)
                reply?.writeString(if (stopped) "stopped" else "nothing ran")
            }
            TX_UNIVERSAL_CALL_PLAY -> {
                val bytes = data.createByteArray()
                val played = bytes != null && bytes.isNotEmpty() && universalCall.play(bytes)
                reply?.writeNoException()
                reply?.writeInt(if (played) 0 else 1)
                reply?.writeString(if (played) "ok" else "nothing to play into")
            }
            TX_CALL_PHASE -> {
                val (result, message) = callPhase()
                reply?.writeNoException()
                reply?.writeInt(result)
                reply?.writeString(message)
            }
            TX_DESTROY -> {
                // Shizuku does not end this process by itself.
                reply?.writeNoException()
                Thread {
                    Thread.sleep(150)
                    exitProcess(0)
                }.start()
            }
            else -> return super.onTransact(code, data, reply, flags)
        }
        return true
    }

    /**
     * `appops set <package> PROJECT_MEDIA allow`. With it, MediaProjectionManagerService's hasProjectionPermission is true for the
     * package, and SystemUI's MediaProjectionPermissionActivity then answers RESULT_OK at once instead of asking. The shell holds
     * MANAGE_APP_OPS_MODES, an app does not. The package goes as one argument (see [command]), so it cannot become a command.
     * SYSTEM_ALERT_WINDOW goes along: drawing over other apps is what lets Tandem open a screen from the background, so a share
     * request or a second screen started on the computer opens by itself instead of as a notification to tap.
     */
    private fun allowProjection(pkg: String): Pair<Int, String> {
        if (!PACKAGE.matches(pkg)) return 1 to "not a package name"
        val projection = command("/system/bin/cmd", "appops", "set", pkg, "PROJECT_MEDIA", "allow")
        val overlay = command("/system/bin/cmd", "appops", "set", pkg, "SYSTEM_ALERT_WINDOW", "allow")
        return if (projection.first != 0) projection else overlay
    }

    /** `appops set <package> RECEIVE_SENSITIVE_NOTIFICATIONS`, see [nl.markmaaktmedia.tandem.messages.CodeGrant]. */
    private fun allowSensitiveNotifications(pkg: String, allow: Boolean): Pair<Int, String> {
        if (!PACKAGE.matches(pkg)) return 1 to "not a package name"
        return command("/system/bin/cmd", "appops", "set", pkg, "RECEIVE_SENSITIVE_NOTIFICATIONS", if (allow) "allow" else "default")
    }

    /**
     * Android's own switch Show clipboard access (under Privacy), which the shell may write: [show] 1 or 0 sets it, anything else only
     * reads it. The message says "Shell pasted from your clipboard" after every copy Tandem hears, and Android has no way to leave out one
     * app, so turning it off is for every app, as the switch of Android is. The answer is what it is now, "1" or "0".
     */
    private fun clipboardMessage(show: Int): Pair<Int, String> {
        if (show == 0 || show == 1) {
            val set = command("/system/bin/cmd", "settings", "put", "secure", CLIPBOARD_MESSAGE, show.toString())
            if (set.first != 0) return set
        }
        val (result, out) = command("/system/bin/cmd", "settings", "get", "secure", CLIPBOARD_MESSAGE)
        // Never set is the default of Android, which shows it.
        return if (result == 0) 0 to (if (out == "0") "0" else "1") else result to out
    }

    /**
     * Where the call in front is, as the radio reports it to the phone: "1" answered (or on hold), "3" dialing or ringing on the other
     * side, "0" neither. Android only tells an app that the phone is off the hook; the precise state is in the telephony registry, which
     * the shell may read, whatever phone app is used. The output is read as it comes, since it is long and a full pipe would stall it.
     */
    private fun callPhase(): Pair<Int, String> = try {
        val process = ProcessBuilder("/system/bin/dumpsys", "telephony.registry").redirectErrorStream(true).start()
        val states = process.inputStream.bufferedReader().useLines { lines ->
            lines.mapNotNull { FOREGROUND_CALL.find(it)?.groupValues?.get(1)?.toIntOrNull() }.toList()
        }
        process.waitFor(5, TimeUnit.SECONDS)
        val phase = when {
            states.any { it == PRECISE_ACTIVE || it == PRECISE_HOLDING } -> 1
            states.any { it == PRECISE_DIALING || it == PRECISE_ALERTING } -> 3
            else -> 0
        }
        0 to phase.toString()
    } catch (t: Throwable) {
        4 to (t.message ?: t.javaClass.simpleName)
    }

    /** Tandem is gone; [ShellStarter] ends this process right after. What Universal Call changed on the phone is put back first. */
    fun clientGone() = universalCall.onAppGone()

    /** Runs a command of the system: an argument list, no shell string, and full paths, since nothing promises a PATH in a process that Shizuku starts. */
    private fun command(vararg args: String): Pair<Int, String> = try {
        val process = ProcessBuilder(*args).redirectErrorStream(true).start()
        if (!process.waitFor(10, TimeUnit.SECONDS)) {
            process.destroy()
            2 to "${args[1]} did not answer"
        } else {
            val out = process.inputStream.bufferedReader().readText().trim()
            if (process.exitValue() == 0) 0 to out.ifEmpty { "ok" } else 3 to out.ifEmpty { "${args[1]} exited with ${process.exitValue()}" }
        }
    } catch (t: Throwable) {
        4 to (t.message ?: t.javaClass.simpleName)
    }

    companion object {
        private const val SHELL_UID = 2000
        const val TX_START = 1
        const val TX_STOP = 2
        const val TX_STATUS = 3
        const val TX_ALLOW_PROJECTION = 4
        const val TX_CLIP_WATCH = 5
        const val TX_CLIP_UNWATCH = 6
        const val TX_CLIP_MESSAGE = 7
        const val TX_WIFI_SAVED = 8
        const val TX_WIFI_PASSWORD = 9
        const val TX_SENSITIVE_NOTIFICATIONS = 10
        const val TX_HOTSPOT_NAME = 11
        const val TX_HOTSPOT_PASSWORD = 12
        const val TX_UNIVERSAL_CALL_START = 13
        const val TX_UNIVERSAL_CALL_STOP = 14
        const val TX_UNIVERSAL_CALL_PLAY = 15
        const val TX_CALL_PHASE = 16
        private val FOREGROUND_CALL = Regex("Foreground call state: (-?\\d+)")
        // PreciseCallState.PRECISE_CALL_STATE_*.
        private const val PRECISE_ACTIVE = 1
        private const val PRECISE_HOLDING = 2
        private const val PRECISE_DIALING = 3
        private const val PRECISE_ALERTING = 4
        private const val CLIPBOARD_MESSAGE = "clipboard_show_access_notifications"

        /** The code Shizuku uses to ask a user service to exit. */
        const val TX_DESTROY = 16777115

        private val PACKAGE = Regex("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)+")
    }
}
