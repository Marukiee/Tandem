package nl.markmaaktmedia.tandem

import nl.markmaaktmedia.tandem.ble.AdvertGate
import nl.markmaaktmedia.tandem.ble.AdvertGate.Action
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AdvertGateTest {
    @Test
    fun stopBeforeTheStackAnswersIsSentOnceItHas() {
        // The watch reconnects right after a restart, before the advertisement is up (AN-52).
        val gate = AdvertGate()
        assertEquals(Action.START, gate.requestStart())
        assertEquals(Action.NONE, gate.requestStop())
        assertFalse(gate.isActive)
        assertEquals(Action.STOP, gate.onStarted())
        assertFalse(gate.isActive)
        assertEquals(Action.NONE, gate.requestStop())
    }

    @Test
    fun startAgainBeforeTheAnswerKeepsTheOneOnItsWay() {
        val gate = AdvertGate()
        assertEquals(Action.START, gate.requestStart())
        assertEquals(Action.NONE, gate.requestStop())
        assertEquals(Action.NONE, gate.requestStart())
        assertEquals(Action.NONE, gate.onStarted())
        assertTrue(gate.isOn)
        assertEquals(Action.STOP, gate.requestStop())
    }

    @Test
    fun aFailedStartNeedsNoStop() {
        val gate = AdvertGate()
        gate.requestStart()
        gate.requestStop()
        gate.onFailed()
        assertFalse(gate.isActive)
        assertEquals(Action.NONE, gate.requestStop())
        assertEquals(Action.START, gate.requestStart())
    }

    @Test
    fun restartWhileOnStopsThenStarts() {
        val gate = AdvertGate()
        gate.requestStart()
        gate.onStarted()
        assertEquals(Action.STOP, gate.requestStop())
        assertEquals(Action.START, gate.requestStart())
        assertTrue(gate.isStarting)
    }

    @Test
    fun anAnswerNobodyWaitsForIsStopped() {
        val gate = AdvertGate()
        assertEquals(Action.STOP, gate.onStarted())
    }

    @Test
    fun oneStartAtATime() {
        val gate = AdvertGate()
        assertEquals(Action.START, gate.requestStart())
        assertEquals(Action.NONE, gate.requestStart())
        gate.onStarted()
        assertEquals(Action.NONE, gate.requestStart())
    }
}
