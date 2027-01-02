package com.loomis.mobile

import com.loomis.mobile.ui.parts.placeOf
import com.loomis.mobile.ui.parts.resampled
import kotlin.test.Test
import kotlin.test.assertEquals

class ChartsTest {
    @Test
    fun aChartBendsIntoOneWithMorePlaces() {
        assertEquals(listOf<Float?>(0f, 1f, 2f, 3f, 4f), resampled(listOf(0f, 2f, 4f), 5))
        assertEquals(listOf<Float?>(0f, 4f), resampled(listOf(0f, 2f, 4f), 2))
        assertEquals(listOf<Float?>(4f), resampled(listOf(0f, 2f, 4f), 1), "the latest stays")
    }

    @Test
    fun whatIsNotKnownBendsNowhere() {
        assertEquals(listOf<Float?>(1f, 1f, null), resampled(listOf(1f, null, null), 3).mapIndexed { i, it -> if (i == 1) it ?: 1f else it })
        assertEquals(emptyList<Float?>(), resampled(emptyList(), 4))
    }

    @Test
    fun aChartWithOtherWeeksOpensAtItsStart() {
        val eight = (0..7).map { it * 7 }
        val four = eight.takeLast(4)
        assertEquals(1, placeOf(eight[5], four, 3), "the same week, where it stands now")
        assertEquals(3, placeOf(eight[1], four, 3), "a week that is no longer there")
        assertEquals(3, placeOf(null, four, 3))
    }
}
