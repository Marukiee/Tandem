package nl.markmaaktmedia.tandem.calls

/**
 * A number that came from another device is only dialled when it is a number: a `*` or `#` makes it a code for the network (call
 * forwarding, barring, USSD), which would change the phone line from a device nobody is looking at.
 */
internal fun mayDialFromAfar(number: String): Boolean = number.none { it == '*' || it == '#' } && number.any(Char::isDigit)

/**
 * The ringer volume from before a call was silenced from a computer, so it can come back. It only comes back while the volume is still
 * what silencing made it: a person who turned it up or down in between has the last word.
 */
internal class SilencedRinger {
    private var before = -1
    private var silencedTo = -1

    /** A second press keeps the volume from before the first: by then the ringer already reads as silenced. */
    @Synchronized
    fun silenced(before: Int, now: Int) {
        if (this.before >= 0 || before == now) return
        this.before = before
        silencedTo = now
    }

    /** The volume to put back, or null when there is none or the person changed it. What was remembered is forgotten either way. */
    @Synchronized
    fun restore(current: Int): Int? {
        val back = before.takeIf { it >= 0 && current == silencedTo }
        before = -1
        silencedTo = -1
        return back
    }
}
