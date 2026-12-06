package nl.markmaaktmedia.tandem.watch.protocol

/**
 * What the phone passes on of what a watch asks for. The watch app only ever asks for a little, and whoever speaks on its link
 * (a watch that was taken, a key that leaked) gets no more than that: a mouse and two arrow keys, never a whole keyboard.
 */
object WatchInputRules {
    /** Arrow left and right, as the key codes Tandem's input uses: the watch turns the pages of a presentation with them. */
    const val KEY_LEFT = 123
    const val KEY_RIGHT = 124

    /** More presses in one message than this is no double or triple click any more. */
    const val MAX_CLICKS = 3

    /** Whether a key from the watch goes on to the computer: one of the keys the watch has, without a modifier. */
    fun key(code: Int, mods: Int): Boolean = mods == 0 && (code == KEY_LEFT || code == KEY_RIGHT)

    fun clicks(count: Int): Int = count.coerceIn(1, MAX_CLICKS)

    /** An answer, a hang-up or a mute belongs to the call it was pressed for, not to the one that came after it. */
    fun forThisCall(actionId: String, currentId: String?): Boolean = currentId != null && actionId == currentId
}
