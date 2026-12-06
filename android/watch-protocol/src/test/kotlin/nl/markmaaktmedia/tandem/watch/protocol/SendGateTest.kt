package nl.markmaaktmedia.tandem.watch.protocol

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class SendGateTest {
    private val gate = SendGate()

    private fun player(playing: Boolean = true, position: Long = 0, title: String = "Song") =
        MediaPlayer("app", "App", title, "Artist", "Album", playing, position, 200_000, "cover")

    private fun note(
        key: String = "k1",
        text: String = "Hello",
        ts: Long = 1_000,
        silent: Boolean = false,
        progress: Int? = null,
    ) = Message.Notification(
        NotificationMsg(key, "app", "App", "Title", text, null, ts, false, silent, emptyList(), null, progress),
    )

    @Test
    fun theSameStateGoesOnlyOnce() {
        val batteries = Message.DeviceBatteries(listOf(DeviceBattery("", "Phone", 80, false, DeviceBattery.PHONE)))
        assertTrue(gate.admit(batteries, 0))
        repeat(50) { assertFalse(gate.admit(batteries.copy(), it * 1_000L)) }
        assertTrue(gate.admit(Message.DeviceBatteries(listOf(DeviceBattery("", "Phone", 79, false, DeviceBattery.PHONE))), 60_000))
    }

    @Test
    fun targetsGoAgainWhenOneComesOnline() {
        val off = Message.PointerTargets(true, listOf(PointerTarget("mac", "Mac", false, true)))
        val on = Message.PointerTargets(true, listOf(PointerTarget("mac", "Mac", true, true)))
        assertTrue(gate.admit(off, 0))
        assertFalse(gate.admit(off, 1))
        assertTrue(gate.admit(on, 2))
        assertTrue(gate.admit(off, 3))
    }

    @Test
    fun aNewLinkStartsFromNothing() {
        val goal = Message.StepGoal(8_000)
        assertTrue(gate.admit(goal, 0))
        assertFalse(gate.admit(goal, 1))
        gate.reset()
        assertTrue(gate.admit(goal, 2))
    }

    @Test
    fun theWatchLearnsOfTheGoalWhenItChanges() {
        assertTrue(gate.admit(Message.StepGoal(8_000), 0))
        assertTrue(gate.admit(Message.StepGoal(10_000), 1))
        assertTrue(gate.admit(Message.StepGoal(8_000), 2))
    }

    @Test
    fun aPlayingSongThatIsOnTimeIsNotSentAgain() {
        assertTrue(gate.admit(Message.MediaPlayers(listOf(player(position = 10_000))), 0))
        // The watch counts along by itself: 5 seconds later the player says 15 seconds.
        assertFalse(gate.admit(Message.MediaPlayers(listOf(player(position = 15_000))), 5_000))
    }

    @Test
    fun aJumpInTheSongIsSent() {
        assertTrue(gate.admit(Message.MediaPlayers(listOf(player(position = 10_000))), 0))
        assertTrue(gate.admit(Message.MediaPlayers(listOf(player(position = 90_000))), 5_000))
    }

    @Test
    fun aPauseOrANewSongIsSent() {
        assertTrue(gate.admit(Message.MediaPlayers(listOf(player(position = 10_000))), 0))
        assertTrue(gate.admit(Message.MediaPlayers(listOf(player(playing = false, position = 15_000))), 5_000))
        assertTrue(gate.admit(Message.MediaPlayers(listOf(player(playing = false, position = 15_000, title = "Other"))), 6_000))
    }

    @Test
    fun aPausedSongThatStandsStillIsNotSentAgain() {
        assertTrue(gate.admit(Message.MediaPlayers(listOf(player(playing = false, position = 10_000))), 0))
        assertFalse(gate.admit(Message.MediaPlayers(listOf(player(playing = false, position = 10_000))), 600_000))
        // Paused, the position does not run on: a different one is somebody dragging the bar.
        assertTrue(gate.admit(Message.MediaPlayers(listOf(player(playing = false, position = 50_000))), 601_000))
    }

    @Test
    fun theSameNotificationPostedAgainIsNotSentAgain() {
        assertTrue(gate.admit(note(), 0))
        assertFalse(gate.admit(note(ts = 5_000, silent = true), 5_000))
        assertFalse(gate.admit(note(ts = 20_000, silent = true), 20_000))
    }

    @Test
    fun newWordsAreSent() {
        assertTrue(gate.admit(note(), 0))
        assertTrue(gate.admit(note(text = "Hello again", ts = 2_000, silent = true), 2_000))
    }

    @Test
    fun theSameWordsMuchLaterAreANewMessage() {
        assertTrue(gate.admit(note(ts = 1_000), 0))
        assertTrue(gate.admit(note(ts = 1_000 + 3 * 60_000, silent = true), 3 * 60_000))
    }

    @Test
    fun aNotificationThatMayBuzzNowIsSentAfterASilentOne() {
        assertTrue(gate.admit(note(silent = true), 0))
        assertTrue(gate.admit(note(silent = false, ts = 2_000), 2_000))
    }

    @Test
    fun aProgressBarIsSentInSteps() {
        assertTrue(gate.admit(note(progress = 10), 0))
        for (percent in 11..19) assertFalse(gate.admit(note(progress = percent, silent = true), 1_000L * percent))
        assertTrue(gate.admit(note(progress = 20, silent = true), 20_000))
        assertTrue(gate.admit(note(progress = 100, silent = true), 30_000))
        assertFalse(gate.admit(note(progress = 100, silent = true), 31_000))
    }

    @Test
    fun aBarThatAppearsOrGoesIsSent() {
        assertTrue(gate.admit(note(), 0))
        assertTrue(gate.admit(note(progress = 5, silent = true), 1_000))
        assertTrue(gate.admit(note(progress = null, silent = true), 2_000))
    }

    @Test
    fun aRemovalOfWhatTheWatchNeverGotIsNotSent() {
        assertFalse(gate.admit(Message.NotificationRemoved("timer"), 0))
        assertTrue(gate.admit(note(key = "chat"), 1))
        assertTrue(gate.admit(Message.NotificationRemoved("chat"), 2))
        assertFalse(gate.admit(Message.NotificationRemoved("chat"), 3))
    }

    @Test
    fun aNotificationThatCameBackAfterARemovalIsNew() {
        assertTrue(gate.admit(note(), 0))
        assertTrue(gate.admit(Message.NotificationRemoved("k1"), 1))
        assertTrue(gate.admit(note(ts = 1_500), 2))
    }

    @Test
    fun whatTheQueueDroppedGoesAgain() {
        val goal = Message.StepGoal(8_000)
        assertTrue(gate.admit(goal, 0))
        gate.dropped(goal)
        assertTrue(gate.admit(goal, 1))
        val first = note()
        assertTrue(gate.admit(first, 2))
        gate.dropped(first)
        assertTrue(gate.admit(note(ts = 3_000, silent = true), 3_000))
    }

    @Test
    fun everythingElseGoesThrough() {
        assertTrue(gate.admit(Message.Ping(1), 0))
        assertTrue(gate.admit(Message.Ping(1), 1))
        assertTrue(gate.admit(Message.FindDevice(true), 2))
        assertTrue(gate.admit(Message.FindDevice(true), 3))
    }

    @Test
    fun anHourOfNoiseCostsTheWatchAFewMessages() {
        // What one hour looked like from the phone's side: a devices refresh a minute (the round trip time moves each time, but the
        // lists made of it do not), a battery broadcast every half minute, an app that posts its progress bar every second for a few
        // minutes, and the same chat notification posted a few times.
        val queue = OutboundQueue(onDrop = gate::dropped)
        var offered = 0
        var sent = 0

        fun send(message: Message, at: Long) {
            offered++
            if (gate.admit(message, at)) {
                queue.offer(message)
                sent++
            }
        }

        val targets = Message.PointerTargets(true, listOf(PointerTarget("mac", "Mac", true, true)))
        val others = listOf(DeviceBattery("mac", "Mac", 61, true, DeviceBattery.COMPUTER))
        val players = listOf(player(playing = false))
        for (minute in 0 until 60) {
            val at = minute * 60_000L
            send(targets, at)
            send(Message.DeviceBatteries(listOf(DeviceBattery("", "Phone", 80, false, DeviceBattery.PHONE)) + others), at)
            send(Message.MediaPlayers(players), at)
            send(Message.DeviceBatteries(listOf(DeviceBattery("", "Phone", 80, false, DeviceBattery.PHONE)) + others), at + 30_000)
        }
        for (second in 0 until 300) send(note(key = "download", progress = second / 3, ts = 1_000 + second * 1_000L, silent = true), 600_000L + second * 1_000L)
        repeat(4) { send(note(key = "chat", ts = 1_000 + it * 10_000L, silent = it > 0), 2_000_000L + it * 10_000L) }

        assertEquals(60 * 4 + 300 + 4, offered)
        // The three states once, the download at 0, 10 and so on up to 90 per cent, and the chat message once.
        assertEquals(3 + 10 + 1, sent)
    }

    private fun batteries(level: Int) = Message.DeviceBatteries(listOf(DeviceBattery("", "Phone", level, false, DeviceBattery.PHONE)))

    private fun targets(online: Boolean) = Message.PointerTargets(true, listOf(PointerTarget("mac", "Mac", online, true)))

    private fun art(player: String, byte: Int = 1) = Message.MediaArt("cover-$player-$byte", ByteArray(4) { byte.toByte() }, player)

    private fun call() = Message.Call(CallMsg("c", CallStatus.RINGING, true, "123", null, 0, false))

    @Test
    fun nothingIsHeldBackForAWatchThatNeverSaidItsScreenState() {
        assertTrue(gate.admit(batteries(80), 0))
        assertTrue(gate.admit(targets(true), 0))
        assertTrue(gate.admit(Message.MediaPlayers(listOf(player())), 0))
        assertTrue(gate.admit(art("a"), 0))
        assertTrue(gate.admit(note(silent = true), 0))
    }

    @Test
    fun withTheScreenOffStateWaitsAndOnlyTheNewestComesOutInOrder() {
        gate.screen(false)
        assertFalse(gate.admit(batteries(80), 0))
        assertFalse(gate.admit(batteries(79), 1))
        assertFalse(gate.admit(targets(false), 2))
        assertFalse(gate.admit(targets(true), 3))
        assertFalse(gate.admit(Message.MediaPlayers(listOf(player(title = "Old"))), 4))
        assertFalse(gate.admit(Message.MediaPlayers(listOf(player(title = "New"))), 5))
        assertFalse(gate.admit(art("a", 1), 6))
        assertFalse(gate.admit(art("b", 1), 7))
        assertFalse(gate.admit(art("a", 2), 8))
        assertFalse(gate.admit(note("k1", silent = true), 9))
        assertFalse(gate.admit(note("k2", silent = true), 10))
        assertEquals(
            listOf(targets(true), batteries(79), Message.MediaPlayers(listOf(player(title = "New"))), art("a", 2), art("b", 1), note("k1", silent = true), note("k2", silent = true)),
            gate.screen(true),
        )
        assertEquals(emptyList(), gate.screen(true))
    }

    @Test
    fun onlyThreePlayersKeepTheirCoverWhileTheScreenIsOff() {
        gate.screen(false)
        listOf("a", "b", "c", "d").forEach { assertFalse(gate.admit(art(it), 0)) }
        assertEquals(listOf(art("b"), art("c"), art("d")), gate.screen(true))
    }

    @Test
    fun aQuietNotificationWaitsForTheScreenAndOneRemovedInTheMeantimeNeverGoes() {
        gate.screen(false)
        assertFalse(gate.admit(note("k1", silent = true), 0))
        assertFalse(gate.admit(note("k2", silent = true), 1))
        assertFalse(gate.admit(Message.NotificationRemoved("k1"), 2))
        assertFalse(gate.admit(Message.NotificationRemoved("k1"), 3))
        assertEquals(listOf(note("k2", silent = true)), gate.screen(true))
        assertTrue(gate.admit(Message.NotificationRemoved("k2"), 4))
    }

    @Test
    fun aNotificationTheWatchShowsIsStillRemovedWhenItsQuietChangeWasWaiting() {
        // It buzzed on the wrist, was changed quietly with the screen off, and was then swiped away on the phone.
        assertTrue(gate.admit(note("k1", text = "Loud"), 0))
        gate.screen(false)
        assertFalse(gate.admit(note("k1", text = "Changed", silent = true), 1))
        assertTrue(gate.admit(Message.NotificationRemoved("k1"), 2), "the old one would stay on the watch for good")
        assertEquals(emptyList(), gate.screen(true))
    }

    @Test
    fun aNewerQuietNotificationWithTheSameKeyReplacesTheOlderOne() {
        gate.screen(false)
        assertFalse(gate.admit(note("k1", text = "One", silent = true), 0))
        assertFalse(gate.admit(note("k1", text = "Two", silent = true), 1))
        assertEquals(listOf(note("k1", text = "Two", silent = true)), gate.screen(true))
    }

    @Test
    fun aLoudNotificationReplacesAQuietOneThatWaitsForTheSameKey() {
        gate.screen(false)
        assertFalse(gate.admit(note("k1", text = "Quiet", silent = true), 0))
        assertTrue(gate.admit(note("k1", text = "Loud"), 1))
        assertEquals(emptyList(), gate.screen(true))
    }

    @Test
    fun onlyTwentyQuietNotificationsWaitAndTheOldestGoFirst() {
        gate.screen(false)
        repeat(25) { assertFalse(gate.admit(note("k$it", silent = true), it.toLong())) }
        assertEquals((5 until 25).map { note("k$it", silent = true) }, gate.screen(true))
    }

    @Test
    fun aLoudNotificationAndACallGoAtOnceWithTheScreenOff() {
        gate.screen(false)
        assertTrue(gate.admit(note("k1"), 0))
        assertTrue(gate.admit(call(), 1))
        assertTrue(gate.admit(Message.FindDevice(true), 2))
        assertTrue(gate.admit(Message.Ringing(true), 3))
        assertTrue(gate.admit(Message.StepGoal(8_000), 4))
    }

    @Test
    fun whatWasHeldAndEqualsWhatTheWatchHasIsDroppedWhenTheScreenGoesOn() {
        gate.screen(true)
        assertTrue(gate.admit(batteries(80), 0))
        assertTrue(gate.admit(note("k1", silent = true), 1))
        gate.screen(false)
        assertFalse(gate.admit(batteries(80), 2))
        assertFalse(gate.admit(note("k1", silent = true), 3))
        assertEquals(emptyList(), gate.screen(true))
    }

    @Test
    fun aHeldMessageDoesNotCountAsSent() {
        gate.screen(true)
        assertTrue(gate.admit(batteries(80), 0))
        gate.screen(false)
        assertFalse(gate.admit(batteries(70), 1))
        gate.screen(true)
        // The 70 went out on the way, so the 80 the watch had is not what a later 80 is compared with.
        assertTrue(gate.admit(batteries(80), 2))
    }

    @Test
    fun resetForgetsWhatWasHeldAndTheScreenState() {
        gate.screen(false)
        assertFalse(gate.admit(batteries(80), 0))
        assertFalse(gate.admit(note("k1", silent = true), 1))
        gate.reset()
        assertTrue(gate.admit(batteries(80), 2))
        assertTrue(gate.admit(note("k2", silent = true), 3))
        assertEquals(emptyList(), gate.screen(true))
    }
}
