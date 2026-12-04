package nl.markmaaktmedia.tandem

import nl.markmaaktmedia.tandem.engine.asReachable
import nl.markmaaktmedia.tandem.engine.quiet
import nl.markmaaktmedia.tandem.engine.reachable
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.tandem_core.TandemDevice
import uniffi.tandem_core.TandemPlatform
import uniffi.tandem_core.TandemStatus

class InactiveTest {
    private fun device(online: Boolean, inactive: Boolean = false, ble: Boolean = false) = TandemDevice(
        id = "phone", name = "Phone", platform = TandemPlatform.ANDROID, online = online, route = null, rttMs = null,
        status = TandemStatus(
            battery = null, network = null, hotspot = null, dnd = null, locked = null, freeStorage = null, asleep = null, wakeMac = null, muted = false,
        ),
        appVersion = null, caps = emptyList(), vouchedByRemoved = false, clipboardEnabled = true, autoAccept = false,
        notificationsEnabled = true, ble = ble, features = emptyList(), inactive = inactive,
    )

    @Test fun anInactiveDeviceIsNotReachedWhileItIsConnected() {
        val phone = device(online = true, inactive = true)
        assertTrue(phone.quiet(selfInactive = false))
        assertFalse(phone.reachable(selfInactive = false))
    }

    @Test fun whileThisPhoneIsInactiveNoDeviceIsReached() {
        val mac = device(online = true)
        assertTrue(mac.quiet(selfInactive = true))
        assertFalse(mac.reachable(selfInactive = true))
        assertTrue(mac.reachable(selfInactive = false))
    }

    @Test fun thePageSeesAnInactiveDeviceAsOneThatIsAwayAlsoOverBluetooth() {
        val shown = device(online = true, inactive = true, ble = true).asReachable(selfInactive = false)
        assertFalse(shown.online)
        assertFalse(shown.ble)
        assertTrue(shown.inactive)
        assertEquals("phone", shown.id)
    }

    @Test fun anActiveDeviceIsShownAsItIs() {
        val phone = device(online = true, ble = true)
        assertSame(phone, phone.asReachable(selfInactive = false))
    }
}
