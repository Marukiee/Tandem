package nl.markmaaktmedia.tandem

import nl.markmaaktmedia.tandem.calls.CallTrack
import nl.markmaaktmedia.tandem.calls.LineState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.tandem_core.TandemCallState

class CallTrackTest {
    private var made = 0
    private val call = CallTrack { "${++made}" }

    @Test
    fun aCallThatIsAnsweredEnds() {
        assertEquals(TandemCallState.RINGING, call.on(LineState.RINGING))
        assertEquals(TandemCallState.ACTIVE, call.on(LineState.OFFHOOK))
        assertTrue(call.incoming && call.answered && call.inCall)
        assertEquals(TandemCallState.ENDED, call.on(LineState.IDLE))
        assertTrue(call.idle)
        // The end can still be told to a computer that comes back.
        assertEquals("1", call.id)
    }

    @Test
    fun ringingTwiceIsOneCall() {
        call.on(LineState.RINGING)
        call.on(LineState.RINGING)
        assertEquals("1", call.id)
        assertEquals(TandemCallState.MISSED, call.on(LineState.IDLE))
    }

    @Test
    fun aCallThisPhoneMakesIsNeverMissed() {
        assertEquals(TandemCallState.ACTIVE, call.on(LineState.OFFHOOK))
        assertFalse(call.incoming)
        assertEquals(TandemCallState.ENDED, call.on(LineState.IDLE))
    }

    @Test
    fun theNextCallHasAnIdOfItsOwn() {
        call.on(LineState.OFFHOOK)
        call.on(LineState.IDLE)
        call.on(LineState.OFFHOOK)
        assertEquals("2", call.id)
    }

    @Test
    fun aSecondCallerWhoGivesUpLeavesTheFirstCallToEnd() {
        call.on(LineState.RINGING)
        call.on(LineState.OFFHOOK)
        assertEquals(TandemCallState.RINGING, call.on(LineState.RINGING))
        assertEquals("2", call.id)
        assertEquals(TandemCallState.ACTIVE, call.on(LineState.OFFHOOK))
        assertEquals(TandemCallState.ENDED, call.on(LineState.IDLE))
    }

    @Test
    fun noCallHasNoEnd() {
        assertNull(call.on(LineState.IDLE))
        assertEquals("", call.id)
    }
}
