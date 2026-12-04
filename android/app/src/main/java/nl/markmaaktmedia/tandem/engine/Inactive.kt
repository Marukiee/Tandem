package nl.markmaaktmedia.tandem.engine

import uniffi.tandem_core.TandemDevice

/*
 * A device that is set inactive for the whole circle keeps its connection, but nothing goes over it except ringing and setting it
 * active again. While this phone itself is inactive the same holds for every other device. The core refuses the rest anyway; these
 * say it before anything is tried, so nothing waits, spins or claims to work.
 */

/** Nothing but ringing goes between this phone and the device: it is inactive, or this phone is. */
fun TandemDevice.quiet(selfInactive: Boolean): Boolean = inactive || selfInactive

/** Connected and not [quiet]: what can be sent to and worked with now. */
fun TandemDevice.reachable(selfInactive: Boolean): Boolean = online && !quiet(selfInactive)

/** The device as the parts of a page that need the connection see it: a quiet one is offline to them, over Bluetooth too. */
fun TandemDevice.asReachable(selfInactive: Boolean): TandemDevice = if (quiet(selfInactive)) copy(online = false, ble = false) else this

fun EngineHost.quiet(id: String): Boolean = selfInactive.value || device(id)?.inactive == true

fun EngineHost.reachable(device: TandemDevice): Boolean = device.reachable(selfInactive.value)

/** The devices that can be sent to now, for what picks its targets by itself. */
fun EngineHost.reachableDevices(): List<TandemDevice> = devices.value.filter { reachable(it) }
