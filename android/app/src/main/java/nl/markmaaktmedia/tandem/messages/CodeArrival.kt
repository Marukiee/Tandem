package nl.markmaaktmedia.tandem.messages

import android.app.NotificationManager
import android.content.Context
import androidx.core.app.NotificationCompat
import kotlinx.coroutines.flow.first
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.engine.Channels
import nl.markmaaktmedia.tandem.graph

/** A code from a text message on another phone: on the clipboard here, with a notice that goes by itself, as a computer does it. */
internal object CodeArrival {
    private const val NOTICE_MS = 60_000L

    /** The other phone sends a code a few times, as long as it can be used (see [CodeDelivery]). */
    private const val SAME_MS = 4 * 60_000L

    private var last: Pair<String, Long>? = null

    suspend fun received(context: Context, from: String, code: String) {
        if (!context.graph.prefs.copyCodes.first() || !firstTime(code, System.currentTimeMillis())) return
        context.graph.host.putCode(code)
        if (!Channels.canPost(context)) return
        val name = context.graph.host.device(from)?.name ?: context.getString(R.string.feature_device_fallback)
        context.getSystemService(NotificationManager::class.java).notify(
            code.hashCode(),
            NotificationCompat.Builder(context, Channels.INCOMING)
                .setSmallIcon(R.drawable.ic_stat_tandem)
                .setContentTitle(context.getString(R.string.code_copied_title, code))
                .setContentText(context.getString(R.string.code_copied_text, name))
                .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                .setTimeoutAfter(NOTICE_MS)
                .setAutoCancel(true)
                .build(),
        )
    }

    @Synchronized
    private fun firstTime(code: String, now: Long): Boolean {
        val again = last?.let { (old, at) -> old == code && now - at < SAME_MS } == true
        if (!again) last = code to now
        return !again
    }
}
