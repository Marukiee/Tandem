package nl.markmaaktmedia.tandem.airplay

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import nl.markmaaktmedia.tandem.graph

/**
 * Debug builds only. Turns the AirPlay speaker on or off and sets its name without touching the screen, and says what it did.
 *
 *     adb shell am broadcast -n nl.markmaaktmedia.tandem.debug/nl.markmaaktmedia.tandem.airplay.AirPlaySelfCheck --ez on true --es name "Test phone"
 *     adb shell am broadcast -n nl.markmaaktmedia.tandem.debug/nl.markmaaktmedia.tandem.airplay.AirPlaySelfCheck --ez on false
 *     adb logcat -d -s AirPlaySelfCheck
 *
 * Both extras are optional: with neither it only reports. An empty name goes back to the name of the phone.
 */
class AirPlaySelfCheck : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val host = context.graph.airplay
        // The name first, so a speaker that starts is already called what was asked.
        if (intent.hasExtra("name")) host.setName(intent.getStringExtra("name").orEmpty())
        if (intent.hasExtra("on")) host.setEnabled(intent.getBooleanExtra("on", false))
        Log.i("AirPlaySelfCheck", "enabled ${host.enabled.value}, name ${host.displayName()}, problem ${host.problem.value}, playing ${host.playing.value}")
    }
}
