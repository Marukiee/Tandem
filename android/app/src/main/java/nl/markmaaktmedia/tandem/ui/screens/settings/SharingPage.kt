package nl.markmaaktmedia.tandem.ui.screens.settings

import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import nl.markmaaktmedia.tandem.R
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.unit.dp
import androidx.compose.material3.Text
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import nl.markmaaktmedia.tandem.ui.components.SegmentedPillRow
import nl.markmaaktmedia.tandem.ui.components.ContentRow
import nl.markmaaktmedia.tandem.audio.AudioDelay
import nl.markmaaktmedia.tandem.graph
import nl.markmaaktmedia.tandem.ui.Route
import nl.markmaaktmedia.tandem.ui.components.ActionRow
import nl.markmaaktmedia.tandem.ui.components.DropdownRow
import nl.markmaaktmedia.tandem.ui.components.InfoRow
import nl.markmaaktmedia.tandem.ui.components.PrimaryPillButton
import nl.markmaaktmedia.tandem.ui.components.SecondaryPillButton
import nl.markmaaktmedia.tandem.ui.components.SectionHeader
import nl.markmaaktmedia.tandem.ui.components.SettingsGroup
import nl.markmaaktmedia.tandem.ui.components.SwitchRow
import nl.markmaaktmedia.tandem.ui.components.TandemDialog
import nl.markmaaktmedia.tandem.ui.routeBounds
import nl.markmaaktmedia.tandem.ui.routeKey
import nl.markmaaktmedia.tandem.ui.theme.TandemIcons

/** Devices and sharing: this phone, what it offers to share, and the music and sound that go to the other devices. */
@Composable
internal fun SharingPage(onBack: () -> Unit, onOpen: (Route) -> Unit) {
    val context = LocalContext.current
    val graph = context.graph
    val prefs = graph.prefs
    val scope = rememberCoroutineScope()

    val deviceName by prefs.deviceName.collectAsState(initial = null)
    val screenshot by prefs.screenshotPrompt.collectAsState(initial = true)
    val sendScreenshots by prefs.sendScreenshots.collectAsState(initial = true)
    val bleMessages by prefs.bluetoothMessages.collectAsState(initial = true)
    val autoTailscale by prefs.autoTailscale.collectAsState(initial = true)
    val pointerIn by prefs.pointerIn.collectAsState(initial = false)
    val mediaShare by prefs.mediaShare.collectAsState(initial = true)
    val audioOutput by prefs.audioOutput.collectAsState(initial = true)
    var renaming by remember { mutableStateOf(false) }
    var renamingAirPlay by remember { mutableStateOf(false) }
    // What is not allowed yet: the rows that need it are grey and say so, and a tap goes to where it can be allowed.
    val status = nl.markmaaktmedia.tandem.ui.components.rememberPermissionStatus()

    SettingsPageFrame(stringResource(R.string.settings_cat_sharing), onBack) {
        SectionHeader(stringResource(R.string.settings_this_phone))
        SettingsGroup {
            ActionRow(
                0, 3, TandemIcons.Phone, stringResource(R.string.settings_name), deviceName ?: graph.host.myName, { renaming = true },
                modifier = Modifier.settingsTarget(FocusKeys.PhoneName, 0, 3),
            )
            SettingsTarget(FocusKeys.PhoneId, 1, 3) {
                InfoRow(1, 3, TandemIcons.Key, stringResource(R.string.settings_id), graph.host.myId.take(10))
            }
            // While this phone is inactive this is the way back, so it stays here and no banner says it all the time.
            val selfInactive by graph.host.selfInactive.collectAsState()
            SettingsTarget(FocusKeys.PhoneActive, 2, 3) {
                SwitchRow(
                    2, 3, TandemIcons.Power, stringResource(R.string.inactive_self_title),
                    stringResource(if (selfInactive) R.string.inactive_self_off_sub else R.string.inactive_on_sub), !selfInactive,
                    { active -> scope.launch { runCatching { graph.host.engine?.let { it.setInactive(it.id(), !active) } }; graph.host.refreshDevices() } },
                )
            }
        }

        // Family and friends: a device that is paired from now on starts without clipboard, without notifications and with files asked about.
        SectionHeader(stringResource(R.string.settings_sharing))
        SettingsGroup {
            SettingsTarget(FocusKeys.Screenshot, 0, 7) {
                SwitchRow(
                    0, 7, TandemIcons.Screenshot, stringResource(R.string.settings_screenshot), stringResource(R.string.settings_screenshot_sub), screenshot, { scope.launch { prefs.setScreenshotPrompt(it) } },
                    blocked = if (status.photos) null else stringResource(R.string.perm_needs_photos), onBlocked = { onOpen(Route.Access) },
                )
            }
            SettingsTarget(FocusKeys.SendScreenshots, 1, 7) {
                SwitchRow(
                    1, 7, TandemIcons.Paste, stringResource(R.string.settings_send_screenshots), stringResource(R.string.settings_send_screenshots_sub), sendScreenshots,
                    { scope.launch { prefs.setSendScreenshots(it) } },
                    blocked = if (status.photos) null else stringResource(R.string.perm_needs_photos), onBlocked = { onOpen(Route.Access) },
                )
            }
            SettingsTarget(FocusKeys.Ble, 2, 7) {
                SwitchRow(
                    2, 7, TandemIcons.Bluetooth, stringResource(R.string.settings_ble_messages), stringResource(R.string.settings_ble_messages_sub), bleMessages, { scope.launch { prefs.setBluetoothMessages(it) } },
                    blocked = if (status.bluetooth) null else stringResource(R.string.perm_needs_bluetooth), onBlocked = { onOpen(Route.Access) },
                )
            }
            SettingsTarget(FocusKeys.AutoTailscale, 3, 7) {
                SwitchRow(
                    3, 7, TandemIcons.Wifi, stringResource(R.string.settings_auto_tailscale), stringResource(R.string.settings_auto_tailscale_sub), autoTailscale,
                    { scope.launch { prefs.setAutoTailscale(it) } },
                )
            }
            SettingsTarget(FocusKeys.PointerIn, 4, 7) {
                SwitchRow(
                    4, 7, TandemIcons.Mouse, stringResource(R.string.settings_pointer_in), stringResource(R.string.settings_pointer_in_sub), pointerIn,
                    { scope.launch { prefs.setPointerIn(it) } },
                    blocked = if (nl.markmaaktmedia.tandem.live.TandemAccessibilityService.running) null else stringResource(R.string.pointer_in_needs_access),
                    onBlocked = { onOpen(Route.Access) },
                )
            }
            ActionRow(
                5, 7, TandemIcons.Bolt, stringResource(R.string.settings_tiles), stringResource(R.string.settings_tiles_sub),
                { onOpen(Route.SettingsPage(SettingsPageId.Tiles)) },
                modifier = Modifier.routeBounds(routeKey(Route.SettingsPage(SettingsPageId.Tiles))),
            )
            ActionRow(
                6, 7, TandemIcons.Paste, stringResource(R.string.clip_history_title), stringResource(R.string.clip_history_row_sub),
                { onOpen(Route.ClipboardHistory) }, modifier = Modifier.routeBounds(routeKey(Route.ClipboardHistory)),
            )
        }

        val quick = graph.quickShare
        val quickOn by quick.enabled.collectAsState()
        val quickMinutes by quick.visibleMinutes.collectAsState()
        val tileOpens by quick.tileOpens.collectAsState()
        SectionHeader(stringResource(R.string.settings_quickshare_group))
        SettingsGroup {
            SwitchRow(
                0, 5, TandemIcons.QuickShare, stringResource(R.string.quickshare_toggle_title), stringResource(R.string.quickshare_row_hint), quickOn, { quick.setEnabled(it) },
                blocked = if (status.notifications) null else stringResource(R.string.perm_needs_notifications_quickshare), onBlocked = { onOpen(Route.Access) },
            )
            SettingsTarget(FocusKeys.QuickVisible, 1, 5) {
                DropdownRow(
                    1, 5, TandemIcons.QuickShare, stringResource(R.string.settings_quickshare_visible), stringResource(R.string.settings_quickshare_visible_sub),
                    context.getString(when (quickMinutes) { 60 -> R.string.quickshare_visible_hour; 10 -> R.string.quickshare_visible_10; else -> R.string.quickshare_visible_always }),
                    listOf(0 to context.getString(R.string.quickshare_visible_always), 60 to context.getString(R.string.quickshare_visible_hour), 10 to context.getString(R.string.quickshare_visible_10)),
                    { quick.setVisibleMinutes(it) },
                )
            }
            ActionRow(
                2, 5, TandemIcons.QuickShare, stringResource(R.string.settings_quickshare_tile), stringResource(R.string.settings_quickshare_tile_sub),
                { nl.markmaaktmedia.tandem.quickshare.QuickShareTileService.requestAdd(context) },
                modifier = Modifier.settingsTarget(FocusKeys.QuickTile, 2, 5),
            )
            SettingsTarget(FocusKeys.QuickTap, 3, 5) {
                DropdownRow(
                    3, 5, TandemIcons.QuickShare, stringResource(R.string.settings_quickshare_tap), stringResource(R.string.settings_quickshare_tap_sub),
                    context.getString(if (tileOpens) R.string.quickshare_tap_open else R.string.quickshare_tap_toggle),
                    listOf(true to context.getString(R.string.quickshare_tap_open), false to context.getString(R.string.quickshare_tap_toggle)),
                    { quick.setTileOpens(it) },
                )
            }
            ActionRow(
                4, 5, TandemIcons.Devices, stringResource(R.string.settings_quickshare_page), stringResource(R.string.settings_quickshare_page_sub),
                { onOpen(Route.SettingsPage(SettingsPageId.QuickShare)) },
            )
        }

        val airplay = graph.airplay
        val airplayOn by airplay.enabled.collectAsState()
        val airplayName by airplay.name.collectAsState()
        val airplayPlaying by airplay.playing.collectAsState()
        val airplayProblem by airplay.problem.collectAsState()
        val airplayRows = 1 + (if (airplayOn) 1 else 0) + (if (airplayPlaying != null) 1 else 0)
        SectionHeader(stringResource(R.string.settings_airplay_group))
        SettingsGroup {
            SettingsTarget(FocusKeys.AirPlay, 0, airplayRows) {
                SwitchRow(0, airplayRows, TandemIcons.VolumeUp, stringResource(R.string.airplay_toggle_title), stringResource(R.string.airplay_toggle_sub), airplayOn, { airplay.setEnabled(it) })
            }
            if (airplayOn) {
                ActionRow(
                    1, airplayRows, TandemIcons.Phone, stringResource(R.string.airplay_name), airplay.displayName(), { renamingAirPlay = true },
                )
            }
            airplayPlaying?.let { now ->
                // Only the button stops it: a stray tap on the title must not end the music.
                nl.markmaaktmedia.tandem.ui.components.GroupedRow(airplayRows - 1, airplayRows) {
                    androidx.compose.foundation.layout.Row(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
                        verticalAlignment = androidx.compose.ui.Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(14.dp),
                    ) {
                        nl.markmaaktmedia.tandem.ui.components.RowIcon(TandemIcons.Music)
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(stringResource(R.string.airplay_playing, now.sender), style = MaterialTheme.typography.titleSmall)
                            val line = nl.markmaaktmedia.tandem.airplay.AirPlaySessionState.trackLine(now.title, now.artist)
                            if (line.isNotEmpty()) Text(line, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        SecondaryPillButton(stringResource(R.string.action_stop), { airplay.stopPlaying() })
                    }
                }
            }
        }
        airplayProblem?.let {
            Text(
                stringResource(R.string.airplay_problem, it),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error,
                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
        }

        SectionHeader(stringResource(R.string.settings_media))
        SettingsGroup {
            SettingsTarget(FocusKeys.MediaShare, 0, 4) {
                SwitchRow(0, 4, TandemIcons.Music, stringResource(R.string.settings_media_share), stringResource(R.string.settings_media_share_sub), mediaShare, { scope.launch { prefs.setMediaShare(it) } })
            }
            ActionRow(
                1, 4, TandemIcons.Devices, stringResource(R.string.settings_media_apps), stringResource(R.string.settings_media_apps_sub),
                { onOpen(Route.MediaApps) }, modifier = Modifier.routeBounds(routeKey(Route.MediaApps)),
            )
            SettingsTarget(FocusKeys.Speaker, 2, 4) {
                SwitchRow(2, 4, TandemIcons.VolumeUp, stringResource(R.string.settings_audio_output), stringResource(R.string.settings_audio_output_sub), audioOutput, { scope.launch { prefs.setAudioOutput(it) } })
            }
            val audioDelay by prefs.audioDelay.collectAsState(initial = 1)
            SettingsTarget(FocusKeys.SpeakerDelay, 3, 4) {
                ContentRow(3, 4, TandemIcons.VolumeUp, stringResource(R.string.settings_audio_delay)) {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(stringResource(R.string.settings_audio_delay_sub), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        SegmentedPillRow(
                            options = AudioDelay.entries,
                            selected = AudioDelay.fromIndex(audioDelay),
                            label = { context.getString(when (it) { AudioDelay.LOW -> R.string.audio_delay_low; AudioDelay.NORMAL -> R.string.audio_delay_normal; AudioDelay.SMOOTH -> R.string.audio_delay_smooth }) },
                            onSelect = { scope.launch { prefs.setAudioDelay(it.ordinal) } },
                            modifier = Modifier.fillMaxWidth(),
                            equalWidth = true,
                        )
                    }
                }
            }
        }

        SectionHeader(stringResource(R.string.screen_sound_section))
        SettingsGroup {
            val screenSound by prefs.screenSound.collectAsState(initial = "there")
            val screenSoundAsk by prefs.screenSoundAsk.collectAsState(initial = true)
            val screenSoundDevices by prefs.screenSoundDevices.collectAsState(initial = emptyMap())
            val screenSoundRows = if (screenSoundDevices.isEmpty()) 2 else 3
            ContentRow(0, screenSoundRows, TandemIcons.VolumeUp, stringResource(R.string.screen_sound_section)) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(stringResource(R.string.screen_sound_where_sub), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    SegmentedPillRow(
                        options = listOf("there", "here"),
                        selected = screenSound,
                        label = { context.getString(if (it == "here") R.string.screen_sound_choice_here else R.string.screen_sound_choice_there) },
                        onSelect = { scope.launch { prefs.setScreenSound(it) } },
                        modifier = Modifier.fillMaxWidth(),
                        equalWidth = true,
                    )
                }
            }
            SwitchRow(
                1, screenSoundRows, TandemIcons.VolumeUp, stringResource(R.string.screen_sound_ask), stringResource(R.string.screen_sound_ask_sub),
                screenSoundAsk && screenSound == "there", { scope.launch { prefs.setScreenSoundAsk(it) } }, enabled = screenSound == "there",
            )
            if (screenSoundDevices.isNotEmpty()) {
                ActionRow(2, 3, TandemIcons.VolumeUp, stringResource(R.string.screen_sound_forget), onClick = { scope.launch { prefs.forgetScreenSoundDevices() } })
            }
        }
    }

    if (renaming) {
        var text by remember { mutableStateOf(deviceName ?: graph.host.myName) }
        TandemDialog(
            title = stringResource(R.string.settings_name),
            onDismiss = { renaming = false },
            icon = TandemIcons.Phone,
            actions = {
                SecondaryPillButton(stringResource(R.string.action_cancel), { renaming = false })
                PrimaryPillButton(stringResource(R.string.action_save), {
                    val name = text.trim()
                    if (name.isNotEmpty()) scope.launch {
                        prefs.setDeviceName(name)
                        runCatching { graph.host.engine?.renameSelf(name) }
                    }
                    renaming = false
                })
            },
            content = {
                OutlinedTextField(value = text, onValueChange = { text = it }, singleLine = true, keyboardOptions = KeyboardOptions.Default, shape = MaterialTheme.shapes.large)
            },
        )
    }

    if (renamingAirPlay) {
        var text by remember { mutableStateOf(graph.airplay.displayName()) }
        TandemDialog(
            title = stringResource(R.string.airplay_name),
            onDismiss = { renamingAirPlay = false },
            icon = TandemIcons.VolumeUp,
            actions = {
                SecondaryPillButton(stringResource(R.string.action_cancel), { renamingAirPlay = false })
                PrimaryPillButton(stringResource(R.string.action_save), {
                    graph.airplay.setName(text)
                    renamingAirPlay = false
                })
            },
            content = {
                OutlinedTextField(value = text, onValueChange = { text = it }, singleLine = true, keyboardOptions = KeyboardOptions.Default, shape = MaterialTheme.shapes.large)
            },
        )
    }
}
