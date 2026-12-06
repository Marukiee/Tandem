package nl.markmaaktmedia.tandem.airplay

/**
 * What plays here, as the calls of the core tell it. The calls come from threads of the core and may arrive in any order or for a
 * session that is gone, so every one of them says whether it meant something. Not thread safe: the player holds its lock around it.
 */
class AirPlaySessionState {
    data class Playing(val session: ULong, val sender: String, val title: String = "", val artist: String = "")

    var current: Playing? = null
        private set

    /** A title that came before its session started, which is kept for that session only. */
    private var early: Playing? = null

    /** A device began to play. It replaces what played before. */
    fun started(session: ULong, sender: String): Playing {
        val before = early?.takeIf { it.session == session }
        early = null
        return Playing(session, sender, before?.title.orEmpty(), before?.artist.orEmpty()).also { current = it }
    }

    /** The new state, or null when the session is not the one that plays. */
    fun track(session: ULong, title: String, artist: String): Playing? {
        val now = current
        if (now == null || now.session != session) {
            early = Playing(session, "", title, artist)
            return null
        }
        return now.copy(title = title, artist = artist).also { current = it }
    }

    fun isCurrent(session: ULong) = current?.session == session

    /** Whether a pause or jump is about the session that plays. */
    fun flushed(session: ULong) = isCurrent(session)

    /** Whether it was the session that plays, and so is over now. */
    fun ended(session: ULong): Boolean {
        if (early?.session == session) early = null
        if (!isCurrent(session)) return false
        current = null
        return true
    }

    fun clear() {
        current = null
        early = null
    }

    companion object {
        /** The text under the title of the notification and of the row: what is known of the track, or nothing. */
        fun trackLine(title: String, artist: String): String = listOf(title.trim(), artist.trim()).filter { it.isNotEmpty() }.joinToString(", ")
    }
}
