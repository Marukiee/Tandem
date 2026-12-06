package nl.markmaaktmedia.tandem.ui.screens

import android.content.Context
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.ui.Route
import nl.markmaaktmedia.tandem.ui.routeBounds
import nl.markmaaktmedia.tandem.ui.routeKey
import nl.markmaaktmedia.tandem.graph
import nl.markmaaktmedia.tandem.engine.asReachable
import nl.markmaaktmedia.tandem.engine.quiet
import nl.markmaaktmedia.tandem.ui.components.ActionRow
import nl.markmaaktmedia.tandem.ui.components.SwitchRow
import nl.markmaaktmedia.tandem.ui.components.ActionTile
import nl.markmaaktmedia.tandem.ui.components.platformName
import nl.markmaaktmedia.tandem.ui.components.BatteryRing
import nl.markmaaktmedia.tandem.ui.components.DeviceGlyph
import nl.markmaaktmedia.tandem.ui.components.DeviceIconPicker
import nl.markmaaktmedia.tandem.ui.components.rememberTransferActions
import nl.markmaaktmedia.tandem.ui.components.rememberPickedIcon
import nl.markmaaktmedia.tandem.ui.theme.TandemMotion
import nl.markmaaktmedia.tandem.ui.components.PrimaryPillButton
import nl.markmaaktmedia.tandem.ui.components.SecondaryPillButton
import nl.markmaaktmedia.tandem.ui.components.SectionHeader
import nl.markmaaktmedia.tandem.ui.components.SettingsGroup
import nl.markmaaktmedia.tandem.ui.components.StatusChip
import nl.markmaaktmedia.tandem.ui.components.SwitchRow
import nl.markmaaktmedia.tandem.ui.components.TandemConfirmDialog
import nl.markmaaktmedia.tandem.ui.components.TandemIconButton
import nl.markmaaktmedia.tandem.ui.components.TransferRow
import nl.markmaaktmedia.tandem.ui.components.routeName
import nl.markmaaktmedia.tandem.ui.theme.CardSquircle
import nl.markmaaktmedia.tandem.ui.theme.LocalTandemExtraColors
import nl.markmaaktmedia.tandem.ui.theme.TandemIcons
import uniffi.tandem_core.TandemNetKind
import uniffi.tandem_core.TandemPlatform
import uniffi.tandem_core.TandemShareOrigin

@Composable
fun DeviceDetailScreen(id: String, onBack: () -> Unit, onRemote: (String) -> Unit, onScreen: (String) -> Unit = {}, onDisplay: (String) -> Unit = {}, onTerminal: (String) -> Unit = {}, onSettings: (String) -> Unit = {}, onPresentation: (String) -> Unit = {}) {
    val context = LocalContext.current
    val host = context.graph.host
    val devices by host.devices.collectAsState()
    val selfInactive by host.selfInactive.collectAsState()
    val transfers by host.transfers.collectAsState()
    val found = devices.firstOrNull { it.id == id }
    // While it, or this phone, is inactive the page is the page of a device that is away: only ringing it goes through, so only that
    // part of the page sees the device as it is.
    val quiet = found?.quiet(selfInactive) == true
    val device = found?.asReachable(selfInactive)
    val quietWhy = if (selfInactive) R.string.inactive_self_off_sub else R.string.inactive_off_sub
    val scope = rememberCoroutineScope()
    var choosingIcon by remember { mutableStateOf(false) }
    val asleep = device?.let { !it.online && it.status.asleep == true } == true
    val pickedIcon = rememberPickedIcon(id)

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) scope.launch { host.sendUris(uris, listOf(id), TandemShareOrigin.Files, askSpace = true) }
    }

    if (device == null || found == null) {
        // Removed while looking at it.
        androidx.compose.runtime.LaunchedEffect(Unit) { onBack() }
        return
    }

    fun set(clipboard: Boolean? = null, autoAccept: Boolean? = null, notifications: Boolean? = null) {
        host.engine?.setDeviceSettings(
            device.id,
            clipboard ?: device.clipboardEnabled,
            autoAccept ?: device.autoAccept,
            notifications ?: device.notificationsEnabled,
        )
        host.refreshDevices()
    }

    Column(
        Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding().verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(Modifier.fillMaxWidth().padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            TandemIconButton(TandemIcons.Back, stringResource(R.string.action_back), onBack)
        }

        // The header card and, when there is one, the card of the player under it. No spacing of their own between the two: the player
        // brings its gap inside, so a closed player leaves no empty gap behind.
        Column(Modifier.fillMaxWidth()) {
        Column(Modifier.fillMaxWidth().clip(CardSquircle).background(MaterialTheme.colorScheme.surfaceContainer).padding(vertical = 20.dp)) {
            Column(Modifier.padding(horizontal = 20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    DeviceGlyph(
                        device.platform, device.online, size = 68.dp, deviceId = device.id,
                        onClick = { choosingIcon = !choosingIcon },
                        onClickLabel = stringResource(R.string.icon_change),
                    )
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(device.name, style = MaterialTheme.typography.headlineSmall, maxLines = 2)
                        Text(
                            listOfNotNull(device.appVersion?.let { "Tandem $it" }, platformName(device.platform)).joinToString(" · "),
                            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    nl.markmaaktmedia.tandem.ui.components.ArrivingBattery(device.status.battery) { BatteryRing(it, size = 68.dp, connected = device.online) }
                }
                androidx.compose.animation.AnimatedVisibility(
                    visible = choosingIcon,
                    enter = androidx.compose.animation.fadeIn(TandemMotion.fadeSpec()) + androidx.compose.animation.expandVertically(TandemMotion.sizeSpring()),
                    exit = androidx.compose.animation.fadeOut(TandemMotion.fadeSpec()) + androidx.compose.animation.shrinkVertically(TandemMotion.sizeSpring()),
                ) {
                    DeviceIconPicker(
                        picked = pickedIcon,
                        onPick = { scope.launch { context.graph.prefs.setDeviceIcon(device.id, it) } },
                    )
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    StatusChip(
                        when {
                            quiet -> TandemIcons.Power
                            device.online -> TandemIcons.Check
                            device.ble -> TandemIcons.Bluetooth
                            asleep -> TandemIcons.Sleep
                            else -> TandemIcons.Close
                        },
                        stringResource(
                            when {
                                quiet -> R.string.status_inactive
                                device.online -> R.string.status_online
                                device.ble -> R.string.status_bluetooth
                                asleep -> R.string.status_asleep
                                else -> R.string.status_offline
                            },
                        ),
                        tint = when {
                            device.online -> LocalTandemExtraColors.current.online
                            device.ble -> MaterialTheme.colorScheme.primary
                            else -> MaterialTheme.colorScheme.onSurfaceVariant
                        },
                    )
                    if (nl.markmaaktmedia.tandem.ui.components.rememberViaHotspot(device)) {
                        StatusChip(TandemIcons.Hotspot, stringResource(R.string.route_hotspot_long), tint = MaterialTheme.colorScheme.primary)
                    } else {
                        device.route?.takeIf { device.online }?.let { StatusChip(TandemIcons.Lan, routeName(it)) }
                    }
                    device.rttMs?.takeIf { device.online }?.let { StatusChip(TandemIcons.Sync, "$it ms") }
                    device.status.network?.takeIf { device.online }?.let { n ->
                        StatusChip(
                            if (n.kind == TandemNetKind.CELLULAR) TandemIcons.Cellular else TandemIcons.Wifi,
                            when (n.kind) {
                                TandemNetKind.WIFI -> "Wi-Fi"
                                TandemNetKind.CELLULAR -> stringResource(R.string.net_mobile)
                                TandemNetKind.ETHERNET -> "Ethernet"
                                TandemNetKind.NONE -> stringResource(R.string.net_none)
                                TandemNetKind.OTHER -> stringResource(R.string.net_other)
                            },
                        )
                    }
                    if (device.status.dnd == true && device.status.sound == null) StatusChip(TandemIcons.Dnd, stringResource(R.string.status_dnd))
                    if (device.status.hotspot == true) StatusChip(TandemIcons.Hotspot, stringResource(R.string.status_hotspot_on), tint = MaterialTheme.colorScheme.primary)
                }
            }
        }
        // What the device is playing, with the buttons for it, as a card of its own: it grows when it starts and shrinks when it stops.
        nl.markmaaktmedia.tandem.ui.components.NowPlayingSection(device)
        }

        // Without a network: the clipboard still goes over Bluetooth, and a sleeping device on a cable may be woken.
        val wakeMac = device.status.wakeMac
        if (!device.online && (device.ble || (asleep && wakeMac != null))) {
            Row(Modifier.fillMaxWidth().height(IntrinsicSize.Max), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                if (device.ble) {
                    ActionTile(TandemIcons.Paste, stringResource(R.string.tile_clipboard), {
                        // Over Bluetooth only text fits.
                        val text = (host.readClipboard() as? nl.markmaaktmedia.tandem.engine.EngineHost.LocalClip.Text)?.text
                        if (text != null) scope.launch { host.sendClipboard(listOf(id), text) }
                    }, Modifier.weight(1f).fillMaxHeight(), primary = true)
                }
                if (asleep && wakeMac != null) {
                    ActionTile(TandemIcons.Power, stringResource(R.string.action_wake), {
                        scope.launch {
                            val sent = nl.markmaaktmedia.tandem.engine.WakeOnLan.send(context, wakeMac)
                            android.widget.Toast.makeText(
                                context, context.getString(if (sent) R.string.wake_sent else R.string.wake_failed), android.widget.Toast.LENGTH_LONG,
                            ).show()
                        }
                    }, Modifier.weight(1f).fillMaxHeight())
                }
            }
            if (asleep && wakeMac != null) {
                Text(
                    stringResource(R.string.wake_hint),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 8.dp),
                )
            }
        }

        // Sending: the two things a phone sends most, as the rows of a group like the rest of the page. Files also go to a device that is
        // away: they wait in the queue (P3) and go when it is back. The clipboard is of the moment, so that row needs the device.
        run {
            SectionHeader(stringResource(R.string.section_send), top = 12.dp, bottom = 0.dp)
            SettingsGroup {
                if (quiet) {
                    // Not in the queue either: it would refuse the files when it is back.
                    nl.markmaaktmedia.tandem.ui.components.ControlRow(
                        0, 2, TandemIcons.Upload, stringResource(R.string.row_send_files), stringResource(R.string.send_files_sub),
                        ready = false, onClick = {}, whyNot = quietWhy,
                    )
                } else {
                    ActionRow(
                        0, 2, TandemIcons.Upload, stringResource(R.string.row_send_files),
                        stringResource(if (device.online) R.string.send_files_sub else R.string.send_files_sub_away), { picker.launch(arrayOf("*/*")) },
                        iconTint = MaterialTheme.colorScheme.onPrimary, iconContainer = MaterialTheme.colorScheme.primary,
                    )
                }
                // Sent right here, so a button like Lock, not the arrow of a page. A copied text is not kept for later (it belongs to a moment),
                // so for a device that is away the row is grey and says why instead of being gone.
                nl.markmaaktmedia.tandem.ui.components.ButtonRow(
                    1, 2, TandemIcons.Paste, stringResource(R.string.row_send_clipboard), stringResource(R.string.send_clipboard_sub),
                    button = stringResource(R.string.send_clipboard_button), buttonIcon = TandemIcons.Upload, ready = device.online,
                    whyNot = if (quiet) quietWhy else R.string.offline_clipboard,
                    onClick = {
                        val clip = host.readClipboard()
                        if (clip == null) {
                            android.widget.Toast.makeText(context, R.string.send_clipboard_empty, android.widget.Toast.LENGTH_SHORT).show()
                        } else {
                            scope.launch { host.sendClipboard(listOf(id), clip) }
                        }
                    },
                )
            }
        }

        // Control: what is done with the other device from here (the trackpad, its screen, a terminal on it, its files). Each row is there
        // and grey, with what is missing written under it, until it can work.
        val computer = device.platform == TandemPlatform.MAC_OS || device.platform == TandemPlatform.LINUX || device.platform == TandemPlatform.WINDOWS
        val showFiles = device.online && "files" in device.caps
        // A computer that can make a screen of its own for this phone: the row is there when it says so, and not as a grey one that cannot work.
        val showDisplay = computer && "screen.extend" in device.caps
        // Locked, and it lets this phone unlock it (a computer whose person switched that on): the row is there only then.
        val showUnlock = computer && device.online && device.status.unlock == true && device.status.locked == true
        // Lock and unlock are one place: what is locked and can be opened from here offers that instead.
        val showLock = !showUnlock && (computer || device.online)
        // Another phone: its screen here, to look at and touch. Also there while it is away, grey, so a tap says what it needs.
        val phone = device.platform == TandemPlatform.ANDROID
        // An inactive phone that is connected can still be rung, and nothing else of the group works.
        val ringOnly = !computer && quiet && found.online
        val controlRows = (if (computer) 5 else if (device.online) 2 else if (ringOnly) 1 else 0) + (if (showFiles) 1 else 0) + (if (showDisplay) 1 else 0) +
            (if (showUnlock || showLock) 1 else 0) + (if (phone) 1 else 0)
        if (controlRows > 0) {
            SectionHeader(stringResource(R.string.section_control), top = 12.dp, bottom = 0.dp)
            SettingsGroup {
                var row = 0
                if (showUnlock) {
                    ActionRow(
                        row++, controlRows, TandemIcons.Key, stringResource(R.string.unlock_row_title), stringResource(R.string.unlock_row_sub),
                        {
                            val activity = context as? android.app.Activity
                            if (activity != null) {
                                nl.markmaaktmedia.tandem.screen.UnlockPrompt.ask(
                                    activity, device.name,
                                    onYes = { scope.launch { runCatching { host.engine?.unlock(id) } } },
                                    onNo = {},
                                )
                            }
                        },
                        iconTint = MaterialTheme.colorScheme.onPrimary, iconContainer = MaterialTheme.colorScheme.primary,
                    )
                }
                if (phone) {
                    nl.markmaaktmedia.tandem.ui.components.ControlPhoneRow(
                        row++, controlRows, device, { onScreen(id) }, Modifier.routeBounds(routeKey(Route.Screen(id))),
                    )
                }
                if (computer) {
                    nl.markmaaktmedia.tandem.ui.components.ControlRow(
                        row++, controlRows, TandemIcons.Mouse, stringResource(R.string.tile_trackpad), stringResource(R.string.trackpad_row_sub),
                        ready = device.online, onClick = { onRemote(id) }, modifier = Modifier.routeBounds(routeKey(Route.Remote(id))),
                        whyNot = if (quiet) quietWhy else R.string.offline_trackpad,
                    )
                    nl.markmaaktmedia.tandem.ui.components.ControlComputerRow(
                        row++, controlRows, device, { onScreen(id) }, Modifier.routeBounds(routeKey(Route.Screen(id))),
                    )
                    if (showDisplay) {
                        nl.markmaaktmedia.tandem.ui.components.ControlRow(
                            row++, controlRows, TandemIcons.Desktop, stringResource(R.string.tile_display), stringResource(R.string.display_row_sub),
                            ready = device.online, onClick = { onDisplay(id) }, modifier = Modifier.routeBounds(routeKey(Route.Display(id))),
                            whyNot = if (quiet) quietWhy else R.string.offline_display,
                        )
                    }
                    nl.markmaaktmedia.tandem.ui.components.ControlRow(
                        row++, controlRows, TandemIcons.Tv, stringResource(R.string.presentation_title), stringResource(R.string.presentation_row_sub),
                        ready = device.online, onClick = { onPresentation(id) }, modifier = Modifier.routeBounds(routeKey(Route.Presentation(id))),
                        whyNot = if (quiet) quietWhy else R.string.offline_trackpad,
                    )
                    nl.markmaaktmedia.tandem.ui.components.TerminalRow(row++, controlRows, device, { onTerminal(id) })
                    // Keep awake there, switched from here: the switch shows what that computer says it is. An older Tandem there has none,
                    // which is said when it is tapped.
                    SwitchRow(
                        row++, controlRows, TandemIcons.Coffee, stringResource(R.string.keep_awake_title), stringResource(R.string.keep_awake_sub),
                        checked = device.status.awake == true,
                        onChange = { on ->
                            val why = when {
                                quiet -> context.getString(quietWhy)
                                !device.online -> context.getString(R.string.keep_awake_offline)
                                device.status.awake == null -> context.getString(R.string.keep_awake_update, device.name)
                                else -> null
                            }
                            if (why != null) android.widget.Toast.makeText(context, why, android.widget.Toast.LENGTH_SHORT).show()
                            else scope.launch { runCatching { host.engine?.keepAwake(id, on) } }
                        },
                    )
                } else if (device.online || ringOnly) {
                    // Done right here, so a button, with the same name as on every device.
                    val ringing by nl.markmaaktmedia.tandem.engine.FindDevices.ringing.collectAsState()
                    val on = id in ringing
                    nl.markmaaktmedia.tandem.ui.components.ButtonRow(
                        row++, controlRows, TandemIcons.Ring, stringResource(R.string.find_play), stringResource(R.string.find_play_sub),
                        button = stringResource(if (on) R.string.find_button_stop else R.string.find_button_play), buttonIcon = TandemIcons.Ring,
                        ready = true, whyNot = null,
                        onClick = { nl.markmaaktmedia.tandem.engine.FindDevices.ring(context, id, !on) },
                    )
                    if (device.online) nl.markmaaktmedia.tandem.ui.components.SoundModeRow(row++, controlRows, device)
                }
                if (showLock) nl.markmaaktmedia.tandem.ui.components.LockRow(row++, controlRows, device)
                // Its files, in the Files app of the system, next to the storage of this phone.
                if (showFiles) {
                    ActionRow(
                        row++, controlRows, TandemIcons.Folder, stringResource(R.string.files_browse), stringResource(R.string.files_browse_sub),
                        { nl.markmaaktmedia.tandem.files.TandemDocumentsProvider.open(context, id) },
                    )
                }
            }
        }

        // A sound to find a computer by, and where it was last seen.
        if (computer) nl.markmaaktmedia.tandem.ui.components.FindComputerSection(found)

        // The watch of that phone, which only talks to that phone. Not on the phone it left, which still says it has one.
        val localWatch by context.graph.watch.state.collectAsState()
        val watchHere = pickWatch(localWatch.paired, localWatch.present, watchHolders(devices)) == WatchPick.Remote(id)
        device.status.watch?.takeIf { it.paired && watchHere }?.let { watch ->
            SectionHeader(stringResource(R.string.settings_cat_watch), top = 12.dp, bottom = 0.dp)
            SettingsGroup {
                nl.markmaaktmedia.tandem.ui.components.ButtonRow(
                    0, 1, TandemIcons.Ring, stringResource(R.string.find_play),
                    when {
                        !watch.online -> stringResource(R.string.watch_not_connected)
                        watch.level != null -> stringResource(if (watch.charging) R.string.watch_battery_charging else R.string.watch_battery, watch.level!!.toInt())
                        else -> stringResource(R.string.watch_find_sub)
                    },
                    button = stringResource(if (watch.ringing) R.string.find_button_stop else R.string.find_button_play), buttonIcon = TandemIcons.Ring,
                    ready = found.online && watch.online, whyNot = R.string.watch_not_connected,
                    onClick = { scope.launch { runCatching { host.engine?.ringWatch(id, !watch.ringing) } } },
                )
            }
        }

        // What does not work on it now, and the button that turns it on there.
        FeatureNotice(device)

        nl.markmaaktmedia.tandem.wifi.WifiDeviceSection(device)

        // Showing this phone's screen or camera on it, and what it may ask for.
        nl.markmaaktmedia.tandem.live.LiveDeviceSection(device)

        // Everything that is set for this device has a page of its own, so this one is for what it does now. It has a
        // header like the other groups on the page, so it reads as one of them.
        SectionHeader(stringResource(R.string.section_preferences), top = 12.dp, bottom = 0.dp)
        SettingsGroup {
            ActionRow(
                0, 1, TandemIcons.Settings, stringResource(R.string.device_settings_title),
                stringResource(R.string.device_settings_sub), { onSettings(id) },
            )
        }

        // Recent transfers with this device, under its settings: the list grows, and the settings should not move further down.
        val recent = transfers.filter { it.peer == id }.take(5)
        if (recent.isNotEmpty()) {
            SectionHeader(stringResource(R.string.section_recent), top = 12.dp, bottom = 0.dp)
            SettingsGroup {
                recent.forEach { item ->
                    Column(Modifier.fillMaxWidth().clip(CardSquircle).background(MaterialTheme.colorScheme.surfaceContainer)) {
                        TransferRow(
                            item, device.name, rememberTransferActions(item, onRemove = { host.removeTransfer(item.id) }),
                            dragOut = if (item.incoming && item.state == nl.markmaaktmedia.tandem.engine.TransferItem.State.Done) listOfNotNull(item.location) else null,
                        )
                    }
                }
            }
        }
        Spacer(Modifier.height(24.dp))
    }
}
