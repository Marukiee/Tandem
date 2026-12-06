package nl.markmaaktmedia.tandem

import nl.markmaaktmedia.tandem.calls.SilencedRinger
import nl.markmaaktmedia.tandem.calls.mayDialFromAfar
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CallRulesTest {
    @Test
    fun ordinaryNumbersMayBeDialledFromAfar() {
        for (number in listOf("0612345678", "+31 6 12345678", "+31-6-1234-5678", "(020) 123 4567", "112")) {
            assertTrue(number, mayDialFromAfar(number))
        }
    }

    @Test
    fun codesForTheNetworkAreRefused() {
        for (number in listOf("**21*0612345678#", "*#06#", "*31#0612345678", "0612345678#", "#31#", "06*12")) {
            assertFalse(number, mayDialFromAfar(number))
        }
    }

    @Test
    fun nothingToDialIsRefused() {
        for (number in listOf("", "   ", "+", "()-", "abc")) assertFalse(number, mayDialFromAfar(number))
    }

    @Test
    fun theRingerComesBackWhenItIsStillSilenced() {
        val ringer = SilencedRinger()
        ringer.silenced(before = 5, now = 0)
        assertEquals(5, ringer.restore(current = 0))
    }

    @Test
    fun aRingerThePersonChangedIsLeftAlone() {
        val ringer = SilencedRinger()
        ringer.silenced(before = 5, now = 0)
        assertNull(ringer.restore(current = 3))
    }

    @Test
    fun theRingerIsPutBackOnlyOnce() {
        val ringer = SilencedRinger()
        ringer.silenced(before = 5, now = 0)
        assertEquals(5, ringer.restore(current = 0))
        assertNull(ringer.restore(current = 0))
    }

    @Test
    fun silencingTwiceKeepsTheVolumeFromBefore() {
        val ringer = SilencedRinger()
        ringer.silenced(before = 5, now = 0)
        ringer.silenced(before = 0, now = 0)
        assertEquals(5, ringer.restore(current = 0))
    }

    @Test
    fun nothingIsRestoredWhenNothingWasSilenced() {
        val ringer = SilencedRinger()
        assertNull(ringer.restore(current = 0))
        ringer.silenced(before = 0, now = 0)
        assertNull(ringer.restore(current = 0))
    }
}
