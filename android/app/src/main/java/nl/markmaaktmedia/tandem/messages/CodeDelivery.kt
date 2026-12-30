package nl.markmaaktmedia.tandem.messages

import android.util.Log
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import nl.markmaaktmedia.tandem.engine.EngineHost
import uniffi.tandem_core.TandemNotification
import uniffi.tandem_core.TandemPlatform

/**
 * Gets a code to the other devices. It comes in by two ways, the notification and the message itself, and goes out once. A code is the one thing
 * that is worth waiting for: a phone in a pocket often has no connection at the moment the text arrives, so it is tried again while it can
 * still be used. It stays in memory only, and is never logged.
 */
internal object CodeDelivery {
    private const val TAG = "CodeDelivery"

    /** What became of a code, for the settings: never the code itself. [names] are the devices that have it. */
    data class Last(val atMs: Long, val how: How, val names: List<String> = emptyList())

    enum class How { SENDING, SENT, UNREACHED, HELD_BACK }

    private val _last = MutableStateFlow<Last?>(null)
    val lastCode: StateFlow<Last?> = _last.asStateFlow()

    private const val ONCE_MS = 2 * 60_000L
    private const val USABLE_MS = 3 * 60_000L
    private const val RETRY_MS = 3_000L
    private val AGAIN_MS = listOf(10_000L, 30_000L, 75_000L, 120_000L)

    private val sent = HashMap<String, Long>()
    private val held = HashSet<String>()
    private var last = 0L

    /** The newest code. An older one is not sent again: on the other side it would land on the clipboard over this one. */
    @Volatile private var newest: String? = null

    /** True the first time [code] is seen, and marks it. */
    @Synchronized
    fun firstTime(code: String): Boolean {
        val now = System.currentTimeMillis()
        sent.values.removeAll { now - it > ONCE_MS }
        last = now
        val first = sent.put(code, now) == null
        if (first) newest = code
        return first
    }

    /** A code went out a moment ago, so a notification Android emptied at about the same time has nothing to add. */
    @Synchronized
    fun justSent(withinMs: Long): Boolean = System.currentTimeMillis() - last < withinMs

    /** Android took the code out of a notification, and the message itself did not bring it either. */
    @Synchronized
    fun heldBack(key: String, at: Long) {
        // The messages app posts the same notification again when it changes; that is not another code.
        if (!held.add("$key|$at")) return
        if (held.size > 200) held.clear()
        Log.i(TAG, "Android held a code back")
        _last.value = Last(System.currentTimeMillis(), How.HELD_BACK)
    }

    /**
     * Sends until every other device has it, and a few more times after that: the core only knows that it wrote to the link, and a link
     * can be dead for a minute before anyone notices (a phone that was asleep, a computer that went away). The computers copy and show a code
     * once, however often it comes. Another phone shows no notifications of this one, so it gets the bare code.
     */
    suspend fun deliver(host: EngineHost, notification: TandemNotification, onReached: () -> Unit = {}) {
        val phones = host.devices.value.filter { it.platform == TandemPlatform.ANDROID }.map { it.id }.toSet()
        val targets = host.devices.value.map { it.id }
        if (targets.isEmpty()) return
        val bare = notification.copy(title = "", text = "", subText = null, buttons = emptyList(), codeOnly = true)
        val start = System.currentTimeMillis()
        val has = mutableSetOf<String>()
        fun said(how: How) {
            if (notification.otp == newest) _last.value = Last(start, how, has.mapNotNull { host.device(it)?.name })
        }
        said(How.SENDING)
        var left = targets
        var repeats = 0
        while (true) {
            val reached = listOf(left.filter { it !in phones } to notification, left.filter { it in phones } to bare)
                .filter { (to, _) -> to.isNotEmpty() }
                .flatMap { (to, what) -> runCatching { host.engine?.sendNotification(to, what) }.getOrNull().orEmpty() }
            if (has.addAll(reached)) {
                Log.i(TAG, "a code reached ${has.size} of ${targets.size} devices")
                said(How.SENT)
            }
            if (reached.isNotEmpty()) onReached()
            left = left - reached.toSet()
            val age = System.currentTimeMillis() - start
            if (age >= USABLE_MS && has.isEmpty()) said(How.UNREACHED)
            if (age >= USABLE_MS || (left.isEmpty() && repeats == AGAIN_MS.size)) return
            delay(RETRY_MS)
            if (notification.otp != newest) return
            if (repeats < AGAIN_MS.size && System.currentTimeMillis() - start >= AGAIN_MS[repeats]) {
                left = targets
                repeats++
            }
        }
    }
}
