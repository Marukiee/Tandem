package nl.markmaaktmedia.tandem

import kotlinx.coroutines.runBlocking
import nl.markmaaktmedia.tandem.watch.readAllPages
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HealthPagesTest {
    @Test
    fun threePagesComeBackAsOneList() = runBlocking {
        val pages = mapOf<Long?, Pair<List<Int>, Long?>>(
            null to (listOf(1, 2) to 7L),
            7L to (listOf(3, 4) to 8L),
            8L to (listOf(5) to null),
        )
        val asked = mutableListOf<Long?>()
        val all = readAllPages<Int> { token -> asked += token; pages.getValue(token) }
        assertEquals(listOf(1, 2, 3, 4, 5), all)
        assertEquals(listOf<Long?>(null, 7L, 8L), asked)
    }

    @Test
    fun oneEmptyPageIsAnEmptyList() = runBlocking {
        assertEquals(emptyList<Int>(), readAllPages<Int> { listOf<Int>() to null })
    }

    @Test
    fun aProviderThatNeverEndsStopsAtTwoHundredPages() = runBlocking {
        var calls = 0
        val all = readAllPages<Int> { token -> calls++; listOf(1) to ((token ?: 0L) + 1) }
        assertEquals(200, calls)
        assertEquals(200, all.size)
    }

    @Test
    fun theFirstPageAsksWithoutAToken() = runBlocking {
        var first: Long? = 99L
        readAllPages<Int> { token -> first = token; listOf<Int>() to null }
        assertNull(first)
    }
}
