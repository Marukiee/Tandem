package nl.markmaaktmedia.tandem.engine

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.util.Log
import java.io.File
import nl.markmaaktmedia.tandem.MainActivity
import nl.markmaaktmedia.tandem.graph

/**
 * Debug builds only. Opens the app from the background the way a request from another device does (BackgroundStart), a few seconds
 * after the broadcast so the home screen is in front, and writes whether it came up. Send it more than ten seconds after the app
 * left the screen: Android lets an app that was just visible start a screen anyway, which proves nothing.
 *
 *     adb shell appops set nl.markmaaktmedia.tandem.debug SYSTEM_ALERT_WINDOW allow
 *     adb shell input keyevent HOME
 *     adb shell am broadcast -n nl.markmaaktmedia.tandem.debug/nl.markmaaktmedia.tandem.engine.BackgroundStartSelfCheck
 *     adb exec-out run-as nl.markmaaktmedia.tandem.debug cat files/background-start.txt
 */
class BackgroundStartSelfCheck : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext
        val out = File(app.filesDir, "background-start.txt")
        out.writeText("waiting\n")
        Handler(Looper.getMainLooper()).postDelayed({
            val screen = Intent(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            BackgroundStart.open(app, screen, opened = { app.graph.appVisible }) {
                out.writeText("allowed ${BackgroundStart.allowed(app)} opened false\n")
                Log.i("BackgroundStartSelfCheck", "did not open")
            }
            Handler(Looper.getMainLooper()).postDelayed({
                if (app.graph.appVisible) out.writeText("allowed ${BackgroundStart.allowed(app)} opened true\n")
            }, 4_000)
        }, 3_000)
    }
}
