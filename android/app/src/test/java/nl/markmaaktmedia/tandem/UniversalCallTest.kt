package nl.markmaaktmedia.tandem

import nl.markmaaktmedia.tandem.calls.UniversalCall
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UniversalCallTest {
    @Test
    fun backToThePhoneLeavesTheMicrophoneAsItWas() {
        assertTrue(UniversalCall.micMutedAfter(callEnded = false, mutedBefore = true))
        assertFalse(UniversalCall.micMutedAfter(callEnded = false, mutedBefore = false))
    }

    @Test
    fun theEndOfTheCallAlwaysGivesTheMicrophoneBack() {
        // Muted from the computer before Universal Call: left like that after the call, every app on the phone would be deaf.
        assertFalse(UniversalCall.micMutedAfter(callEnded = true, mutedBefore = true))
        assertFalse(UniversalCall.micMutedAfter(callEnded = true, mutedBefore = false))
    }
}
