package nl.markmaaktmedia.tandem.data

import android.content.Context
import androidx.datastore.core.DataStore
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.longPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.stringSetPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import org.json.JSONArray
import org.json.JSONObject
import nl.markmaaktmedia.tandem.ui.theme.AppFont
import nl.markmaaktmedia.tandem.ui.theme.Appearance
import nl.markmaaktmedia.tandem.ui.theme.ColourSeed
import nl.markmaaktmedia.tandem.ui.theme.PaletteStyle
import nl.markmaaktmedia.tandem.ui.theme.ThemeMode

/**
 * Set by the first run and the update timer, not by a person. The added tiles belong to this phone's Quick Settings, so on
 * another phone they would show checks for tiles that are not there.
 */
private val NotBackedUp = setOf("onboarded", "last_update_check", "dismissed_update", "added_tiles")

/** The settings stored as an Int, which a backup (JSON) cannot tell from a Long. */
private val IntKeys = setOf("tour_seen", "step_goal")

private val Context.store: DataStore<Preferences> by preferencesDataStore(name = "tandem")

/** Everything a person can change, in one place. */
class TandemPrefs(private val context: Context) {

    private val data get() = context.store.data

    private object Keys {
        val onboarded = booleanPreferencesKey("onboarded")
        val themeMode = stringPreferencesKey("theme_mode")
        val seed = stringPreferencesKey("seed")
        val style = stringPreferencesKey("palette_style")
        val pureBlack = booleanPreferencesKey("pure_black")
        val font = stringPreferencesKey("font")
        val deviceName = stringPreferencesKey("device_name")
        val mirrorNotifications = booleanPreferencesKey("mirror_notifications")
        val mirrorApps = stringSetPreferencesKey("mirror_apps")
        val mirrorAllApps = booleanPreferencesKey("mirror_all_apps")
        val mirrorExcluded = stringSetPreferencesKey("mirror_excluded")
        val screenshotPrompt = booleanPreferencesKey("screenshot_prompt")
        val sendScreenshots = booleanPreferencesKey("send_screenshots")
        val callMirror = booleanPreferencesKey("call_mirror")
        val batteryAlerts = booleanPreferencesKey("battery_alerts")
        val hotspotForMac = booleanPreferencesKey("hotspot_for_mac")
        val autoUpdateCheck = booleanPreferencesKey("auto_update_check")
        val dismissedUpdate = stringPreferencesKey("dismissed_update")
        val lastUpdateCheck = longPreferencesKey("last_update_check")
        val copyCodes = booleanPreferencesKey("copy_codes")
        val clipboardShizuku = booleanPreferencesKey("clipboard_shizuku")
        val tourSeen = androidx.datastore.preferences.core.intPreferencesKey("tour_seen")
        val tourLater = stringSetPreferencesKey("tour_later")
        val tourSkip = stringSetPreferencesKey("tour_skip")
        val tourRemindAt = longPreferencesKey("tour_remind_at")
        val remoteMedia = booleanPreferencesKey("remote_media")
        val remoteMouse = booleanPreferencesKey("remote_mouse")
        val deviceIcons = stringPreferencesKey("device_icons")
        val bluetoothMessages = booleanPreferencesKey("bluetooth_messages")
        val autoTailscale = booleanPreferencesKey("auto_tailscale")
        val pointerIn = booleanPreferencesKey("pointer_in")
        val mediaShare = booleanPreferencesKey("media_share")
        val mediaExcluded = stringSetPreferencesKey("media_excluded")
        val audioOutput = booleanPreferencesKey("audio_output")
        val screenSound = stringPreferencesKey("screen_sound")
        val screenSoundAsk = booleanPreferencesKey("screen_sound_ask")
        val screenSoundDevices = stringSetPreferencesKey("screen_sound_devices")
        val pinnedDevices = stringSetPreferencesKey("pinned_devices")
        val padSpeed = longPreferencesKey("pad_speed")
        val audioDelay = longPreferencesKey("audio_delay")
        val padScroll = longPreferencesKey("pad_scroll")
        val padHold = longPreferencesKey("pad_hold_ms")
        val focusShare = booleanPreferencesKey("focus_share")
        val healthShown = booleanPreferencesKey("health_shown")
        val nudgeMuted = stringSetPreferencesKey("nudge_muted")
        val stepGoal = intPreferencesKey("step_goal")
        val heartAllDay = booleanPreferencesKey("heart_all_day")
        val watchName = stringPreferencesKey("watch_name")
        val smartWake = booleanPreferencesKey("smart_wake")
        val wakeStrength = intPreferencesKey("wake_strength")
        val healthConnectWrite = booleanPreferencesKey("health_connect_write")
        val watchMouse = booleanPreferencesKey("watch_mouse")
        val watchSleepQuiet = booleanPreferencesKey("watch_sleep_quiet")
        val sleepPauseMusic = booleanPreferencesKey("sleep_pause_music")
        val sleepLockComputers = booleanPreferencesKey("sleep_lock_computers")
        val sleepMusicNeverAsk = booleanPreferencesKey("sleep_music_never_ask")
        val sleepMusicAskedAt = longPreferencesKey("sleep_music_asked_at")
        val focusFollowOnly = booleanPreferencesKey("focus_follow_only")
        val addedTiles = stringSetPreferencesKey("added_tiles")
    }

    val appearance: Flow<Appearance> = data.map { p ->
        Appearance(
            mode = p[Keys.themeMode]?.let { runCatching { ThemeMode.valueOf(it) }.getOrNull() } ?: ThemeMode.SYSTEM,
            seed = ColourSeed.fromKey(p[Keys.seed]),
            style = PaletteStyle.fromKey(p[Keys.style]),
            pureBlack = p[Keys.pureBlack] ?: false,
            font = p[Keys.font]?.let { runCatching { AppFont.valueOf(it) }.getOrNull() } ?: AppFont.SYSTEM,
        )
    }

    val onboarded: Flow<Boolean> = data.map { it[Keys.onboarded] ?: false }
    val deviceName: Flow<String?> = data.map { it[Keys.deviceName] }
    val mirrorNotifications: Flow<Boolean> = data.map { it[Keys.mirrorNotifications] ?: true }
    val mirrorAllApps: Flow<Boolean> = data.map { it[Keys.mirrorAllApps] ?: true }
    val mirrorApps: Flow<Set<String>> = data.map { it[Keys.mirrorApps] ?: emptySet() }
    /** With "all apps" on, these are the ones left out. */
    val mirrorExcluded: Flow<Set<String>> = data.map { it[Keys.mirrorExcluded] ?: emptySet() }
    val screenshotPrompt: Flow<Boolean> = data.map { it[Keys.screenshotPrompt] ?: true }
    /** A new screenshot goes to the clipboards of the devices that share the clipboard with this phone. */
    val sendScreenshots: Flow<Boolean> = data.map { it[Keys.sendScreenshots] ?: true }
    val callMirror: Flow<Boolean> = data.map { it[Keys.callMirror] ?: true }
    /** A notification here when another device is almost empty or fully charged. */
    val batteryAlerts: Flow<Boolean> = data.map { it[Keys.batteryAlerts] ?: true }
    val hotspotForMac: Flow<Boolean> = data.map { it[Keys.hotspotForMac] ?: false }
    val autoUpdateCheck: Flow<Boolean> = data.map { it[Keys.autoUpdateCheck] ?: true }
    val dismissedUpdate: Flow<String?> = data.map { it[Keys.dismissedUpdate] }
    val lastUpdateCheck: Flow<Long> = data.map { it[Keys.lastUpdateCheck] ?: 0L }
    val copyCodes: Flow<Boolean> = data.map { it[Keys.copyCodes] ?: true }
    /** With Shizuku every copy goes to the devices that share the clipboard (see ShizukuClipboard). On when Shizuku is there. */
    val clipboardShizuku: Flow<Boolean> = data.map { it[Keys.clipboardShizuku] ?: true }
    /** The tour of what Tandem can do (see SetupTour): the version last shown, what waits for later, what is not for this person, and when to remind. */
    val tourSeen: Flow<Int> = data.map { it[Keys.tourSeen] ?: 0 }
    val tourLater: Flow<Set<String>> = data.map { it[Keys.tourLater] ?: emptySet() }
    val tourSkip: Flow<Set<String>> = data.map { it[Keys.tourSkip] ?: emptySet() }
    val tourRemindAt: Flow<Long> = data.map { it[Keys.tourRemindAt] ?: 0L }
    /** Trackpad screen: the media buttons start off, the left and right buttons start on. */
    val remoteMedia: Flow<Boolean> = data.map { it[Keys.remoteMedia] ?: false }
    val remoteMouse: Flow<Boolean> = data.map { it[Keys.remoteMouse] ?: true }

    /** What plays on this phone shows on the Mac with controls, and what plays on the Mac shows here. */
    val mediaShare: Flow<Boolean> = data.map { it[Keys.mediaShare] ?: true }

    /** The Mac may play its sound through this phone. On by default: it only plays while the Mac asks, with a notification. */
    val audioOutput: Flow<Boolean> = data.map { it[Keys.audioOutput] ?: true }

    /** Where the sound of a screen that is looked at from here plays: "there" (on that device) or "here". */
    val screenSound: Flow<String> = data.map { it[Keys.screenSound] ?: "there" }
    /** With "there": ask, when headphones are in, whether it should come here this time. */
    val screenSoundAsk: Flow<Boolean> = data.map { it[Keys.screenSoundAsk] ?: true }
    /** The answers given with "Don't ask again", per device: "here" or "there". They go before the choice for all devices. */
    val screenSoundDevices: Flow<Map<String, String>> = data.map { prefs ->
        (prefs[Keys.screenSoundDevices] ?: emptySet()).associate { it.substringBefore('=') to it.substringAfter('=') }
    }

    /** Apps whose playback is never shared. Everything else is. */
    val mediaExcluded: Flow<Set<String>> = data.map { it[Keys.mediaExcluded] ?: emptySet() }

    /** Clipboard and notifications over Bluetooth when there is no network. On by default: it only listens. */
    val bluetoothMessages: Flow<Boolean> = data.map { it[Keys.bluetoothMessages] ?: true }

    /** Turn Tailscale on when a device cannot be reached on this network. On by default: it only happens for a device that is out of reach. */
    val autoTailscale: Flow<Boolean> = data.map { it[Keys.autoTailscale] ?: true }

    /** A computer's mouse and keyboard may be used on this phone, by pushing the pointer over the edge of its screen. Off until it is turned on. */
    val pointerIn: Flow<Boolean> = data.map { it[Keys.pointerIn] ?: false }

    /** The devices that were pinned, by id: they stay at the top of the list. */
    /** How fast the pointer follows the finger, in percent: 100 is as it was, 200 twice as far. */
    /** Which [nl.markmaaktmedia.tandem.audio.AudioDelay] the phone uses as a speaker, by position. */
    val audioDelay: Flow<Int> = data.map { (it[Keys.audioDelay] ?: 1L).toInt() }
    val padSpeed: Flow<Int> = data.map { (it[Keys.padSpeed] ?: DEFAULT_PAD_SPEED).toInt() }
    val padScroll: Flow<Int> = data.map { (it[Keys.padScroll] ?: DEFAULT_PAD_SCROLL).toInt() }

    /** How long a finger has to stay put on the pad before it holds the left button for a drag. */
    val padHoldMs: Flow<Int> = data.map { (it[Keys.padHold] ?: DEFAULT_PAD_HOLD_MS).toInt() }
    val pinnedDevices: Flow<Set<String>> = data.map { it[Keys.pinnedDevices] ?: emptySet() }

    /** Focus the same on every device. On by default: nothing happens until a Focus is turned on somewhere. */
    val focusShare: Flow<Boolean> = data.map { it[Keys.focusShare] ?: true }

    /** Off until asked for: a watch that can steer a computer is a way in to that computer. */
    val watchMouse: Flow<Boolean> = data.map { it[Keys.watchMouse] ?: false }
    val watchSleepQuiet: Flow<Boolean> = data.map { it[Keys.watchSleepQuiet] ?: true }
    /** Off until asked for: music that stops by itself is not something to get by surprise. */
    val sleepPauseMusic: Flow<Boolean> = data.map { it[Keys.sleepPauseMusic] ?: false }
    suspend fun setSleepPauseMusic(value: Boolean) = set(Keys.sleepPauseMusic, value)
    /** Off until asked for: someone else may be at the computer. */
    val sleepLockComputers: Flow<Boolean> = data.map { it[Keys.sleepLockComputers] ?: false }
    suspend fun setSleepLockComputers(value: Boolean) = set(Keys.sleepLockComputers, value)
    val sleepMusicNeverAsk: Flow<Boolean> = data.map { it[Keys.sleepMusicNeverAsk] ?: false }
    suspend fun setSleepMusicNeverAsk(value: Boolean) = set(Keys.sleepMusicNeverAsk, value)
    val sleepMusicAskedAt: Flow<Long> = data.map { it[Keys.sleepMusicAskedAt] ?: 0L }
    suspend fun setSleepMusicAskedAt(value: Long) = set(Keys.sleepMusicAskedAt, value)

    /** A paired watch shows Health by itself, so this only matters without one. */
    val healthShown: Flow<Boolean> = data.map { it[Keys.healthShown] ?: false }
    suspend fun setHealthShown(value: Boolean) = set(Keys.healthShown, value)

    /** Off until asked for: being woken earlier than your alarm is not something to get by surprise. */
    val smartWake: Flow<Boolean> = data.map { it[Keys.smartWake] ?: false }
    suspend fun setSmartWake(value: Boolean) = set(Keys.smartWake, value)

    /** How strong waking gently gets at its top, in per cent of the watch's motor. The watch gets it with the next alarm. */
    val wakeStrength: Flow<Int> = data.map { it[Keys.wakeStrength] ?: nl.markmaaktmedia.tandem.watch.protocol.Message.SmartWakeAlarm.DEFAULT_STRENGTH }
    suspend fun setWakeStrength(value: Int) = set(
        Keys.wakeStrength,
        value.coerceIn(nl.markmaaktmedia.tandem.watch.protocol.Message.SmartWakeAlarm.MIN_STRENGTH, nl.markmaaktmedia.tandem.watch.protocol.Message.SmartWakeAlarm.MAX_STRENGTH),
    )
    /** Off until asked for: what someone measures only goes to other apps when they say so. */
    val healthConnectWrite: Flow<Boolean> = data.map { it[Keys.healthConnectWrite] ?: false }
    suspend fun setHealthConnectWrite(value: Boolean) = set(Keys.healthConnectWrite, value)
    val heartAllDay: Flow<Boolean> = data.map { it[Keys.heartAllDay] ?: true }
    suspend fun setHeartAllDay(value: Boolean) = set(Keys.heartAllDay, value)

    /** Empty is the plain name, said in the language of each device. */
    val watchName: Flow<String?> = data.map { it[Keys.watchName]?.takeIf { name -> name.isNotBlank() } }
    suspend fun setWatchName(value: String) = set(Keys.watchName, value.trim().take(WATCH_NAME_MAX))
    val stepGoal: Flow<Int> = data.map { it[Keys.stepGoal] ?: DEFAULT_STEP_GOAL }
    suspend fun setStepGoal(value: Int) = set(Keys.stepGoal, value)

    /** The computers that may not nudge. A list of the ones that are off, so a new computer can do it from the start. */
    val nudgeMuted: Flow<Set<String>> = data.map { it[Keys.nudgeMuted].orEmpty() }
    suspend fun setNudgeAllowed(device: String, allowed: Boolean) {
        val now = nudgeMuted.first()
        set(Keys.nudgeMuted, if (allowed) now - device else now + device)
    }
    suspend fun setWatchMouse(value: Boolean) = set(Keys.watchMouse, value)
    suspend fun setWatchSleepQuiet(value: Boolean) = set(Keys.watchSleepQuiet, value)
    /** Only follow the other devices, and keep the Do Not Disturb of this phone to itself. */
    val focusFollowOnly: Flow<Boolean> = data.map { it[Keys.focusFollowOnly] ?: false }
    suspend fun setFocusShare(value: Boolean) = set(Keys.focusShare, value)
    suspend fun setFocusFollowOnly(value: Boolean) = set(Keys.focusFollowOnly, value)

    suspend fun setPinned(deviceId: String, pinned: Boolean) {
        context.store.edit { p ->
            val now = p[Keys.pinnedDevices] ?: emptySet()
            p[Keys.pinnedDevices] = if (pinned) now + deviceId else now - deviceId
        }
    }

    /**
     * The Quick Settings tiles Android said are added, by class name. Android has no call to ask this later, so it is what the
     * add dialog answered and what the tiles heard when they were added or removed.
     */
    val addedTiles: Flow<Set<String>> = data.map { it[Keys.addedTiles] ?: emptySet() }

    suspend fun setTileAdded(className: String, added: Boolean) {
        context.store.edit { p ->
            val now = p[Keys.addedTiles] ?: emptySet()
            p[Keys.addedTiles] = if (added) now + className else now - className
        }
    }

    /** The icon a person picked for a device, by device id. A device without an entry keeps its platform's icon. */
    val deviceIcons: Flow<Map<String, String>> = data.map { p -> parseIcons(p[Keys.deviceIcons]) }

    /**
     * Every setting as JSON, for backup. Keys are read from the store itself so a new setting
     * is included without touching this. What is left out is either per-install state or
     * something that would be wrong on another phone: the identity and pairings live in the
     * engine's own storage and never pass through here.
     */
    suspend fun settingsJson(): JSONObject {
        val settings = JSONObject()
        for ((key, value) in data.first().asMap()) {
            if (key.name in NotBackedUp) continue
            when (value) {
                is Boolean, is String, is Long, is Int -> settings.put(key.name, value)
                is Set<*> -> settings.put(key.name, JSONArray(value.map { it.toString() }))
            }
        }
        return settings
    }

    /**
     * Applies the settings of a backup. A number goes back as the kind of number it is here, or a key read as an Int would fail;
     * a value of another kind than the one stored now is left out.
     */
    suspend fun applySettings(settings: JSONObject) {
        context.store.edit { p ->
            val current = p.asMap().mapKeys { it.key.name }
            val keys = settings.keys()
            while (keys.hasNext()) {
                val name = keys.next()
                if (name in NotBackedUp) continue
                val now = current[name]
                when (val value = settings.get(name)) {
                    is Boolean -> if (now == null || now is Boolean) p[booleanPreferencesKey(name)] = value
                    is String -> if (now == null || now is String) p[stringPreferencesKey(name)] = value
                    is Number -> when {
                        now is Int || (now == null && name in IntKeys) -> p[intPreferencesKey(name)] = value.toInt()
                        now == null || now is Long -> p[longPreferencesKey(name)] = value.toLong()
                    }
                    is JSONArray -> if (now == null || now is Set<*>) {
                        p[stringSetPreferencesKey(name)] = (0 until value.length()).map { value.getString(it) }.toSet()
                    }
                }
            }
        }
    }

    /** Whether notifications from this app go to the other devices, whichever mode is on. */
    suspend fun mirrors(packageName: String): Boolean {
        val p = data.first()
        return if (p[Keys.mirrorAllApps] ?: true) packageName !in (p[Keys.mirrorExcluded] ?: emptySet())
        else packageName in (p[Keys.mirrorApps] ?: emptySet())
    }

    private suspend fun <T> set(key: Preferences.Key<T>, value: T) {
        context.store.edit { it[key] = value }
    }

    suspend fun setOnboarded(value: Boolean) = set(Keys.onboarded, value)
    suspend fun setThemeMode(value: ThemeMode) = set(Keys.themeMode, value.name)
    suspend fun setSeed(value: ColourSeed) = set(Keys.seed, value.storageKey)
    suspend fun setStyle(value: PaletteStyle) = set(Keys.style, value.storageKey)
    suspend fun setPureBlack(value: Boolean) = set(Keys.pureBlack, value)
    suspend fun setFont(value: AppFont) = set(Keys.font, value.name)
    suspend fun setDeviceName(value: String) = set(Keys.deviceName, value)
    suspend fun setMirrorNotifications(value: Boolean) = set(Keys.mirrorNotifications, value)
    suspend fun setMirrorAllApps(value: Boolean) = set(Keys.mirrorAllApps, value)
    suspend fun setScreenshotPrompt(value: Boolean) = set(Keys.screenshotPrompt, value)
    suspend fun setSendScreenshots(value: Boolean) = set(Keys.sendScreenshots, value)
    suspend fun setCallMirror(value: Boolean) = set(Keys.callMirror, value)
    suspend fun setBatteryAlerts(value: Boolean) = set(Keys.batteryAlerts, value)
    suspend fun setHotspotForMac(value: Boolean) = set(Keys.hotspotForMac, value)
    suspend fun setAutoUpdateCheck(value: Boolean) = set(Keys.autoUpdateCheck, value)
    suspend fun setLastUpdateCheck(value: Long) = set(Keys.lastUpdateCheck, value)
    suspend fun setDismissedUpdate(value: String) = set(Keys.dismissedUpdate, value)
    suspend fun setCopyCodes(value: Boolean) = set(Keys.copyCodes, value)
    suspend fun setClipboardShizuku(value: Boolean) = set(Keys.clipboardShizuku, value)
    suspend fun setTourSeen(value: Int) = set(Keys.tourSeen, value)
    suspend fun setTourLater(value: Set<String>) = set(Keys.tourLater, value)
    suspend fun setTourSkip(value: Set<String>) = set(Keys.tourSkip, value)
    suspend fun setTourRemindAt(value: Long) = set(Keys.tourRemindAt, value)
    suspend fun setRemoteMedia(value: Boolean) = set(Keys.remoteMedia, value)
    suspend fun setRemoteMouse(value: Boolean) = set(Keys.remoteMouse, value)
    suspend fun setAudioDelay(index: Int) = set(Keys.audioDelay, index.toLong())
    suspend fun setPadSpeed(percent: Int) = set(Keys.padSpeed, percent.toLong())
    suspend fun setPadScroll(percent: Int) = set(Keys.padScroll, percent.toLong())
    suspend fun setPadHoldMs(ms: Int) = set(Keys.padHold, ms.toLong())

    suspend fun resetPad() {
        context.store.edit {
            it.remove(Keys.padSpeed)
            it.remove(Keys.padScroll)
            it.remove(Keys.padHold)
        }
    }

    suspend fun setBluetoothMessages(value: Boolean) = set(Keys.bluetoothMessages, value)

    suspend fun setAutoTailscale(value: Boolean) = set(Keys.autoTailscale, value)

    suspend fun setPointerIn(value: Boolean) = set(Keys.pointerIn, value)
    suspend fun setMediaShare(value: Boolean) = set(Keys.mediaShare, value)
    suspend fun setAudioOutput(value: Boolean) = set(Keys.audioOutput, value)
    suspend fun setScreenSound(value: String) = set(Keys.screenSound, value)
    suspend fun setScreenSoundAsk(value: Boolean) = set(Keys.screenSoundAsk, value)
    suspend fun rememberScreenSound(device: String, answer: String) {
        context.store.edit { p ->
            val others = (p[Keys.screenSoundDevices] ?: emptySet()).filterNot { it.startsWith("$device=") }
            p[Keys.screenSoundDevices] = others.toSet() + "$device=$answer"
        }
    }
    suspend fun forgetScreenSoundDevices() {
        context.store.edit { it.remove(Keys.screenSoundDevices) }
    }

    suspend fun setMediaApp(packageName: String, allowed: Boolean) {
        context.store.edit { p ->
            val excluded = p[Keys.mediaExcluded] ?: emptySet()
            p[Keys.mediaExcluded] = if (allowed) excluded - packageName else excluded + packageName
        }
    }

    /** [icon] null goes back to the platform's own icon. */
    suspend fun setDeviceIcon(deviceId: String, icon: String?) {
        context.store.edit { p ->
            val icons = parseIcons(p[Keys.deviceIcons]).toMutableMap()
            if (icon == null) icons.remove(deviceId) else icons[deviceId] = icon
            p[Keys.deviceIcons] = JSONObject(icons as Map<*, *>).toString()
        }
    }

    private fun parseIcons(raw: String?): Map<String, String> {
        val root = runCatching { JSONObject(raw ?: "{}") }.getOrNull() ?: return emptyMap()
        return root.keys().asSequence().associateWith { root.optString(it) }.filterValues { it.isNotEmpty() }
    }

    /** Turns one app on or off. Which list changes depends on whether "all apps" is on. */
    suspend fun setMirrorApp(packageName: String, enabled: Boolean) {
        context.store.edit { p ->
            if (p[Keys.mirrorAllApps] ?: true) {
                val excluded = p[Keys.mirrorExcluded] ?: emptySet()
                p[Keys.mirrorExcluded] = if (enabled) excluded - packageName else excluded + packageName
            } else {
                val chosen = p[Keys.mirrorApps] ?: emptySet()
                p[Keys.mirrorApps] = if (enabled) chosen + packageName else chosen - packageName
            }
        }
    }

    companion object {
        const val DEFAULT_PAD_SPEED = 100L
        const val DEFAULT_PAD_SCROLL = 100L
        const val DEFAULT_PAD_HOLD_MS = 280L

        /** The same limit as the core's, so the name fits a row on every device. */
        const val WATCH_NAME_MAX = 40
        /** Where the research on steps and health stops finding much more per step. */
        const val DEFAULT_STEP_GOAL = 8000
        /** The goals that can be picked, here and on a computer, in steps of [STEP_GOAL_STEP]. */
        const val STEP_GOAL_MIN = 2000
        const val STEP_GOAL_MAX = 30000
        const val STEP_GOAL_STEP = 500
    }
}
