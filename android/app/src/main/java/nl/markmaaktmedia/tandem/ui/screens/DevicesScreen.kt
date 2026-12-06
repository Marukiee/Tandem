package nl.markmaaktmedia.tandem.ui.screens

import android.content.Context
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import nl.markmaaktmedia.tandem.ui.screens.settings.latestNight
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.ui.Route
import nl.markmaaktmedia.tandem.ui.routeBounds
import nl.markmaaktmedia.tandem.ui.routeKey
import nl.markmaaktmedia.tandem.engine.EngineState
import nl.markmaaktmedia.tandem.engine.asReachable
import nl.markmaaktmedia.tandem.engine.quiet
import nl.markmaaktmedia.tandem.engine.reachable
import nl.markmaaktmedia.tandem.graph
import nl.markmaaktmedia.tandem.ui.components.ArrivingBattery
import nl.markmaaktmedia.tandem.ui.components.BatteryBadge
import nl.markmaaktmedia.tandem.ui.components.DeviceGlyph
import nl.markmaaktmedia.tandem.ui.components.DeviceIconChoice
import nl.markmaaktmedia.tandem.ui.components.EmptyState
import nl.markmaaktmedia.tandem.ui.components.fileDropTarget
import nl.markmaaktmedia.tandem.ui.components.PresenceDot
import nl.markmaaktmedia.tandem.ui.components.PrimaryPillButton
import nl.markmaaktmedia.tandem.ui.components.SecondaryPillButton
import nl.markmaaktmedia.tandem.ui.components.StatusChip
import nl.markmaaktmedia.tandem.ui.components.TandemIconButton
import nl.markmaaktmedia.tandem.ui.components.SwipeToPin
import nl.markmaaktmedia.tandem.ui.components.bouncyClickable
import nl.markmaaktmedia.tandem.ui.theme.TandemMotion
import nl.markmaaktmedia.tandem.ui.components.platformIcon
import nl.markmaaktmedia.tandem.ui.components.routeName
import nl.markmaaktmedia.tandem.ui.screens.settings.SettingsPageId
import nl.markmaaktmedia.tandem.ui.theme.CardSquircle
import nl.markmaaktmedia.tandem.ui.theme.PillShape
import nl.markmaaktmedia.tandem.ui.theme.TandemIcons
import nl.markmaaktmedia.tandem.watch.WatchState
import nl.markmaaktmedia.tandem.wifi.rememberWifiOffer
import nl.markmaaktmedia.tandem.wifi.wifiOfferItem
import uniffi.tandem_core.TandemBattery
import uniffi.tandem_core.TandemDevice
import uniffi.tandem_core.TandemPlatform
import uniffi.tandem_core.TandemWatchStatus

/**
 * A card on the first page: a device in the circle, the watch of this phone (which is not in the circle itself), or the watch of
 * another phone in the circle, which sits right under that phone.
 */
private sealed interface HomeCard {
    val id: String

    data class Device(val device: TandemDevice) : HomeCard {
        override val id get() = device.id
    }

    data object Watch : HomeCard {
        override val id get() = "watch"
    }

    data class RemoteWatch(val phone: TandemDevice, val watch: TandemWatchStatus) : HomeCard {
        override val id get() = "watch@" + phone.id
    }
}

private val WatchRoute = Route.SettingsPage(SettingsPageId.Watch)

@Composable
fun DevicesScreen(
    onOpenDevice: (String) -> Unit,
    onPair: () -> Unit,
    onOpenWatch: () -> Unit,
    bottomPadding: androidx.compose.ui.unit.Dp,
    /** Opens the control of a computer's screen, from the pill on its card. */
    onControl: (String) -> Unit = {},
    /** Opens a page from a card, such as Health from the watch. */
    onOpenRoute: (Route) -> Unit = {},
    modifier: Modifier = Modifier,
    listState: androidx.compose.foundation.lazy.LazyListState = androidx.compose.foundation.lazy.rememberLazyListState(),
) {
    val context = LocalContext.current
    val host = context.graph.host
    val devices by host.devices.collectAsState()
    val selfInactive by host.selfInactive.collectAsState()
    val state by host.state.collectAsState()
    val scope = rememberCoroutineScope()
    val wifiOffer = rememberWifiOffer()

    // Saved, and sent in the scope of the app: a turn of the phone while the file picker is open made the screen again and lost
    // the device, and one during the send stopped it.
    var pickerTarget by androidx.compose.runtime.saveable.rememberSaveable { androidx.compose.runtime.mutableStateOf<String?>(null) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        val target = pickerTarget
        if (target != null && uris.isNotEmpty()) {
            context.graph.scope.launch { host.sendUris(uris, listOf(target), uniffi.tandem_core.TandemShareOrigin.Files, askSpace = true) }
        }
    }

    val watch = context.graph.watch
    val watchState by watch.state.collectAsState()
    val watchName = watchState.name ?: stringResource(R.string.settings_cat_watch)

    // One watch card: a watch that moved to another phone is still "paired" on the phone it left.
    val watchPick = pickWatch(watchState.paired, watchState.present, watchHolders(devices))
    val watchPhone = (watchPick as? WatchPick.Remote)?.let { pick -> devices.firstOrNull { it.id == pick.phone } }
    val online = devices.count { it.reachable(selfInactive) } + when (watchPick) {
        WatchPick.Local -> if (watchState.present) 1 else 0
        is WatchPick.Remote -> if (watchPhone?.reachable(selfInactive) == true && watchPhone.status.watch?.online == true) 1 else 0
        WatchPick.None -> 0
    }
    val prefs = context.graph.prefs
    val pinned by prefs.pinnedDevices.collectAsState(initial = emptySet())
    val togglePin: (HomeCard) -> Unit = { card -> scope.launch { prefs.setPinned(card.id, card.id !in pinned) } }
    val ordered = androidx.compose.runtime.remember(devices, pinned, watchPick, watchName, selfInactive) {
        val cards: List<HomeCard> = devices.map { HomeCard.Device(it) } + listOfNotNull(HomeCard.Watch.takeIf { watchPick == WatchPick.Local })
        val sorted = orderDevices(
            cards, pinned, id = { it.id },
            name = { card ->
                when (card) {
                    is HomeCard.Device -> card.device.name
                    HomeCard.Watch -> watchName
                    is HomeCard.RemoteWatch -> card.watch.name ?: watchName
                }
            },
            reach = { card ->
                when (card) {
                    // An inactive device goes with the ones that are away, whether it is connected or not.
                    is HomeCard.Device -> card.device.let { if (it.quiet(selfInactive)) 3 else if (it.online) 0 else if (it.ble) 1 else if (it.status.asleep == true) 2 else 3 }
                    HomeCard.Watch -> if (watchState.present) 0 else 3
                    is HomeCard.RemoteWatch -> 0
                }
            },
        )
        // The watch of another phone goes right under that phone, whatever the order.
        val remote = watchPhone?.let { phone -> phone.status.watch?.let { HomeCard.RemoteWatch(phone, it) } }
        if (remote == null) sorted else sorted.flatMap { if (it.id == remote.phone.id) listOf(it, remote) else listOf(it) }
    }
    LazyColumn(
        modifier = modifier.fillMaxSize().statusBarsPadding(),
        state = listState,
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = bottomPadding + 88.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(key = "header") {
            Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.tab_devices), style = MaterialTheme.typography.headlineLarge, fontWeight = FontWeight.Bold)
                    Text(
                        when {
                            state is EngineState.Failed -> stringResource(R.string.engine_failed)
                            ordered.isEmpty() -> stringResource(R.string.devices_none)
                            online == 0 -> stringResource(R.string.devices_none_online)
                            else -> pluralStringResource(R.plurals.devices_online, online, online)
                        },
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                // With no device yet the page has its own button in the middle; after that this is the way to the next one. Short, so
                // the title beside it is not broken in two on a narrow phone.
                if (ordered.isNotEmpty()) SecondaryPillButton(stringResource(R.string.action_pair_short), onPair, icon = TandemIcons.Add)
            }
        }

        wifiOfferItem(wifiOffer)


        (state as? EngineState.Failed)?.let { failed ->
            item(key = "failed") {
                Column(
                    Modifier.fillMaxWidth().clip(CardSquircle).background(MaterialTheme.colorScheme.errorContainer).padding(20.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(stringResource(R.string.engine_failed), style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onErrorContainer)
                    Text(failed.reason, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onErrorContainer)
                }
            }
        }

        if (ordered.isEmpty() && state !is EngineState.Failed) {
            item(key = "empty") {
                Box(Modifier.fillMaxWidth().height(420.dp)) {
                    EmptyState(
                        title = stringResource(R.string.empty_title),
                        body = stringResource(R.string.empty_body),
                        action = { PrimaryPillButton(stringResource(R.string.action_pair), onPair, icon = TandemIcons.Add) },
                    )
                }
            }
        }

        items(ordered, key = { it.id }) { card ->
          // Under its phone, so it is not pinned on its own.
          if (card is HomeCard.RemoteWatch) {
            RemoteWatchCard(
                phone = card.phone.asReachable(selfInactive),
                watch = card.watch,
                modifier = Modifier.animateItem(),
                onOpen = { onOpenDevice(card.phone.id) },
                onRing = { scope.launch { runCatching { host.engine?.ringWatch(card.phone.id, !card.watch.ringing) } } },
            )
            return@items
          }
          // The swipe is keyed on the id, so a status update does not reset a swipe that is under way.
          SwipeToPin(
            item = card,
            key = card.id,
            pinned = card.id in pinned,
            onToggle = togglePin,
            shape = CardSquircle,
            modifier = Modifier.animateItem(),
          ) {
            when (card) {
                is HomeCard.Device -> {
                    val device = card.device
                    val quiet = device.quiet(selfInactive)
                    var menu by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
                    // The menu hangs from the card it was opened on.
                    Box {
                        DeviceCard(
                            device = device.asReachable(selfInactive),
                            quiet = quiet,
                            pinned = device.id in pinned,
                            modifier = Modifier.routeBounds(routeKey(Route.Device(device.id))),
                            onOpen = { onOpenDevice(device.id) },
                            onSendFiles = { pickerTarget = device.id; picker.launch(arrayOf("*/*")) },
                            onDropFiles = if (quiet) null else { uris ->
                                // In the scope of the app, as the picker does: the send must not stop with this screen.
                                context.graph.scope.launch { host.sendUris(uris, listOf(device.id), uniffi.tandem_core.TandemShareOrigin.Files, askSpace = true) }.join()
                            },
                            onControl = { onControl(device.id) },
                            onLongPress = { menu = true },
                            onMenu = { menu = true },
                            onSendClipboard = {
                                val clip = host.readClipboard()
                                if (clip != null) scope.launch { host.sendClipboard(listOf(device.id), clip) }
                            },
                            onWake = {
                                val mac = device.status.wakeMac ?: return@DeviceCard
                                scope.launch {
                                    val sent = nl.markmaaktmedia.tandem.engine.WakeOnLan.send(context, mac)
                                    android.widget.Toast.makeText(
                                        context,
                                        context.getString(if (sent) R.string.wake_sent else R.string.wake_failed),
                                        android.widget.Toast.LENGTH_LONG,
                                    ).show()
                                }
                            },
                        )
                        // Hung from the corner of the three dots, so the menu opens where they are, also after a long press.
                        Box(Modifier.align(Alignment.TopEnd).padding(top = 52.dp, end = 12.dp)) {
                            DeviceCardMenu(
                                device = device,
                                selfInactive = selfInactive,
                                expanded = menu,
                                onDismiss = { menu = false },
                                onSendFiles = { pickerTarget = device.id; picker.launch(arrayOf("*/*")) },
                                onControl = { onControl(device.id) },
                                onOpenSettings = { onOpenRoute(Route.DeviceSettings(device.id)) },
                            )
                        }
                    }
                }
                HomeCard.Watch -> WatchCard(
                    state = watchState,
                    pinned = card.id in pinned,
                    modifier = Modifier.routeBounds(routeKey(WatchRoute)),
                    onOpen = onOpenWatch,
                    onRing = { watch.ringWatch(!watchState.ringing) },
                    onHealth = { part -> onOpenRoute(Route.HealthDetail(part)) },
                )
                is HomeCard.RemoteWatch -> Unit
            }
          }
        }
    }
}

internal fun WatchState.battery() = batteryLevel?.let { TandemBattery(it.toUByte(), charging, false) }

/**
 * Looks like [DeviceCard]. It has no files or clipboard to send; instead it shows the night and the steps of today, which is what a
 * watch is looked at for, and the switch for waking gently, the one setting that is changed from day to day.
 */
@Composable
private fun WatchCard(
    state: WatchState,
    pinned: Boolean,
    onOpen: () -> Unit,
    onRing: () -> Unit,
    /** Opens a part of Health. */
    onHealth: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val graph = LocalContext.current.graph
    val records by graph.host.healthRecords.collectAsState()
    val goal by graph.prefs.stepGoal.collectAsState(initial = nl.markmaaktmedia.tandem.data.TandemPrefs.DEFAULT_STEP_GOAL)
    // Only a night that ended today counts as last night: one from days ago on the start page reads as if it were.
    val night = records.latestNight()?.takeIf { System.currentTimeMillis() - it.endMs.toLong() < 20 * 3_600_000L }
    var menu by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    Box(
        modifier
            .fillMaxWidth()
            .clip(CardSquircle)
            .background(MaterialTheme.colorScheme.surfaceContainer)
            .bouncyClickable(onLongClick = { menu = true }, onClick = onOpen),
    ) {
    Column(Modifier.fillMaxWidth().padding(18.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Row(
            Modifier.padding(end = 30.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            DeviceGlyph(TandemPlatform.OTHER, state.present, pickedIcon = DeviceIconChoice.Watch.key)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                NameLine(state.name ?: stringResource(R.string.settings_cat_watch), pinned) {
                    ArrivingBattery(state.battery()) { BatteryBadge(it, connected = state.present, inline = true) }
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    PresenceDot(state.present)
                    Text(
                        if (state.present) {
                            listOf(stringResource(R.string.status_online), stringResource(R.string.status_bluetooth)).joinToString(" · ")
                        } else {
                            stringResource(if (state.bluetoothOff) R.string.watch_bluetooth_off else R.string.watch_searching)
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                    )
                }
            }
        }

        // Both tiles whenever the watch is paired, so the card is never just one thing: a night without data says so and still opens the page.
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (night != null) {
                Glance(
                    TandemIcons.Sleep, nl.markmaaktmedia.tandem.ui.screens.settings.duration(night.sleepMinutes.toInt()),
                    stringResource(R.string.watch_glance_night), null, Modifier.weight(1f),
                ) { onHealth("sleep") }
            } else {
                Glance(
                    TandemIcons.Sleep, stringResource(R.string.watch_glance_no_data),
                    stringResource(R.string.watch_glance_night), null, Modifier.weight(1f), muted = true,
                ) { onHealth("sleep") }
            }
            // Also at 0: early in the day the night stood alone, and the tile for the steps seemed gone.
            Glance(
                TandemIcons.Steps, java.text.NumberFormat.getIntegerInstance().format(state.stepsToday),
                stringResource(R.string.health_steps_title), (state.stepsToday.toFloat() / goal.coerceAtLeast(1)).coerceIn(0f, 1f), Modifier.weight(1f),
            ) { onHealth("activity") }
        }

        // A pill like the ones on the card of a computer: the tiles above open Health, so the pill is only for doing something.
        if (state.present) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                QuickAction(TandemIcons.Ring, stringResource(if (state.ringing) R.string.find_stop_sound else R.string.find_play), onRing)
            }
        }
    }
    CardMenuDots(onClick = { menu = true }, modifier = Modifier.align(Alignment.TopEnd))
    Box(Modifier.align(Alignment.TopEnd).padding(top = 52.dp, end = 12.dp)) {
        androidx.compose.material3.DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            androidx.compose.material3.DropdownMenuItem(
                text = { Text(stringResource(if (state.ringing) R.string.find_stop_sound else R.string.find_play)) },
                leadingIcon = { Icon(TandemIcons.Ring, null, Modifier.size(20.dp)) },
                enabled = state.present,
                onClick = { menu = false; onRing() },
            )
            androidx.compose.material3.DropdownMenuItem(
                text = { Text(stringResource(R.string.settings_cat_health)) },
                leadingIcon = { Icon(TandemIcons.Steps, null, Modifier.size(20.dp)) },
                onClick = { menu = false; onHealth("activity") },
            )
            androidx.compose.material3.DropdownMenuItem(
                text = { Text(stringResource(R.string.menu_device_settings)) },
                leadingIcon = { Icon(TandemIcons.Settings, null, Modifier.size(20.dp)) },
                onClick = { menu = false; onOpen() },
            )
        }
    }
    }
}

/**
 * The three dots in the top right corner of a card on the start page, as far from the top as from the side, measured to the dots and
 * not to the button: in a button of 36 with an icon of 22 the dots sit 10.7 from its top and 16.2 from its right side. 24 on both, a
 * little more than the inside edge of 18: at 18 they seemed to press into the round corner (Mark, 2026-12-05), and at 24 they stand
 * about on the line of the name.
 */
@Composable
internal fun CardMenuDots(onClick: () -> Unit, modifier: Modifier = Modifier) {
    TandemIconButton(
        TandemIcons.More, stringResource(R.string.device_menu_more), onClick,
        modifier = modifier.padding(top = 13.3.dp, end = 7.8.dp), size = 36, iconSize = 22,
    )
}

/**
 * The name of a card with its battery right after it, on the same line, and the pin between them: at the end of the row the pill stood
 * between the two lines and on neither (Mark, 2026-12-05). A long name gives way, the pill stays whole.
 */
@Composable
private fun NameLine(name: String, pinned: Boolean, battery: @Composable () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            name, style = MaterialTheme.typography.titleMedium, maxLines = 1,
            overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false),
        )
        if (pinned) {
            Icon(TandemIcons.Pin, stringResource(R.string.device_pinned), tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(16.dp))
        }
        battery()
    }
}

/**
 * The watch of another phone in the circle, like [WatchCard] but with only what that phone tells: how it is, its battery, its sound
 * and waking gently. Tap opens the page of that phone, which has its watch too.
 */
@Composable
private fun RemoteWatchCard(
    phone: TandemDevice,
    watch: TandemWatchStatus,
    onOpen: () -> Unit,
    onRing: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val here = phone.online && watch.online
    Column(
        modifier
            .fillMaxWidth()
            .clip(CardSquircle)
            .background(MaterialTheme.colorScheme.surfaceContainer)
            .bouncyClickable(onClick = onOpen)
            .padding(18.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            DeviceGlyph(TandemPlatform.OTHER, here, pickedIcon = DeviceIconChoice.Watch.key)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                val battery = watch.level?.let { TandemBattery(it, watch.charging, false) }
                NameLine(watch.name ?: stringResource(R.string.settings_cat_watch), pinned = false) {
                    ArrivingBattery(battery) { BatteryBadge(it, connected = here, inline = true) }
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    PresenceDot(here)
                    Text(
                        when {
                            here -> listOf(stringResource(R.string.status_online), stringResource(R.string.watch_via, phone.name)).joinToString(" · ")
                            phone.online && watch.bluetoothOff -> stringResource(R.string.watch_bluetooth_off_on, phone.name)
                            else -> stringResource(R.string.watch_away_from, phone.name)
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                    )
                }
            }
        }
        if (here) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                QuickAction(TandemIcons.Ring, stringResource(if (watch.ringing) R.string.find_stop_sound else R.string.find_play), onRing)
            }
        }
    }
}

/** A number of the day on the watch card, in a small tile of its own that opens that part of Health. */
@Composable
private fun Glance(
    icon: androidx.compose.ui.graphics.painter.Painter,
    value: String,
    label: String,
    share: Float?,
    modifier: Modifier = Modifier,
    /** No number to show: the words are in the secondary colour. */
    muted: Boolean = false,
    onClick: () -> Unit,
) {
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier
            .clip(androidx.compose.foundation.shape.RoundedCornerShape(20.dp))
            .background(scheme.surfaceContainerHigh)
            .bouncyClickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        // Toward a goal as a ring around the icon: a bar under the words made this tile taller than the one beside it, and crowded.
        Box(Modifier.size(36.dp), contentAlignment = Alignment.Center) {
            if (share != null) {
                val track = scheme.surfaceContainerHighest
                val fill = scheme.primary
                androidx.compose.foundation.Canvas(Modifier.matchParentSize()) {
                    val stroke = 3.dp.toPx()
                    val arc = androidx.compose.ui.geometry.Size(size.width - stroke, size.height - stroke)
                    val at = androidx.compose.ui.geometry.Offset(stroke / 2, stroke / 2)
                    drawArc(track, 0f, 360f, false, at, arc, style = androidx.compose.ui.graphics.drawscope.Stroke(stroke))
                    if (share > 0f) drawArc(fill, -90f, 360f * share, false, at, arc, style = androidx.compose.ui.graphics.drawscope.Stroke(stroke, cap = androidx.compose.ui.graphics.StrokeCap.Round))
                }
            }
            // The main colour with white on it, as the pills and the other icon discs have it: the pale container was another blue
            // beside them, most of all in dark (Mark, 2026-12-06).
            Box(
                Modifier.size(if (share != null) 27.dp else 36.dp).clip(androidx.compose.foundation.shape.CircleShape).background(scheme.primary),
                contentAlignment = Alignment.Center,
            ) {
                Icon(icon, null, tint = scheme.onPrimary, modifier = Modifier.size(18.dp))
            }
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(value, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold, maxLines = 1, color = if (muted) scheme.onSurfaceVariant else androidx.compose.ui.graphics.Color.Unspecified)
            Text(label, style = MaterialTheme.typography.labelSmall, color = scheme.onSurfaceVariant, maxLines = 1)
        }
    }
}

@Composable
fun DeviceCard(
    device: TandemDevice,
    onOpen: () -> Unit,
    onSendFiles: () -> Unit,
    onSendClipboard: () -> Unit,
    modifier: Modifier = Modifier,
    onWake: () -> Unit = {},
    onControl: () -> Unit = {},
    pinned: Boolean = false,
    /** Files of another app dropped on the card (R-D4 a); null for a card that sends nothing. */
    onDropFiles: (suspend (List<android.net.Uri>) -> Unit)? = null,
    /** It, or this phone, is inactive: [device] comes as one that is away, and the card says why. */
    quiet: Boolean = false,
    /** A long press: the menu of the card. A tap still opens the page. */
    onLongPress: (() -> Unit)? = null,
    /** The three dots in the corner open the same menu, so it can be found without knowing about the long press (Mark, 2026-12-05). */
    onMenu: (() -> Unit)? = null,
) {
    var dropOver by androidx.compose.runtime.remember { androidx.compose.runtime.mutableStateOf(false) }
    val cardColor by androidx.compose.animation.animateColorAsState(
        if (dropOver) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainer,
        TandemMotion.colourSpec(), label = "dropOver",
    )
    // Asleep is only known from what the device said as it went, so it is a guess that it can be woken.
    val asleep = !device.online && device.status.asleep == true
    val canWake = !quiet && asleep && device.status.wakeMac != null
    val viaHotspot = nl.markmaaktmedia.tandem.ui.components.rememberViaHotspot(device)
    Box(
        modifier
            .fillMaxWidth()
            .clip(CardSquircle)
            .background(cardColor)
            .then(if (onDropFiles != null) Modifier.fileDropTarget(onOver = { dropOver = it }, onFiles = onDropFiles) else Modifier)
            .bouncyClickable(onLongClick = onLongPress, onClick = onOpen),
    ) {
    Column(Modifier.fillMaxWidth().padding(18.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Row(
            Modifier.padding(end = if (onMenu != null) 30.dp else 0.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            DeviceGlyph(device.platform, device.online, deviceId = device.id)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                NameLine(device.name, pinned) {
                    ArrivingBattery(device.status.battery) { BatteryBadge(it, connected = device.online, inline = true) }
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    PresenceDot(device.online, bluetooth = device.ble)
                    val route = device.route
                    Text(
                        if (device.online) {
                            listOfNotNull(
                                stringResource(R.string.status_online),
                                if (viaHotspot) stringResource(R.string.route_hotspot) else route?.let { routeName(it) },
                                device.rttMs?.let { "$it ms" },
                            ).joinToString(" · ")
                        } else when {
                            quiet -> stringResource(R.string.status_inactive)
                            device.ble -> stringResource(R.string.status_bluetooth)
                            asleep -> stringResource(R.string.status_asleep)
                            else -> stringResource(R.string.status_offline)
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                    )
                }
            }
        }

        BatchStrip(device.id)

        AnimatedVisibility(
            visible = device.online || device.ble || canWake,
            enter = fadeIn() + expandVertically(),
            exit = fadeOut() + shrinkVertically(),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                if (device.online) QuickAction(TandemIcons.Upload, stringResource(R.string.action_files), onSendFiles)
                // A computer: its screen is what is reached for most, so that is the second pill; the clipboard is on its page. Without
                // the screen of that computer set up, a press says what is missing there.
                val computer = device.platform == TandemPlatform.MAC_OS || device.platform == TandemPlatform.LINUX || device.platform == TandemPlatform.WINDOWS
                if (computer && device.online) {
                    val context = LocalContext.current
                    val mac = device.platform == TandemPlatform.MAC_OS
                    QuickAction(TandemIcons.Desktop, stringResource(if (mac) R.string.tile_control_mac else R.string.tile_control_computer)) {
                        if ("screen.host" in device.caps) onControl()
                        else android.widget.Toast.makeText(
                            context, if (mac) R.string.control_sub_setup else R.string.control_sub_unavailable, android.widget.Toast.LENGTH_LONG,
                        ).show()
                    }
                } else if (device.online || device.ble) {
                    QuickAction(TandemIcons.Paste, stringResource(R.string.action_clipboard), onSendClipboard)
                }
                if (canWake) QuickAction(TandemIcons.Power, stringResource(R.string.action_wake), onWake)
            }
        }
    }
    if (onMenu != null) CardMenuDots(onClick = onMenu, modifier = Modifier.align(Alignment.TopEnd))
    }
}

/** "Receiving 5 of 23 files" with a bar, on the card of the device they come from (or go to), for as long as the set is under way. */
@Composable
private fun BatchStrip(peer: String) {
    val host = androidx.compose.ui.platform.LocalContext.current.graph.host
    val batches by host.batches.collectAsState()
    val transfers by host.transfers.collectAsState()
    val batch = batches.values.firstOrNull { it.peer == peer }
    AnimatedVisibility(visible = batch != null, enter = fadeIn() + expandVertically(), exit = fadeOut() + shrinkVertically()) {
        val shown = batch ?: return@AnimatedVisibility
        val running = transfers.filter { it.peer == peer && it.state == nl.markmaaktmedia.tandem.engine.TransferItem.State.Active }
        val fraction = ((shown.done + if (running.isEmpty()) 0.0 else running.sumOf { it.fraction.toDouble() } / running.size) / shown.total).toFloat().coerceIn(0f, 1f)
        val animated by androidx.compose.animation.core.animateFloatAsState(fraction, nl.markmaaktmedia.tandem.ui.theme.TandemMotion.spatial(), label = "batchProgress")
        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(
                stringResource(if (shown.incoming) R.string.batch_receiving else R.string.batch_sending, minOf(shown.done + 1, shown.total), shown.total),
                style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary,
            )
            nl.markmaaktmedia.tandem.ui.components.WavyProgress(animated, MaterialTheme.colorScheme.primary, MaterialTheme.colorScheme.surfaceContainerHighest)
        }
    }
}

@Composable
private fun QuickAction(icon: androidx.compose.ui.graphics.painter.Painter, label: String, onClick: () -> Unit) = Pill(icon, label, false, onClick)

@Composable
private fun Pill(
    icon: androidx.compose.ui.graphics.painter.Painter,
    label: String,
    on: Boolean,
    onClick: () -> Unit,
) {
    val container by androidx.compose.animation.animateColorAsState(
        // Bold, the main colour with white on it, as PixelPlayer's buttons; what is on right now takes the third colour.
        if (on) MaterialTheme.colorScheme.tertiary else MaterialTheme.colorScheme.primary, label = "pill",
    )
    val content by androidx.compose.animation.animateColorAsState(
        if (on) MaterialTheme.colorScheme.onTertiary else MaterialTheme.colorScheme.onPrimary, label = "pillContent",
    )
    Row(
        Modifier
            .clip(PillShape)
            .background(container)
            .bouncyClickable(onClick = onClick)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(icon, null, tint = content, modifier = Modifier.size(18.dp))
        Text(label, style = MaterialTheme.typography.labelLarge, color = content)
    }
}
