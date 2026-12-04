package nl.markmaaktmedia.tandem.engine

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import nl.markmaaktmedia.tandem.Graph

/**
 * Stops what runs with a device the moment it, or this phone, is set inactive. The connection stays, so nothing ends it the way a lost
 * connection does, and the core lets nothing of it through any more: a speaker, a microphone or a shared screen would sit there without
 * sound or picture. Nothing starts again when it is set active; the person starts what they want.
 */
object InactiveStops {
    fun start(app: Context, graph: Graph) {
        graph.scope.launch {
            var quiet = emptySet<String>()
            combine(graph.host.devices, graph.host.selfInactive) { devices, self -> devices.filter { it.quiet(self) }.map { it.id }.toSet() }
                .distinctUntilChanged()
                .collect { now ->
                    val newly = now - quiet
                    quiet = now
                    // The players, the capture and the viewer belong to the main thread.
                    if (newly.isNotEmpty()) withContext(Dispatchers.Main) { newly.forEach { stop(app, graph, it) } }
                }
        }
    }

    private fun stop(app: Context, graph: Graph, id: String) {
        // This phone as the speaker of that device, and as its microphone.
        graph.audio.stopFrom(id)
        nl.markmaaktmedia.tandem.audio.MicShare.stopFor(app, id)
        // This phone's sound going there. Only then: stopping also takes away a question that may be about another device.
        val sound = nl.markmaaktmedia.tandem.live.PhoneSound
        if (sound.sendingTo(id) || sound.connecting.value == id) sound.stopFor(app, id)
        // Its shared mouse on this phone, this phone's screen or camera shown there, and its screen looked at here.
        graph.pointerIn.deviceGone(id)
        graph.live.stopFor(id)
        graph.screen.endFor(id)
        graph.media.forget(id)
    }
}
