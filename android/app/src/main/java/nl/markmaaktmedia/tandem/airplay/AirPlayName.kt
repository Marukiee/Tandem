package nl.markmaaktmedia.tandem.airplay

/** The name senders see for this phone as an AirPlay speaker. */
object AirPlayName {
    const val MAX_LENGTH = 60
    private const val LAST_RESORT = "Tandem"

    /** Trimmed, without control characters (a pasted line break would end up in the list of speakers), at most [MAX_LENGTH]. */
    fun clean(raw: String): String {
        val trimmed = raw.filterNot { it.isISOControl() }.trim()
        var cut = trimmed.take(MAX_LENGTH)
        // Cutting in the middle of an emoji leaves half of it.
        if (cut.length < trimmed.length && cut.isNotEmpty() && cut.last().isHighSurrogate()) cut = cut.dropLast(1)
        return cut.trim()
    }

    /** What the person typed, or the name this phone has in Tandem when that is empty. */
    fun effective(custom: String, phoneName: String): String =
        clean(custom).ifEmpty { clean(phoneName) }.ifEmpty { LAST_RESORT }

    /** What is stored for a typed name: nothing when it is the name of the phone anyway, so it follows when the phone is renamed. */
    fun toStore(typed: String, phoneName: String): String {
        val cleaned = clean(typed)
        return if (cleaned == clean(phoneName)) "" else cleaned
    }
}
