package nl.markmaaktmedia.tandem.live

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.hardware.TriggerEvent
import android.hardware.TriggerEventListener
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import nl.markmaaktmedia.tandem.data.TandemPrefs
import nl.markmaaktmedia.tandem.engine.EngineHost
import nl.markmaaktmedia.tandem.engine.reachable
import uniffi.tandem_core.TandemDevice
import uniffi.tandem_core.TandemPlatform
import kotlin.math.sqrt

/**
 * Tells the computers this phone is connected to that it was picked up and put down somewhere else, so a computer whose shared mouse goes
 * to this phone checks again on which side of it the phone lies (see `side_check.rs` in the core). Each computer decides whether that
 * matters: its mouse on for this phone, and its check by itself on.
 *
 * Battery: it only waits while this phone takes a computer's mouse (the switch in Sharing) and a computer is there, and then nothing runs
 * but the significant motion sensor, a one-shot sensor of the low-power sensor hub (and the pick-up gesture where the phone has one).
 * Only once that fires does the accelerometer run, with the processor kept awake, until the phone lies still, [StillWait.LONGEST_MS] at
 * most. It says so at most once a minute.
 */
class MovedTeller(
    context: Context,
    private val host: EngineHost,
    prefs: TandemPrefs,
    private val scope: CoroutineScope,
    /** Tandem is on the screen: see [tell]. */
    private val visible: () -> Boolean,
) {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val sensors = app.getSystemService(SensorManager::class.java)
    private val accelerometer = sensors?.getDefaultSensor(Sensor.TYPE_ACCELEROMETER)
    private val wake = app.getSystemService(PowerManager::class.java)
        ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "tandem:moved")?.apply { setReferenceCounted(false) }

    /** Each one-shot sensor with its own listener, which arms it again when it fired. */
    private val triggers: List<Pair<Sensor, TriggerEventListener>> = listOfNotNull(
        sensors?.getDefaultSensor(Sensor.TYPE_SIGNIFICANT_MOTION),
        // Significant motion is made for walking and may well miss a phone that is only moved across a desk; the pick-up gesture does not.
        // Its type is one of the sensor HAL, which the SDK leaves unnamed; `getDefaultSensor` gives it where the phone has one.
        sensors?.getDefaultSensor(PICK_UP_GESTURE)?.takeIf { it.reportingMode == Sensor.REPORTING_MODE_ONE_SHOT },
    ).map { sensor ->
        sensor to object : TriggerEventListener() {
            override fun onTrigger(event: TriggerEvent?) = moved(sensor, this)
        }
    }

    // Changed on the main thread only.
    private var armed = false
    private var waiting: StillWait? = null
    private var telling: Job? = null
    @Volatile private var toldAt = Long.MIN_VALUE / 2
    private val giveUp = Runnable { stopWaiting() }

    private val listener = object : SensorEventListener {
        override fun onSensorChanged(event: SensorEvent) {
            val wait = waiting ?: return
            val still = wait.add(SystemClock.elapsedRealtime(), event.values[0], event.values[1], event.values[2]) ?: return
            stopWaiting()
            if (still) tellSoon()
        }

        override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) = Unit
    }

    init {
        if (triggers.isNotEmpty() && accelerometer != null) {
            scope.launch {
                combine(prefs.pointerIn, host.devices, host.selfInactive) { on, list, self -> on && list.any { it.isComputer() && it.reachable(self) } }
                    .distinctUntilChanged()
                    .collect { wanted -> main.post { if (wanted) arm() else disarm() } }
            }
        }
    }

    private fun arm() {
        if (armed) return
        armed = true
        for ((sensor, trigger) in triggers) runCatching { sensors?.requestTriggerSensor(trigger, sensor) }
    }

    private fun disarm() {
        if (!armed) return
        armed = false
        for ((sensor, trigger) in triggers) runCatching { sensors?.cancelTriggerSensor(trigger, sensor) }
        stopWaiting()
        telling?.cancel()
    }

    private fun moved(sensor: Sensor, trigger: TriggerEventListener) {
        main.post {
            if (!armed) return@post
            // One-shot: it is off once it fired, until it is asked again.
            runCatching { sensors?.requestTriggerSensor(trigger, sensor) }
            if (waiting != null) return@post
            waiting = StillWait(SystemClock.elapsedRealtime())
            wake?.acquire(StillWait.LONGEST_MS + 5_000)
            sensors?.registerListener(listener, accelerometer, SensorManager.SENSOR_DELAY_NORMAL)
            // An accelerometer that goes quiet says nothing more, so the wait also ends by the clock.
            main.postDelayed(giveUp, StillWait.LONGEST_MS + 1_000)
        }
    }

    private fun stopWaiting() {
        if (waiting == null) return
        waiting = null
        main.removeCallbacks(giveUp)
        sensors?.unregisterListener(listener)
        if (wake?.isHeld == true) wake.release()
    }

    /** Once a minute at most: a move back within it is said when the minute is over, so the check hears the phone where it ended up. */
    private fun tellSoon() {
        val wait = StillWait.nextTell(toldAt, SystemClock.elapsedRealtime()) - SystemClock.elapsedRealtime()
        telling?.cancel()
        telling = scope.launch {
            if (wait > 0) delay(wait)
            tell()
        }
    }

    private suspend fun tell() {
        val engine = host.engine ?: return
        // The computer's check needs this phone to listen, which Android allows only while Tandem is on the screen and the microphone is
        // allowed (see `SideListener`): without that every check would come back as not heard, and count as a miss there.
        val allowed = ContextCompat.checkSelfPermission(app, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        if (!armed || !allowed || !visible()) return
        val self = host.selfInactive.value
        val targets = host.devices.value.filter { it.isComputer() && it.reachable(self) }.map { it.id }
        if (targets.isEmpty()) return
        toldAt = SystemClock.elapsedRealtime()
        runCatching { engine.sideMoved(targets) }.onFailure { Log.w(TAG, "could not say the phone was moved", it) }
    }

    private fun TandemDevice.isComputer() =
        platform == TandemPlatform.MAC_OS || platform == TandemPlatform.LINUX || platform == TandemPlatform.WINDOWS

    private companion object {
        const val TAG = "MovedTeller"
        /** `SENSOR_TYPE_PICK_UP_GESTURE` of the sensor HAL. */
        const val PICK_UP_GESTURE = 25
    }
}

/**
 * Waits for the phone to lie still after it was moved: [STILL_MS] in which the accelerometer, gravity included, stays within [STILL_DELTA]
 * of where it was. A phone that is held in the hand tilts more than that, one on a desk or a stand does not. Gives up after [LONGEST_MS]:
 * a phone that is carried away is no phone next to a computer.
 */
class StillWait(private val startMs: Long) {
    private var anchor: FloatArray? = null
    private var stillSince = startMs

    /** Null while it waits, true once the phone lay still long enough, false when that took too long. */
    fun add(atMs: Long, x: Float, y: Float, z: Float): Boolean? {
        val from = anchor
        if (from == null || distance(from, x, y, z) > STILL_DELTA) {
            anchor = floatArrayOf(x, y, z)
            stillSince = atMs
        }
        return when {
            atMs - stillSince >= STILL_MS -> true
            atMs - startMs >= LONGEST_MS -> false
            else -> null
        }
    }

    private fun distance(a: FloatArray, x: Float, y: Float, z: Float): Float {
        val (dx, dy, dz) = Triple(a[0] - x, a[1] - y, a[2] - z)
        return sqrt(dx * dx + dy * dy + dz * dz)
    }

    companion object {
        const val STILL_MS = 3_000L
        const val LONGEST_MS = 30_000L
        /** Metres a second squared: the noise of a phone on a desk is a tenth of it, a tilt of two degrees as much. */
        const val STILL_DELTA = 0.35f
        const val EVERY_MS = 60_000L

        /** When a move may be told, the last one told at [toldAt]: now, or a minute after that one. */
        fun nextTell(toldAt: Long, now: Long): Long = maxOf(now, toldAt + EVERY_MS)
    }
}
