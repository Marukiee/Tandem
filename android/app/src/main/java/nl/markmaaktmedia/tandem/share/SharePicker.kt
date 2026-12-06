package nl.markmaaktmedia.tandem.share

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.ui.components.BatteryBadge
import nl.markmaaktmedia.tandem.ui.components.DeviceGlyph
import nl.markmaaktmedia.tandem.ui.components.PillSpinner
import nl.markmaaktmedia.tandem.ui.components.PresenceDot
import nl.markmaaktmedia.tandem.ui.components.PrimaryPillButton
import nl.markmaaktmedia.tandem.ui.components.SecondaryPillButton
import nl.markmaaktmedia.tandem.ui.components.bouncyClickable
import nl.markmaaktmedia.tandem.ui.theme.LocalTandemExtraColors
import nl.markmaaktmedia.tandem.ui.theme.SquircleShape
import nl.markmaaktmedia.tandem.ui.theme.TandemIcons
import nl.markmaaktmedia.tandem.ui.theme.TandemMotion
import nl.markmaaktmedia.tandem.engine.asReachable
import nl.markmaaktmedia.tandem.engine.quiet
import nl.markmaaktmedia.tandem.engine.reachable
import uniffi.tandem_core.TandemDevice

sealed interface SendPhase {
    data object Choosing : SendPhase
    data object Sending : SendPhase
    /** [count] devices got it now; [queued] more get it when they are back. */
    data class Done(val count: Int, val queued: Int = 0) : SendPhase
    data class Failed(val reason: String) : SendPhase
}

/**
 * The sheet that appears when you share something to Tandem: every device that is
 * online, as a tile you can tap to add or remove, and one button to send.
 * With a single device online it is preselected, so sharing is two taps.
 */
@Composable
fun SharePickerSheet(
    devices: List<TandemDevice>,
    phase: SendPhase,
    summary: String,
    preview: @Composable () -> Unit,
    onSend: (List<String>) -> Unit,
    onClose: () -> Unit,
    /** Ticked before the person chooses, such as the device of a shortcut that has to be confirmed with a tap. */
    ticked: Set<String> = emptySet(),
    nearbyOn: Boolean = false,
    /** Chosen as Quick Share in the share menu: the devices of Tandem are left out. */
    nearbyOnly: Boolean = false,
    onEnableNearby: () -> Unit = {},
    nearby: List<nl.markmaaktmedia.tandem.quickshare.QuickShareHost.Peer> = emptyList(),
    nearbyPin: String? = null,
    onSendNearby: (nl.markmaaktmedia.tandem.quickshare.QuickShareHost.Peer) -> Unit = {},
    /** This phone is inactive: no device can be picked. */
    selfInactive: Boolean = false,
) {
    // What can be picked: an inactive device is shown, as one that is away, but nothing goes to it, and All leaves it out.
    val online = devices.filter { it.reachable(selfInactive) }
    var selected by remember { mutableStateOf<Set<String>>(emptySet()) }
    // With one device there is nothing to choose. What is ticked from the start is taken as soon as it is online.
    LaunchedEffect(online.map { it.id }, ticked) {
        selected = when {
            online.size == 1 -> setOf(online[0].id)
            else -> selected.filter { id -> online.any { it.id == id } }.toSet().ifEmpty { ticked.filter { id -> online.any { it.id == id } }.toSet() }
        }
    }

    Column(
        Modifier
            .fillMaxWidth()
            .clip(androidx.compose.foundation.shape.RoundedCornerShape(topStart = 36.dp, topEnd = 36.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerLow)
            .navigationBarsPadding()
            .padding(horizontal = 20.dp)
            .padding(top = 10.dp, bottom = 20.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(Modifier.width(38.dp).height(4.dp).clip(CircleShape).background(MaterialTheme.colorScheme.outlineVariant))
        Spacer(Modifier.height(18.dp))

        AnimatedContent(
            targetState = phase,
            transitionSpec = { (fadeIn(TandemMotion.fadeSpec()) + scaleIn(TandemMotion.springy(), 0.94f)) togetherWith fadeOut(TandemMotion.fadeSpec()) },
            label = "sharePhase",
        ) { current ->
            when (current) {
                SendPhase.Choosing -> Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                        preview()
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(stringResource(R.string.share_send_to), style = MaterialTheme.typography.titleLarge)
                            Text(summary, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2)
                        }
                    }
                    if (!nearbyOnly) {
                    if (online.isEmpty()) {
                        Column(Modifier.fillMaxWidth().padding(vertical = 24.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            PillSpinner(size = 36.dp)
                            Text(
                                stringResource(if (devices.isEmpty()) R.string.share_none_paired else R.string.share_none_online),
                                style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
                            )
                        }
                    } else {
                        // Two to a row, every tile the same size: a last tile on its own keeps half the width, and the tiles of a
                        // row are as high as the highest one.
                        Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            // Online first, so the ones that can be chosen are at the top. Within each group the order stays.
                            devices.sortedBy { !it.reachable(selfInactive) }.chunked(2).forEach { pair ->
                                Row(Modifier.fillMaxWidth().height(IntrinsicSize.Max), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                    pair.forEach { device ->
                                        val quiet = device.quiet(selfInactive)
                                        DeviceTile(
                                            device = device.asReachable(selfInactive),
                                            quiet = quiet,
                                            selected = device.id in selected,
                                            onClick = { if (device.reachable(selfInactive)) selected = if (device.id in selected) selected - device.id else selected + device.id },
                                            modifier = Modifier.weight(1f).fillMaxHeight(),
                                        )
                                    }
                                    if (pair.size == 1) Spacer(Modifier.weight(1f))
                                }
                            }
                        }
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                            if (online.size > 1) {
                                SecondaryPillButton(
                                    stringResource(if (selected.size == online.size) R.string.share_none else R.string.share_all),
                                    { selected = if (selected.size == online.size) emptySet() else online.map { it.id }.toSet() },
                                )
                            }
                            Spacer(Modifier.weight(1f))
                            PrimaryPillButton(
                                label = if (selected.size > 1) stringResource(R.string.share_send_many, selected.size) else stringResource(R.string.share_send),
                                onClick = { onSend(selected.toList()) },
                                icon = TandemIcons.Send,
                                enabled = selected.isNotEmpty(),
                            )
                        }
                    }
                    }
                    if (nearbyOn) NearbySection(nearby, onSendNearby) else if (nearbyOnly) {
                        Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            Text(stringResource(R.string.quickshare_off_hint), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
                            PrimaryPillButton(stringResource(R.string.quickshare_turn_on), onEnableNearby)
                        }
                    }
                }

                SendPhase.Sending -> StatusBlock {
                    PillSpinner(size = 44.dp)
                    Text(stringResource(R.string.share_sending), style = MaterialTheme.typography.titleMedium)
                    nearbyPin?.let {
                        Text(
                            stringResource(R.string.quickshare_pin_compare, it),
                            style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center,
                        )
                    }
                }

                is SendPhase.Done -> StatusBlock {
                    val scale by animateFloatAsState(1f, TandemMotion.bouncy(), label = "doneScale")
                    Box(Modifier.size(64.dp).scale(scale).clip(CircleShape).background(LocalTandemExtraColors.current.online.copy(alpha = 0.18f)), contentAlignment = Alignment.Center) {
                        Icon(TandemIcons.CheckCircleFilled, null, tint = LocalTandemExtraColors.current.online, modifier = Modifier.size(38.dp))
                    }
                    Text(
                        if (current.count == 0) stringResource(R.string.share_queued)
                        else androidx.compose.ui.res.pluralStringResource(R.plurals.share_done_n, current.count, current.count),
                        style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center,
                    )
                }

                is SendPhase.Failed -> StatusBlock {
                    Icon(TandemIcons.Error, null, tint = MaterialTheme.colorScheme.error, modifier = Modifier.size(40.dp))
                    Text(current.reason, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
                    SecondaryPillButton(stringResource(R.string.action_close), onClose)
                }
            }
        }
    }
}

/** The devices Quick Share found nearby, as round targets like the share sheet of Android has them. */
@Composable
private fun NearbySection(peers: List<nl.markmaaktmedia.tandem.quickshare.QuickShareHost.Peer>, onSend: (nl.markmaaktmedia.tandem.quickshare.QuickShareHost.Peer) -> Unit) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(
            stringResource(R.string.quickshare_nearby_share),
            style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 6.dp),
        )
        if (peers.isEmpty()) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                PillSpinner(size = 22.dp)
                Text(stringResource(R.string.quickshare_searching), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        } else {
            // A device that does not say who it is (visible to its contacts only) cannot be sent to, as on the other screens of Quick Share:
            // it is counted under the tiles and not drawn as a tile without a name.
            val named = peers.filter { it.name.isNotBlank() }
            val unnamed = peers.size - named.size
            if (named.isNotEmpty()) {
                FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp), verticalArrangement = Arrangement.spacedBy(10.dp), maxItemsInEachRow = 3) {
                    named.forEach { peer -> NearbyTile(peer, { onSend(peer) }, Modifier.weight(1f)) }
                }
            }
            if (unnamed > 0) {
                Text(
                    androidx.compose.ui.res.pluralStringResource(R.plurals.quickshare_unnamed, unnamed, unnamed),
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 6.dp),
                )
            }
        }
    }
}

@Composable
private fun NearbyTile(peer: nl.markmaaktmedia.tandem.quickshare.QuickShareHost.Peer, onClick: () -> Unit, modifier: Modifier = Modifier) {
    Column(
        modifier
            .clip(SquircleShape(26.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerHigh)
            .bouncyClickable(onClick = onClick)
            .padding(horizontal = 8.dp, vertical = 14.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(Modifier.size(48.dp).clip(CircleShape).background(MaterialTheme.colorScheme.primary), contentAlignment = Alignment.Center) {
            Icon(
                if (peer.kind == uniffi.tandem_core.TandemQsKind.PHONE) TandemIcons.Phone else TandemIcons.Desktop, null,
                tint = MaterialTheme.colorScheme.onPrimary, modifier = Modifier.size(24.dp),
            )
        }
        Text(peer.name, style = MaterialTheme.typography.labelMedium, maxLines = 2, textAlign = TextAlign.Center)
    }
}

@Composable
private fun StatusBlock(content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth().padding(vertical = 28.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) { content() }
}

@Composable
private fun DeviceTile(device: TandemDevice, selected: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier, quiet: Boolean = false) {
    val container by animateColorAsState(
        if (selected) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainerHigh,
        TandemMotion.colourSpec(), label = "tile",
    )
    Box(
        modifier
            .clip(SquircleShape(26.dp))
            .background(container)
            .bouncyClickable(enabled = device.online, onClick = onClick),
    ) {
        Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            DeviceGlyph(device.platform, device.online, size = 44.dp, onTile = selected, deviceId = device.id)
            // A chosen tile is in the container colour, so what is on it takes the ink of that colour.
            val ink = MaterialTheme.colorScheme.onPrimaryContainer
            Text(
                device.name, style = MaterialTheme.typography.titleSmall, maxLines = 1,
                color = when {
                    selected -> ink
                    device.online -> MaterialTheme.colorScheme.onSurface
                    else -> MaterialTheme.colorScheme.onSurfaceVariant
                },
            )
            // A fixed height, so the battery badge of one device does not make its tile taller than the one next to it.
            Row(Modifier.height(26.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                PresenceDot(device.online)
                Text(
                    stringResource(if (quiet) R.string.status_inactive else if (device.online) R.string.status_online else R.string.status_offline),
                    style = MaterialTheme.typography.bodySmall, color = if (selected) ink.copy(alpha = 0.8f) else MaterialTheme.colorScheme.onSurfaceVariant,
                )
                device.status.battery?.takeIf { device.online }?.let { BatteryBadge(it, ink = if (selected) ink else null) }
            }
        }
        // In the corner, as far from the top as from the side.
        androidx.compose.animation.AnimatedVisibility(
            visible = selected,
            modifier = Modifier.align(Alignment.TopEnd).padding(14.dp),
            enter = scaleIn(TandemMotion.springy()) + fadeIn(),
            exit = fadeOut(),
        ) {
            Icon(TandemIcons.CheckCircleFilled, null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(26.dp))
        }
    }
}
