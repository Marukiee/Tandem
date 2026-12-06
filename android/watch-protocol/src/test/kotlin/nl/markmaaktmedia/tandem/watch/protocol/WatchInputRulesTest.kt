package nl.markmaaktmedia.tandem.watch.protocol

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class WatchInputRulesTest {
    @Test
    fun onlyTheKeysTheWatchHasGoOnToTheComputer() {
        assertTrue(WatchInputRules.key(WatchInputRules.KEY_LEFT, 0))
        assertTrue(WatchInputRules.key(WatchInputRules.KEY_RIGHT, 0))
        // Return, space, a letter, and the keys of Spotlight and a terminal: none of them is on the watch.
        for (code in listOf(0, 36, 49, 53, 122, 125, 126, 0xFFFF)) assertFalse(WatchInputRules.key(code, 0), "key $code")
        // An arrow with Command or Control held is another command altogether.
        for (mods in 1..255) assertFalse(WatchInputRules.key(WatchInputRules.KEY_LEFT, mods), "mods $mods")
    }

    @Test
    fun aClickIsAtMostATripleClick() {
        assertEquals(1, WatchInputRules.clicks(0))
        assertEquals(1, WatchInputRules.clicks(1))
        assertEquals(2, WatchInputRules.clicks(2))
        assertEquals(3, WatchInputRules.clicks(3))
        assertEquals(3, WatchInputRules.clicks(255))
    }

    @Test
    fun anActionIsForTheCallItWasPressedFor() {
        assertTrue(WatchInputRules.forThisCall("7", "7"))
        // A hang-up that arrives late must not end the call that came after it, and without a call there is nothing to act on.
        assertFalse(WatchInputRules.forThisCall("7", "8"))
        assertFalse(WatchInputRules.forThisCall("7", null))
    }

    @Test
    fun theAppOfANotificationIsReadFromItsKey() {
        assertEquals("com.whatsapp", NotificationRules.appOfKey("0|com.whatsapp|1|null|10234"))
        assertEquals("org.example", NotificationRules.appOfKey("10|org.example|42|tag|with|bars|10100"))
        // Not a key of the system: no app, so nothing is done with it.
        for (key in listOf("", "0", "0|", "|", "nonsense")) assertEquals(null, NotificationRules.appOfKey(key), "key '$key'")
    }
}
