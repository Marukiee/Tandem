package nl.markmaaktmedia.tandem.engine

import android.Manifest
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.Settings
import androidx.core.app.NotificationCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import nl.markmaaktmedia.tandem.MainActivity
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.graph
import nl.markmaaktmedia.tandem.live.TandemAccessibilityService
import nl.markmaaktmedia.tandem.mirror.MirrorListener
import uniffi.tandem_core.TandemFeature

/**
 * What this phone does for the other devices and whether it is ready for it (see `Feature` in the core). The others grey out what will
 * not work, say why, and can ask this phone to open the page of its settings where it is turned on ([open]).
 */
object FeatureReport {
    /** Looks again every few seconds while Tandem runs: permissions are changed in the settings, outside the app. The core sends the list on only when it changed. */
    fun start(context: Context, scope: CoroutineScope) {
        scope.launch {
            while (true) {
                runCatching {
                    val features = current(context)
                    context.graph.host.engine?.setFeatures(features)
                    SetupTour.remindIfDue(context, features)
                }
                // A permission is changed by someone with the phone in their hand.
                delay(if (context.getSystemService(android.os.PowerManager::class.java).isInteractive) 5_000 else 60_000)
            }
        }
    }

    suspend fun current(context: Context): List<TandemFeature> {
        val list = mutableListOf<TandemFeature>()
        fun add(id: String, ready: Boolean, name: Int, why: Int, page: String) {
            list += TandemFeature(id, ready, context.getString(name), if (ready) "" else context.getString(why), if (ready) null else page)
        }
        val listener = Permissions.notificationAccess(context)
        add("control", accessibility(context), R.string.feature_control, R.string.feature_control_why, "accessibility")
        // The pointer of a computer pushed over to this phone: the switch in Tandem, and the accessibility service that plays it.
        val pointerOn = context.graph.prefs.pointerIn.first()
        // Off in Tandem itself: another device can turn it on from afar (see [SWITCH]).
        if (!pointerOn) add("pointer", false, R.string.feature_pointer, R.string.feature_pointer_off, SWITCH + "pointer")
        else add("pointer", accessibility(context), R.string.feature_pointer, R.string.feature_control_why, "accessibility")
        add("notifications", listener, R.string.feature_notifications, R.string.feature_listener_why, "notification-access")
        // Codes copied on the computers. Since Android 15 the code in a notification is hidden from Tandem, so there it comes from the text
        // itself (SmsBridge), which needs the permission of Messages; before, the notification access is enough.
        val hidden = android.os.Build.VERSION.SDK_INT >= 35
        val sms = nl.markmaaktmedia.tandem.messages.SmsAccess.available(context)
        if (!context.graph.prefs.mirrorNotifications.first()) {
            list += TandemFeature("codes", false, context.getString(R.string.feature_codes), context.getString(R.string.feature_codes_off), SWITCH + "notifications")
        } else if (hidden && sms) {
            add("codes", nl.markmaaktmedia.tandem.messages.SmsAccess.granted(context), R.string.feature_codes, R.string.feature_codes_why_sms, "messages")
        } else if (!hidden) {
            add("codes", listener, R.string.feature_codes, R.string.feature_listener_why, "notification-access")
        }
        add("media", listener, R.string.feature_media, R.string.feature_listener_why, "notification-access")
        add("calls", Permissions.phone(context), R.string.feature_calls, R.string.feature_calls_why, "access")
        // The list of calls beside the messages on a computer: the call log, a permission of its own (restricted outside a store).
        add("calls.history", nl.markmaaktmedia.tandem.messages.CallHistory.allowed(context), R.string.feature_call_history, R.string.feature_call_history_why, "access")
        // Universal Call: the sound of a call on a computer, which only the Shizuku process may read and play into.
        add(
            "universal.call",
            nl.markmaaktmedia.tandem.hotspot.HotspotModule.get(context).shizuku.refresh() == nl.markmaaktmedia.tandem.hotspot.ShizukuState.Ready,
            R.string.feature_universal_call, R.string.feature_universal_call_why, "shizuku",
        )
        add("files", Environment.isExternalStorageManager(), R.string.feature_files, R.string.feature_files_why, "all-files")
        add("camera", Permissions.camera(context), R.string.feature_camera, R.string.feature_camera_why, "access")
        // What another device starts here (a second screen, the camera, this screen) opens by itself instead of as a notification to tap.
        add("open", BackgroundStart.allowed(context), R.string.feature_open, R.string.feature_open_why, "overlay")
        add("microphone", Permissions.isGranted(context, Manifest.permission.RECORD_AUDIO), R.string.feature_microphone, R.string.feature_microphone_why, "access")
        add("background", Permissions.batteryUnrestricted(context), R.string.feature_background, R.string.feature_background_why, "battery")
        add("bluetooth", Permissions.bluetooth(context), R.string.feature_bluetooth, R.string.feature_bluetooth_why, "access")
        add("alerts", Permissions.notifications(context), R.string.feature_alerts, R.string.feature_alerts_why, "app-notifications")
        // Total silence also silences alarms, which is what it rings as. Turned off on the phone itself, so nothing to open from elsewhere.
        val silent = context.getSystemService(NotificationManager::class.java).currentInterruptionFilter == NotificationManager.INTERRUPTION_FILTER_NONE
        list += TandemFeature("ring", !silent, context.getString(R.string.feature_ring), if (silent) context.getString(R.string.feature_ring_why) else "", null)
        // The sheet of the system saves what a computer hands over, on every phone: nothing here can be missing for it.
        list += TandemFeature("wifi.join", true, context.getString(R.string.feature_wifi_join), "", null)
        if (nl.markmaaktmedia.tandem.messages.SmsAccess.available(context)) {
            add("messages", nl.markmaaktmedia.tandem.messages.SmsAccess.granted(context), R.string.feature_messages, R.string.feature_messages_why, "messages")
        }
        // Focus: the switch in Tandem, and access to Do Not Disturb for the mode of its own that follows the other devices.
        if (!context.graph.prefs.focusShare.first()) {
            list += TandemFeature("focus", false, context.getString(R.string.feature_focus), context.getString(R.string.feature_focus_off), SWITCH + "focus")
        } else {
            add("focus", FocusMode.canUse(context), R.string.feature_focus, R.string.feature_focus_why, "dnd-access")
        }
        return list
    }

    /** Tandem's accessibility service is switched on, whether or not Android has bound it yet. */
    fun accessibility(context: Context): Boolean {
        if (TandemAccessibilityService.instance != null) return true
        val enabled = Settings.Secure.getString(context.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES) ?: return false
        val own = ComponentName(context, TandemAccessibilityService::class.java)
        return enabled.split(':').any { ComponentName.unflattenFromString(it) == own }
    }

    /** The screen that turns `page` on. Permissions Android asks for itself go to Tandem's own page, where a press asks. */
    fun intent(context: Context, page: String): Intent {
        val pkg = Uri.parse("package:${context.packageName}")
        val intent = when (page) {
            "accessibility" -> Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)
            "notification-access" -> Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
                .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, ComponentName(context, MirrorListener::class.java).flattenToString())
            "all-files" -> Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, pkg)
            "overlay" -> Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, pkg)
            "battery" -> Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, pkg)
            "app-notifications" -> Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
            "messages" -> nl.markmaaktmedia.tandem.messages.MessagesAccessActivity.intent(context, null)
            "dnd-access" -> FocusMode.accessIntent()
            "shizuku" -> MainActivity.internalIntent(context).setAction(MainActivity.ACTION_OPEN_SHIZUKU).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            // Single top: with Tandem already open, Android otherwise only brings it to the front and never hands it the intent, so the
            // page of the setting was not opened.
            "sharing" -> MainActivity.internalIntent(context).setAction(MainActivity.ACTION_OPEN_SHARING).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            else -> MainActivity.internalIntent(context).setAction(MainActivity.ACTION_OPEN_ACCESS).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        }
        // A page that this phone does not have falls back to the app's own settings.
        return if (intent.resolveActivity(context.packageManager) != null) intent else Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, pkg)
    }

    /**
     * A page that is a switch of Tandem itself and not a setting of Android: `switch:` and the feature. Another device turns it on from
     * afar instead of opening a page here, and this phone says so. A permission of Android can only be given here, by the person.
     */
    const val SWITCH = "switch:"

    /** Turns on the switch of Tandem behind `page` (see [SWITCH]), here and without a word: for the person on this phone. */
    fun switchOn(context: Context, page: String): Boolean {
        val feature = page.removePrefix(SWITCH)
        if (feature == page) return false
        context.graph.scope.launch {
            when (feature) {
                "pointer" -> context.graph.prefs.setPointerIn(true)
                "focus" -> context.graph.prefs.setFocusShare(true)
                "notifications" -> context.graph.prefs.setMirrorNotifications(true)
            }
        }
        return true
    }

    /** The same for another device that asked, which this phone then says. True when `page` was a switch. */
    private fun turnOn(context: Context, page: String, from: String?): Boolean {
        val feature = page.removePrefix(SWITCH)
        if (feature == page) return false
        val name = when (feature) {
            "pointer" -> R.string.feature_pointer
            "focus" -> R.string.feature_focus
            "notifications" -> R.string.feature_codes
            else -> return true
        }
        switchOn(context, page)
        val who = from?.let { context.graph.host.device(it)?.name } ?: context.getString(R.string.feature_device_fallback)
        val notification = NotificationCompat.Builder(context, Channels.CAPTURE)
            .setSmallIcon(R.drawable.ic_stat_tandem)
            .setContentTitle(context.getString(R.string.feature_switched_title, who))
            .setContentText(context.getString(name))
            .setAutoCancel(true)
            .setTimeoutAfter(60_000)
            .build()
        context.getSystemService(NotificationManager::class.java).notify(0x5355, notification)
        return true
    }

    /** Opens `page` here: at once with Tandem in front, otherwise as a heads-up to tap, since an app may not open a screen from behind. */
    fun open(context: Context, page: String, from: String?) {
        if (turnOn(context, page, from)) return
        val target = intent(context, page).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (context.graph.appVisible) {
            runCatching { context.startActivity(target) }
            return
        }
        val name = from?.let { context.graph.host.device(it)?.name } ?: context.getString(R.string.feature_device_fallback)
        val tap = PendingIntent.getActivity(context, 0x5354, target, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val notification = NotificationCompat.Builder(context, Channels.CAPTURE)
            .setSmallIcon(R.drawable.ic_stat_tandem)
            .setContentTitle(context.getString(R.string.feature_open_title, name))
            .setContentText(context.getString(R.string.feature_open_text))
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setContentIntent(tap)
            .setAutoCancel(true)
            .setTimeoutAfter(300_000)
            .build()
        context.getSystemService(NotificationManager::class.java).notify(0x5354, notification)
    }
}
