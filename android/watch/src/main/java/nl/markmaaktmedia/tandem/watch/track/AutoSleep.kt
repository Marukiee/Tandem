package nl.markmaaktmedia.tandem.watch.track

import android.app.AlarmManager
import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.database.ContentObserver
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.BatteryManager
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import nl.markmaaktmedia.tandem.watch.link.WatchLink
import nl.markmaaktmedia.tandem.watch.sleep.AutoSleepDecision
import nl.markmaaktmedia.tandem.watch.sleep.NapDetector
import nl.markmaaktmedia.tandem.watch.sleep.SleepAutoDetector
import nl.markmaaktmedia.tandem.watch.sleep.SleepWitness
import java.util.Calendar
import nl.markmaaktmedia.tandem.watch.power.PowerLog
import nl.markmaaktmedia.tandem.watch.protocol.Tick
import nl.markmaaktmedia.tandem.watch.protocol.Span
import nl.markmaaktmedia.tandem.watch.protocol.DeliveryCounter

/**
 * Starts and stops the recording of a night by itself. Listens to a slow stream of movement that the sensor hub collects while the
 * processor sleeps. In the hours a night can start, and all day for someone who measures their heart rate all day: that stream is also
 * what wakes [HeartTracker], and in the afternoon it can notice a nap.
 */
object AutoSleep : SensorEventListener {
    private const val TAG = "TandemWatchAutoSleep"
    private const val PERIOD_US = 200_000
    private const val BATCH_US = 4 * 60 * 1_000_000
    private const val MINUTE_MS = 60 * 1000L
    private const val BEDTIME_SETTING = "bedtime_mode"

    private val thread = HandlerThread("tandem-auto-sleep").apply { start() }
    private val handler = Handler(thread.looper)

    private var context: Context? = null
    private var sensors: SensorManager? = null
    private val naps = NapDetector()
    private var detector = SleepAutoDetector(::onWitness, ::onMinute)
    private var lastTickMs = 0L
    private var listening = false
    private var moving = false
    private var worn = true
    private var charging = false
    private var started = false
    private var clockOffsetMs = 0L
    private var recordingAutomatic = false

    /** Bedtime mode on the watch says more than lying still does, so a night it started also ends with it. */
    private var recordingBedtime = false
    private var bedtimeOn = false

    /** Stopped by hand during bedtime mode: that holds until the next time the mode goes on. */
    private var bedtimeDismissed = false

    private val bedtimeSetting = object : ContentObserver(handler) {
        override fun onChange(selfChange: Boolean) = updateBedtime()
    }

    private val accelDeliveries = DeliveryCounter()

    private var alarmSet = false
    private val windowAlarm = AlarmManager.OnAlarmListener {
        alarmSet = false
        PowerLog.count(Tick.ALARM)
        update()
    }

    private val phoneState = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            when (intent.action) {
                Intent.ACTION_SCREEN_ON -> handler.post { detector.onInteraction(System.currentTimeMillis()) }
                Intent.ACTION_BATTERY_CHANGED -> {
                    val plugged = intent.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0
                    handler.post {
                        if (plugged != charging) {
                            charging = plugged
                            if (plugged) HeartTracker.cancelMeasuring()
                            detector.setCharging(plugged)
                            updateMovement()
                            updateBedtime()
                        }
                    }
                }
                NotificationManager.ACTION_INTERRUPTION_FILTER_CHANGED -> handler.post { updateBedtime() }
            }
        }
    }

    fun start(from: Context) {
        val app = from.applicationContext
        handler.post {
            // Again on purpose: this also comes right after someone gave the permission a recording needs.
            if (started) {
                update()
                return@post
            }
            started = true
            context = app
            sensors = app.getSystemService(SensorManager::class.java)
            app.registerReceiver(phoneState, IntentFilter(Intent.ACTION_SCREEN_ON))
            app.registerReceiver(phoneState, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
            app.registerReceiver(phoneState, IntentFilter(NotificationManager.ACTION_INTERRUPTION_FILTER_CHANGED), Context.RECEIVER_EXPORTED)
            app.contentResolver.registerContentObserver(Settings.Global.getUriFor(BEDTIME_SETTING), false, bedtimeSetting)
            TrackingService.finishLeftover(app)
            update()
        }
    }

    fun stop() {
        handler.post {
            if (!started) return@post
            started = false
            stopListening()
            cancelAlarm()
            runCatching { context?.unregisterReceiver(phoneState) }
            context?.contentResolver?.unregisterContentObserver(bedtimeSetting)
        }
    }

    fun setEnabled(from: Context, on: Boolean) {
        val app = from.applicationContext
        TrackingStore(app).autoSleep = on
        Tracking.publishAutoSleep(on)
        // The sleep detection of the watch is only asked for while this is on.
        PassiveHealth.refresh(app)
        handler.post {
            if (!on && recordingAutomatic) TrackingService.stop(app)
            if (!on) {
                recordingAutomatic = false
                detector.reset()
            }
            update()
        }
    }

    /** A setting changed somewhere else. */
    fun refresh() {
        handler.post { update() }
    }

    fun onHeart(timeMs: Long, bpm: Int) {
        handler.post { naps.onHeart(timeMs, bpm) }
    }

    /** The watch itself says they fell asleep or woke up, at [changedAtMs]; it can say so long after. This may be the call that started the process. */
    fun onSystem(from: Context, asleep: Boolean, changedAtMs: Long) {
        start(from)
        handler.post {
            val now = System.currentTimeMillis()
            val app = context ?: return@post
            SleepLog.write(app, now, "the watch says ${if (asleep) "asleep" else "awake"} since ${SleepLog.clock(changedAtMs)}")
            detector.onSystem(asleep, minOf(changedAtMs, now), now)?.let(::act)
        }
    }

    /** Both ways of seeing sleep are written down, also the one that came second: that is how to tell which of them is right, and how late. */
    private fun onWitness(by: SleepWitness, atMs: Long) {
        val app = context ?: return
        TrackingService.note(if (by == SleepWitness.SYSTEM) "asleep_system" else "asleep_still")
        SleepLog.write(app, atMs, if (by == SleepWitness.SYSTEM) "asleep, by the watch" else "asleep, by lying still")
    }

    /** Asks at the end and not at the start: someone who just woke up is the one who knows. */
    private fun onMinute(startMs: Long, moved: Boolean, usable: Boolean) {
        val app = context ?: return
        val hour = Calendar.getInstance().get(Calendar.HOUR_OF_DAY)
        naps.setAllowed(TrackingStore(app).heartAllDay && !SleepAutoDetector.inWindow(hour) && Tracking.ui.value.active == null)
        naps.onMinute(startMs, moved, usable, Tracking.ui.value.stepsToday)?.let { NapQuestion.ask(app, it) }
    }

    fun onStoppedByHand() {
        handler.post {
            detector.onStoppedByHand(System.currentTimeMillis())
            recordingAutomatic = false
            recordingBedtime = false
            bedtimeDismissed = bedtimeOn
            update()
        }
    }

    private fun update() {
        val app = context ?: return
        val store = TrackingStore(app)
        val canRun = TrackingService.canRun(app)
        val enabled = store.autoSleep && canRun
        val allDay = store.heartAllDay && canRun
        val calendar = Calendar.getInstance()
        val hour = calendar.get(Calendar.HOUR_OF_DAY)
        val inWindow = SleepAutoDetector.inWindow(hour)
        detector.setAllowed(enabled && inWindow)
        naps.setSleepingHeart(store.sleepingHeart)
        // A night that is being recorded goes on after the window closes.
        if (allDay || (enabled && (inWindow || recordingAutomatic))) startListening() else stopListening()
        updateMovement()
        cancelAlarm()
        if (enabled || allDay) {
            val at = SystemClock.elapsedRealtime() + SleepAutoDetector.minutesToWindowChange(hour, calendar.get(Calendar.MINUTE)) * MINUTE_MS
            app.getSystemService(AlarmManager::class.java)
                .set(AlarmManager.ELAPSED_REALTIME_WAKEUP, at, "tandem:auto-sleep", windowAlarm, handler)
            alarmSet = true
        }
        updateBedtime()
    }

    private fun bedtimeNow(app: Context): Boolean {
        // Wear's own setting. It is not public API, so a later version may close it; bedtime mode also silences the watch, and that stays visible.
        val setting = runCatching { Settings.Global.getInt(app.contentResolver, BEDTIME_SETTING) == 1 }.getOrNull()
        return setting ?: (app.getSystemService(NotificationManager::class.java).currentInterruptionFilter != NotificationManager.INTERRUPTION_FILTER_ALL)
    }

    private fun updateBedtime() {
        val app = context ?: return
        val on = bedtimeNow(app)
        if (on != bedtimeOn) {
            bedtimeOn = on
            bedtimeDismissed = false
            Log.i(TAG, "Bedtime mode: $on")
            TrackingService.note(if (on) "bedtime_on" else "bedtime_off")
        }
        val hour = Calendar.getInstance().get(Calendar.HOUR_OF_DAY)
        val allowed = TrackingStore(app).autoSleep && TrackingService.canRun(app) && SleepAutoDetector.inWindow(hour)
        when {
            recordingBedtime && (!on || charging || !SleepAutoDetector.inWindow(hour)) -> {
                TrackingService.stop(app)
                recordingBedtime = false
                recordingAutomatic = false
                Log.i(TAG, "Bedtime is over")
            }
            on && allowed && !charging && !bedtimeDismissed && Tracking.ui.value.active == null -> {
                // Bedtime mode only says they are going to bed: the phone hears of sleep when the detector sees it.
                recordingBedtime = TrackingService.startAutomatic(app, System.currentTimeMillis(), asleep = false)
                recordingAutomatic = recordingBedtime
                Log.i(TAG, "Bedtime started a night: $recordingBedtime")
            }
        }
    }

    private fun cancelAlarm() {
        if (!alarmSet) return
        alarmSet = false
        context?.getSystemService(AlarmManager::class.java)?.cancel(windowAlarm)
    }

    private fun startListening() {
        if (listening) return
        val manager = sensors ?: return
        clockOffsetMs = System.currentTimeMillis() - SystemClock.elapsedRealtime()
        manager.getDefaultSensor(Sensor.TYPE_LOW_LATENCY_OFFBODY_DETECT, true)
            ?.let { manager.registerListener(this, it, SensorManager.SENSOR_DELAY_NORMAL, handler) }
        listening = true
        Log.i(TAG, "Listening")
    }

    private fun stopListening() {
        if (!listening) return
        sensors?.unregisterListener(this)
        listening = false
        moving = false
        PowerLog.set(Span.ACCEL, false)
        Log.i(TAG, "Not listening")
    }

    /** A watch on the charger or the nightstand can not start a night, so it need not wake up every few minutes to find that out. */
    private fun updateMovement() {
        val manager = sensors ?: return
        val accel = manager.getDefaultSensor(Sensor.TYPE_ACCELEROMETER, true) ?: manager.getDefaultSensor(Sensor.TYPE_ACCELEROMETER) ?: return
        val wanted = listening && (recordingAutomatic || (worn && !charging))
        if (wanted == moving) return
        moving = wanted
        PowerLog.set(Span.ACCEL, wanted)
        if (wanted) manager.registerListener(this, accel, PERIOD_US, BATCH_US, handler) else manager.unregisterListener(this, accel)
    }

    override fun onSensorChanged(event: SensorEvent) {
        when (event.sensor.type) {
            Sensor.TYPE_LOW_LATENCY_OFFBODY_DETECT -> {
                worn = event.values[0] > 0.5f
                PowerLog.set(Span.WORN, worn)
                if (!worn) HeartTracker.cancelMeasuring()
                detector.setWorn(worn)
                updateMovement()
            }
            Sensor.TYPE_ACCELEROMETER -> {
                val nowMs = SystemClock.elapsedRealtime()
                if (accelDeliveries.onValue(nowMs)) PowerLog.count(Tick.ACCEL_BATCH)
                if (nowMs - lastTickMs > MINUTE_MS) {
                    lastTickMs = nowMs
                    HeartTracker.tick()
                }
                val time = clockOffsetMs + event.timestamp / 1_000_000
                val g = SensorManager.GRAVITY_EARTH
                detector.onSample(time, event.values[0] / g, event.values[1] / g, event.values[2] / g)?.let(::act)
            }
        }
    }

    private fun act(decision: AutoSleepDecision) {
        val app = context ?: return
        when (decision) {
            is AutoSleepDecision.Start -> {
                // A recording someone started themselves is theirs to stop. It does keep what this would have done, to judge it by later.
                if (Tracking.ui.value.active != null) {
                    TrackingService.note("auto_start")
                    // A night that bedtime mode started is where this is the first sign of sleep; for any other it changes nothing.
                    WatchLink.setAsleep(true)
                    return
                }
                // Lying still before the recording counts as falling asleep. Since when the watch saw sleep is the opposite: as such a time, the
                // hours it was late would go into the night as lying awake.
                val stillSinceMs = if (decision.by == SleepWitness.STILL) decision.sinceMs else System.currentTimeMillis()
                recordingAutomatic = TrackingService.startAutomatic(app, stillSinceMs)
                Log.i(TAG, "A night started by ${decision.by}: $recordingAutomatic")
            }
            // Awake in the night: the night goes on, and so does the next fall asleep that pauses what they put on meanwhile.
            AutoSleepDecision.Awake -> {
                TrackingService.note("awake")
                SleepLog.write(app, System.currentTimeMillis(), "awake in the night")
                WatchLink.setAsleep(false)
            }
            is AutoSleepDecision.Again -> {
                TrackingService.note("asleep_again")
                SleepLog.write(app, System.currentTimeMillis(), "asleep again")
                WatchLink.setAsleep(true)
            }
            AutoSleepDecision.Stop -> {
                TrackingService.note("auto_stop")
                SleepLog.write(app, System.currentTimeMillis(), "up")
                // Only a night this started ends with it. One of bedtime mode or started by hand goes on, with the person awake in it.
                if (recordingBedtime || !recordingAutomatic) {
                    WatchLink.setAsleep(false)
                    return
                }
                TrackingService.stop(app)
                recordingAutomatic = false
                Log.i(TAG, "The night ended")
                update()
            }
        }
    }

    override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) = Unit
}
