package nl.markmaaktmedia.tandem.watch.protocol

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class AppIconMessageTest {
    private fun icon(appId: String, size: Int = 32) = Message.AppIcon(appId, ByteArray(size) { it.toByte() })

    @Test
    fun anIconSurvivesTheLink() {
        val sent = icon("com.example.chat", Message.AppIcon.MAX_BYTES)
        assertEquals(sent, MessageCodec.decode(MessageCodec.encode(sent)))
    }

    @Test
    fun theSymbolOfItsNotificationsGoesWithIt() {
        val sent = Message.AppIcon("com.example.chat", ByteArray(40) { 1 }, ByteArray(12) { 2 })
        val back = MessageCodec.decode(MessageCodec.encode(sent)) as Message.AppIcon
        assertEquals(sent, back)
        assertEquals(12, back.glyph?.size)
    }

    @Test
    fun anIconFromAnOlderPhoneHasNoSymbol() {
        val older = ByteWriter().u8(0x14).str("com.example.chat").bytes(ByteArray(40) { 1 }).toByteArray()
        assertEquals(Message.AppIcon("com.example.chat", ByteArray(40) { 1 }), MessageCodec.decode(older))
    }

    @Test
    fun anIconWithAndOneWithoutASymbolDiffer() {
        val image = ByteArray(8) { 1 }
        assertTrue(Message.AppIcon("a", image) != Message.AppIcon("a", image, ByteArray(2)))
        assertTrue(Message.AppIcon("a", image, ByteArray(2)) != Message.AppIcon("a", image))
    }

    @Test
    fun anIconIsThereBeforeItsNotification() {
        val queue = OutboundQueue()
        queue.offer(icon("com.example.chat"))
        queue.offer(Message.NotificationRemoved("key"))
        assertTrue(queue.poll() is Message.AppIcon)
    }

    @Test
    fun theIconsOfDifferentAppsAllWait() {
        val queue = OutboundQueue()
        queue.offer(icon("com.example.chat"))
        queue.offer(icon("com.example.mail"))
        assertEquals("com.example.chat", (queue.poll() as Message.AppIcon).appId)
        assertEquals("com.example.mail", (queue.poll() as Message.AppIcon).appId)
    }

    @Test
    fun findingTheWatchOvertakesTheRest() {
        val queue = OutboundQueue()
        queue.offer(icon("com.example.chat"))
        queue.offer(Message.UpdatePart(302, 0, ByteArray(16)))
        queue.offer(Message.FindDevice(true))
        queue.offer(Message.FindDevice(false))
        assertEquals(Message.FindDevice(false), queue.poll())
        assertTrue(queue.poll() is Message.AppIcon)
    }

    @Test
    fun aCallOvertakesAnIcon() {
        val queue = OutboundQueue()
        queue.offer(icon("com.example.chat"))
        queue.offer(Message.Call(null))
        assertTrue(queue.poll() is Message.Call)
    }
}
