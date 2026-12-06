package nl.markmaaktmedia.tandem.watch.protocol

import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals
import kotlin.test.assertNull

class WatchUpdateTest {
    private val file = ByteArray(WatchUpdate.PART_BYTES * 2 + 123) { (it * 31).toByte() }

    @Test
    fun `parts follow what the watch asks for until it has it all`() {
        var have = ByteArray(0)
        var want = Message.UpdateWant(302, 0)
        var parts = 0
        while (true) {
            val part = WatchUpdate.partFor(want, 302, file) ?: break
            assertEquals(have.size.toLong(), part.offset)
            have += part.bytes
            parts++
            want = Message.UpdateWant(302, have.size.toLong())
        }
        assertEquals(3, parts)
        assertContentEquals(file, have)
    }

    @Test
    fun `a watch that has part of it goes on from there`() {
        val part = WatchUpdate.partFor(Message.UpdateWant(302, WatchUpdate.PART_BYTES.toLong()), 302, file)!!
        assertEquals(WatchUpdate.PART_BYTES.toLong(), part.offset)
        assertContentEquals(file.copyOfRange(WatchUpdate.PART_BYTES, WatchUpdate.PART_BYTES * 2), part.bytes)
    }

    @Test
    fun `nothing is sent for another version or past the end`() {
        assertNull(WatchUpdate.partFor(Message.UpdateWant(301, 0), 302, file))
        assertNull(WatchUpdate.partFor(Message.UpdateWant(302, file.size.toLong()), 302, file))
        assertNull(WatchUpdate.partFor(Message.UpdateWant(302, -1), 302, file))
    }

    @Test
    fun `a part fits in one message of the link`() {
        val part = WatchUpdate.partFor(Message.UpdateWant(302, 0), 302, file)!!
        assert(MessageCodec.encode(part).size < 64 * 1024)
    }

    @Test
    fun `an offer of nothing, or of too much, or with a hash of the wrong length is refused`() {
        val sha = ByteArray(32)
        assertEquals(true, WatchUpdate.offerAcceptable(1, sha))
        assertEquals(true, WatchUpdate.offerAcceptable(WatchUpdate.MAX_BYTES, sha))
        assertEquals(false, WatchUpdate.offerAcceptable(0, sha))
        assertEquals(false, WatchUpdate.offerAcceptable(-5, sha))
        assertEquals(false, WatchUpdate.offerAcceptable(WatchUpdate.MAX_BYTES + 1, sha))
        assertEquals(false, WatchUpdate.offerAcceptable(1000, ByteArray(31)))
        assertEquals(false, WatchUpdate.offerAcceptable(1000, ByteArray(0)))
        assertEquals(false, WatchUpdate.offerAcceptable(1000, ByteArray(33)))
    }

    @Test
    fun `the watch app is only offered while it charges or is at half full`() {
        assertEquals(true, WatchUpdate.mayOffer(charging = true, level = 5))
        assertEquals(true, WatchUpdate.mayOffer(charging = true, level = null))
        assertEquals(true, WatchUpdate.mayOffer(charging = false, level = 50))
        assertEquals(true, WatchUpdate.mayOffer(charging = null, level = 80))
        assertEquals(false, WatchUpdate.mayOffer(charging = false, level = 49))
        assertEquals(false, WatchUpdate.mayOffer(charging = false, level = null))
        assertEquals(false, WatchUpdate.mayOffer(charging = null, level = 49))
    }

    @Test
    fun `with nothing known yet it waits for the first status`() {
        assertEquals(false, WatchUpdate.mayOffer(charging = null, level = null))
    }
}
