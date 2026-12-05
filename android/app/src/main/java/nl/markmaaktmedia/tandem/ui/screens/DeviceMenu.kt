package nl.markmaaktmedia.tandem.ui.screens

import android.widget.Toast
import androidx.compose.foundation.layout.size
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch
import nl.markmaaktmedia.tandem.R
import nl.markmaaktmedia.tandem.engine.EngineHost
import nl.markmaaktmedia.tandem.engine.FindDevices
import nl.markmaaktmedia.tandem.engine.asReachable
import nl.markmaaktmedia.tandem.engine.quiet
import nl.markmaaktmedia.tandem.graph
import nl.markmaaktmedia.tandem.ui.components.TandemConfirmDialog
import nl.markmaaktmedia.tandem.ui.theme.TandemIcons
import uniffi.tandem_core.TandemDevice
import uniffi.tandem_core.TandemPlatform

/**
 * The menu of a device card on the first page, on a long press: what is done most with that device without opening its page. The
 * same items as the menu of a device row on the computers, in the same order, less the shared mouse, which a phone does not have of
 * its own. Each item does what the same row on the page of the device does, and is grey for the same reasons: grey still answers a
 * tap, with what is missing, as those rows do.
 *
 * [device] is as the core gives it: ringing goes through to an inactive device, so only that item looks past [selfInactive].
 */
@Composable
internal fun DeviceCardMenu(
    device: TandemDevice,
    selfInactive: Boolean,
    expanded: Boolean,
    onDismiss: () -> Unit,
    onSendFiles: () -> Unit,
    onControl: () -> Unit,
    onOpenSettings: () -> Unit,
) {
    val context = LocalContext.current
    val graph = context.graph
    val host = graph.host
    val quiet = device.quiet(selfInactive)
    val reach = device.asReachable(selfInactive)
    val quietWhy = stringResource(if (selfInactive) R.string.inactive_self_off_sub else R.string.inactive_off_sub)
    val computer = device.platform == TandemPlatform.MAC_OS || device.platform == TandemPlatform.LINUX || device.platform == TandemPlatform.WINDOWS
    val phone = device.platform == TandemPlatform.ANDROID
    val ringing by FindDevices.ringing.collectAsState()
    var confirmRemove by remember { mutableStateOf(false) }
    val say = { text: String -> Toast.makeText(context, text, Toast.LENGTH_SHORT).show() }

    DropdownMenu(expanded = expanded, onDismissRequest = onDismiss, offset = DpOffset(16.dp, (-12).dp)) {
        @Composable
        fun item(
            icon: Painter,
            label: String,
            ready: Boolean = true,
            whyNot: String? = null,
            checked: Boolean? = null,
            danger: Boolean = false,
            onClick: () -> Unit,
        ) {
            val scheme = MaterialTheme.colorScheme
            val colors = when {
                danger -> MenuDefaults.itemColors(textColor = scheme.error, leadingIconColor = scheme.error)
                !ready -> MenuDefaults.itemColors(textColor = scheme.onSurface.copy(alpha = 0.38f), leadingIconColor = scheme.onSurfaceVariant.copy(alpha = 0.38f))
                else -> MenuDefaults.itemColors()
            }
            DropdownMenuItem(
                text = { Text(label) },
                leadingIcon = { Icon(icon, null, Modifier.size(20.dp)) },
                trailingIcon = if (checked == true) {
                    { Icon(TandemIcons.Check, null, Modifier.size(20.dp), tint = scheme.primary) }
                } else null,
                colors = colors,
                onClick = {
                    onDismiss()
                    if (ready) onClick() else whyNot?.let(say)
                },
            )
        }

        // Files also go to a device that is away: they wait in the queue (P3). Not to an inactive one, which would refuse them.
        item(TandemIcons.Upload, stringResource(R.string.menu_send_files), ready = !quiet, whyNot = quietWhy, onClick = onSendFiles)
        // Over Bluetooth only text fits, as on the page.
        item(
            TandemIcons.Paste, stringResource(R.string.row_send_clipboard), ready = reach.online || reach.ble,
            whyNot = if (quiet) quietWhy else stringResource(R.string.offline_clipboard),
        ) {
            val clip = host.readClipboard()
            val sent = if (reach.online) clip else (clip as? EngineHost.LocalClip.Text)
            when {
                clip == null -> say(context.getString(R.string.send_clipboard_empty))
                sent != null -> graph.scope.launch { host.sendClipboard(listOf(device.id), sent) }
            }
        }
        if (phone || computer) {
            val on = device.id in ringing
            // The connection decides and not whether it is active: an inactive device still rings, as on its page.
            val ready = on || (device.online && (phone || "ring" in device.caps))
            item(
                TandemIcons.Ring, stringResource(if (on) R.string.find_stop_sound else R.string.find_play), ready = ready,
                whyNot = stringResource(if (!device.online) R.string.find_offline_title else R.string.find_old_title, device.name),
            ) {
                FindDevices.ring(context, device.id, !on)
                if (!on && computer) say(context.getString(R.string.find_playing, device.name))
            }
        }
        // The one screen item the card itself has: a computer's screen, to see and control.
        if (computer) {
            val mac = device.platform == TandemPlatform.MAC_OS
            item(
                TandemIcons.Desktop, stringResource(if (mac) R.string.tile_control_mac else R.string.tile_control_computer),
                ready = reach.online, whyNot = if (quiet) quietWhy else stringResource(R.string.offline_control),
            ) {
                if ("screen.host" in device.caps) onControl()
                else say(context.getString(if (mac) R.string.control_sub_setup else R.string.control_sub_unavailable))
            }
        }
        HorizontalDivider()
        // Never grey: it is how an inactive device comes back. For the whole circle and easy to undo, so it asks nothing.
        item(TandemIcons.Power, stringResource(R.string.inactive_title), checked = !device.inactive) {
            graph.scope.launch { runCatching { host.engine?.setInactive(device.id, !device.inactive) }; host.refreshDevices() }
        }
        item(TandemIcons.Settings, stringResource(R.string.menu_device_settings), onClick = onOpenSettings)
        HorizontalDivider()
        item(TandemIcons.Delete, stringResource(R.string.menu_remove_device), danger = true) { confirmRemove = true }
    }

    // The same question as Remove this device in the settings of the device.
    if (confirmRemove) {
        TandemConfirmDialog(
            title = stringResource(R.string.remove_title, device.name),
            body = stringResource(R.string.remove_body),
            confirmLabel = stringResource(R.string.remove_confirm),
            cancelLabel = stringResource(R.string.action_cancel),
            destructive = true,
            onConfirm = {
                confirmRemove = false
                graph.scope.launch { runCatching { host.engine?.removeDevice(device.id) }; host.refreshDevices() }
            },
            onDismiss = { confirmRemove = false },
        )
    }
}
