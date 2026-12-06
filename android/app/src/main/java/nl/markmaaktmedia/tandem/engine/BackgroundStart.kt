package nl.markmaaktmedia.tandem.engine

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import nl.markmaaktmedia.tandem.graph

/**
 * Opens a screen of Tandem from the background, for what the person just started on another device: a second screen, the camera or
 * the screen of this phone, a link. Android lets an app do that only with the permission to draw over other apps (on Android 16 the
 * system logs it as BAL_ALLOW_SAW_PERMISSION; no window over other apps has to be on screen, measured 2026-12-06).
 *
 * Without the permission, or when the screen did not come up after all, [fallback] runs: the notification that has to be tapped.
 * That tap was needed every time before, because the permission was only asked for the live indicator (Mark, 2026-12-06).
 */
object BackgroundStart {
    private const val TAG = "BackgroundStart"

    /** How long a screen gets to come up before the notification is posted after all. */
    private const val CHECK_MS = 2_500L

    private val main = Handler(Looper.getMainLooper())

    /** Whether the person allowed Tandem to draw over other apps, which is what lets it open screens by itself. */
    fun allowed(context: Context): Boolean = Settings.canDrawOverlays(context)

    /** The page of the system where the person allows drawing over other apps, for Tandem. */
    fun settingsIntent(context: Context): Intent =
        Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:${context.packageName}")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    /** The same page, for the button on a notification that had to be tapped. */
    fun settingsAction(context: Context, requestCode: Int): PendingIntent =
        PendingIntent.getActivity(context, requestCode, settingsIntent(context), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    /**
     * Starts [intent] as a new task from the background. [opened] says whether the screen is up, read [CHECK_MS] later; the default
     * is any screen of Tandem started.
     */
    fun open(context: Context, intent: Intent, opened: (() -> Boolean)? = null, fallback: () -> Unit) {
        val app = context.applicationContext
        val isOpen = opened ?: { app.graph.live.inForeground }
        if (!allowed(app)) {
            main.post(fallback)
            return
        }
        main.post {
            val started = runCatching { app.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
                .onFailure { Log.w(TAG, "could not start ${intent.component ?: intent.action}", it) }
                .isSuccess
            main.postDelayed({
                if (!started || !isOpen()) {
                    Log.i(TAG, "${intent.component ?: intent.action} did not come up, so the notification")
                    fallback()
                }
            }, CHECK_MS)
        }
    }
}
