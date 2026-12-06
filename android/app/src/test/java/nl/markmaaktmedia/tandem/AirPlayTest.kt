package nl.markmaaktmedia.tandem

import nl.markmaaktmedia.tandem.airplay.AirPlayName
import nl.markmaaktmedia.tandem.airplay.AirPlayQueue
import nl.markmaaktmedia.tandem.airplay.AirPlaySessionState
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AirPlayTest {
    private fun frames(n: Int, fill: Byte) = ByteArray(n * 4) { fill }

    // ---- The name ----

    @Test fun aNameIsTrimmedAndLosesItsControlCharacters() {
        assertEquals("Living room", AirPlayName.clean("  Living\u0000 room\n\t "))
        assertEquals("", AirPlayName.clean(" \n "))
    }

    @Test fun aNameIsCutAtSixtyCharacters() {
        assertEquals(60, AirPlayName.clean("a".repeat(100)).length)
        // The cut leaves no trailing space and no half of an emoji.
        assertEquals("a".repeat(59), AirPlayName.clean("a".repeat(59) + " b"))
        val cut = AirPlayName.clean("a".repeat(59) + "😀")
        assertEquals("a".repeat(59), cut)
    }

    @Test fun anEmptyNameFallsBackToThePhoneAndThenToTandem() {
        assertEquals("Pixel", AirPlayName.effective("", "Pixel"))
        assertEquals("Pixel", AirPlayName.effective("  ", " Pixel "))
        assertEquals("Kitchen", AirPlayName.effective("Kitchen", "Pixel"))
        assertEquals("Tandem", AirPlayName.effective("", ""))
    }

    @Test fun theNameOfThePhoneIsNotStoredAsOwnName() {
        assertEquals("", AirPlayName.toStore(" Pixel ", "Pixel"))
        assertEquals("Kitchen", AirPlayName.toStore("Kitchen", "Pixel"))
        assertEquals("", AirPlayName.toStore("", "Pixel"))
    }

    // ---- The queue ----

    @Test fun theQueueGivesSoundInTheOrderItCame() {
        val q = AirPlayQueue()
        q.push(frames(10, 1)); q.push(frames(10, 2)); q.push(frames(10, 3))
        assertEquals(1, q.take(0)!!.bytes[0].toInt())
        assertEquals(2, q.take(0)!!.bytes[0].toInt())
        assertEquals(3, q.take(0)!!.bytes[0].toInt())
        assertNull(q.take(0))
    }

    @Test fun aFullQueueDropsTheOldestAndKeepsTheNewest() {
        val q = AirPlayQueue(maxBytes = 40 * 4)
        for (i in 1..6) q.push(frames(10, i.toByte()))
        assertTrue(q.size <= 40 * 4)
        val seen = generateSequence { q.take(0) }.map { it.bytes[0].toInt() }.toList()
        assertEquals(listOf(3, 4, 5, 6), seen)
    }

    @Test fun oneChunkBiggerThanTheQueueKeepsItsEnd() {
        val q = AirPlayQueue(maxBytes = 8)
        q.push(byteArrayOf(1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3))
        assertArrayEquals(byteArrayOf(2, 2, 2, 2, 3, 3, 3, 3), q.take(0)!!.bytes)
    }

    @Test fun halfAFrameIsNeverQueued() {
        val q = AirPlayQueue()
        q.push(byteArrayOf(1, 2, 3, 4, 5, 6))
        assertArrayEquals(byteArrayOf(1, 2, 3, 4), q.take(0)!!.bytes)
        q.push(byteArrayOf(1, 2))
        assertNull(q.take(0))
    }

    @Test fun aFlushEmptiesTheQueueAndMarksWhatComesAfter() {
        val q = AirPlayQueue()
        q.push(frames(5, 1))
        val before = q.generation
        q.flush()
        assertEquals(0, q.size)
        assertNull(q.take(0))
        assertEquals(before + 1, q.generation)
        q.push(frames(5, 2))
        assertEquals(before + 1, q.take(0)!!.generation)
    }

    @Test fun aClosedQueueTakesNoMoreAndWakesWhoWaits() {
        val q = AirPlayQueue()
        q.close()
        q.push(frames(5, 1))
        assertEquals(0, q.size)
        assertNull(q.take(1000))
    }

    @Test fun aWaitingTakeGetsSoundThatComesLater() {
        val q = AirPlayQueue()
        var got: AirPlayQueue.Taken? = null
        val t = Thread { got = q.take(2000) }
        t.start()
        Thread.sleep(50)
        q.push(frames(3, 7))
        t.join(2000)
        assertNotNull(got)
        assertEquals(7, got!!.bytes[0].toInt())
    }

    // ---- The session ----

    @Test fun aSessionGoesThroughStartedTrackAndEnded() {
        val s = AirPlaySessionState()
        assertEquals("Mark's iPhone", s.started(1u, "Mark's iPhone").sender)
        val withTrack = s.track(1u, "Song", "Band")!!
        assertEquals("Song", withTrack.title)
        assertEquals("Band", s.current!!.artist)
        assertTrue(s.flushed(1u))
        assertTrue(s.ended(1u))
        assertNull(s.current)
    }

    @Test fun callsForAnotherOrUnknownSessionMeanNothing() {
        val s = AirPlaySessionState()
        assertFalse(s.ended(9u))
        assertFalse(s.flushed(9u))
        s.started(1u, "A")
        assertNull(s.track(2u, "x", "y"))
        assertFalse(s.ended(2u))
        assertEquals("", s.current!!.title)
        assertTrue(s.isCurrent(1u))
    }

    @Test fun aSecondStartReplacesTheFirst() {
        val s = AirPlaySessionState()
        s.started(1u, "A")
        s.track(1u, "Song", "Band")
        s.started(2u, "B")
        assertEquals(2uL, s.current!!.session)
        assertEquals("", s.current!!.title)
        // The end of the first is late and must not end the second.
        assertFalse(s.ended(1u))
        assertTrue(s.isCurrent(2u))
    }

    @Test fun aTitleThatComesBeforeItsStartIsKeptForThatSessionOnly() {
        val s = AirPlaySessionState()
        assertNull(s.track(5u, "Early", "Bird"))
        assertEquals("Early", s.started(5u, "A").title)
        val t = AirPlaySessionState()
        t.track(5u, "Early", "Bird")
        assertEquals("", t.started(6u, "B").title)
    }

    @Test fun anEndedSessionCannotBeEndedAgainOrGetATitle() {
        val s = AirPlaySessionState()
        s.started(1u, "A")
        assertTrue(s.ended(1u))
        assertFalse(s.ended(1u))
        assertNull(s.track(1u, "x", "y"))
        assertNull(s.current)
    }

    @Test fun theLineUnderTheTitleHasWhatIsKnown() {
        assertEquals("Song, Band", AirPlaySessionState.trackLine("Song", "Band"))
        assertEquals("Song", AirPlaySessionState.trackLine(" Song ", ""))
        assertEquals("Band", AirPlaySessionState.trackLine("", "Band"))
        assertEquals("", AirPlaySessionState.trackLine("", " "))
    }
}
