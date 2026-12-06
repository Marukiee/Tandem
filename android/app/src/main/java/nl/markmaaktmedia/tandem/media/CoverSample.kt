package nl.markmaaktmedia.tandem.media

/** The core already limits a cover to this many bytes; the app checks again because it decodes what any device in the circle sends. */
internal const val COVER_MAX_BYTES = 512 * 1024

/** Neither side of a decoded cover is above this: a few hundred KB of PNG can be tens of thousands of pixels wide. */
internal const val COVER_MAX_SIDE = 1024

internal fun coverBytesOk(size: Int): Boolean = size in 1..COVER_MAX_BYTES

/** The `inSampleSize` that brings both sides to [max] or less (a power of two, as the decoder wants), or 0 for a size that cannot be. */
internal fun coverSample(width: Int, height: Int, max: Int = COVER_MAX_SIDE): Int {
    if (width <= 0 || height <= 0) return 0
    var sample = 1
    while (width / sample > max || height / sample > max) sample *= 2
    return sample
}
