package nl.markmaaktmedia.tandem.engine

/**
 * What of a text from another device goes on the clipboard. A clip that does not fit in one binder call makes setPrimaryClip throw
 * (about 1 MB, so about half a million characters), and a computer can share more than that.
 */
internal const val CLIPBOARD_MAX_CHARS = 400_000

internal fun fitForClipboard(text: String, max: Int = CLIPBOARD_MAX_CHARS): String {
    if (text.length <= max) return text
    // A cut between the two halves of a surrogate pair would leave half a character.
    val end = if (max > 0 && text[max - 1].isHighSurrogate()) max - 1 else max
    return text.substring(0, end)
}
