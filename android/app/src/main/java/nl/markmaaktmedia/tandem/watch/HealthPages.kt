package nl.markmaaktmedia.tandem.watch

/** A broken provider that always names a next page must not keep the import going for ever. */
internal const val MAX_HEALTH_PAGES = 200

/**
 * Reads page after page until there is no token for a next one. [read] gets null for the first page and returns the records of the
 * page with the token of the next, or null when it was the last.
 */
internal suspend fun <T> readAllPages(read: suspend (Long?) -> Pair<List<T>, Long?>): List<T> {
    val all = mutableListOf<T>()
    var token: Long? = null
    repeat(MAX_HEALTH_PAGES) {
        val (records, next) = read(token)
        all += records
        token = next ?: return all
    }
    return all
}
