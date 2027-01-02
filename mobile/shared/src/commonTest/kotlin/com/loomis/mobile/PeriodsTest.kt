package com.loomis.mobile

import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.ui.model.CountBy
import com.loomis.mobile.ui.model.Every
import com.loomis.mobile.ui.model.Period
import com.loomis.mobile.ui.model.Showing
import com.loomis.mobile.ui.parts.before
import com.loomis.mobile.ui.parts.days
import com.loomis.mobile.ui.parts.near
import com.loomis.mobile.ui.parts.next
import com.loomis.mobile.ui.parts.periodOf
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** Wednesday, December 30, 2026. */
private const val TODAY = 20_817

class PeriodsTest {
    @Test
    fun aWeekStartsOnItsMonday() {
        val week = periodOf(Every.Week, TODAY)
        assertEquals(Period(Every.Week, TODAY - 2), week)
        assertEquals("This week", week.near(TODAY))
        assertEquals("Next week", week.next().near(TODAY))
        assertEquals("Last week", week.before().near(TODAY))
        assertNull(week.next().next().near(TODAY))
        assertEquals("Dec 28 – Jan 3", week.days(TODAY))
    }

    @Test
    fun monthsFollowEachOtherWhateverTheirLength() {
        val month = periodOf(Every.Month, TODAY)
        assertEquals("December 2026", month.days(TODAY))
        assertEquals("January 2027", month.next().days(TODAY))
        var at = month
        repeat(24) { at = at.next() }
        assertEquals("December 2028", at.days(TODAY))
        repeat(24) { at = at.before() }
        assertEquals(month, at)
    }

    @Test
    fun theChosenDatesAreSentAsTheOtherSideReadsThem() {
        val sent = LoomisJson.encodeToString(Showing.serializer(), Showing(period = Period(Every.Week, TODAY - 2), countBy = CountBy.Plan))
        assertTrue("\"period\":{\"every\":\"Week\",\"first\":${TODAY - 2}}" in sent, sent)
        assertTrue("\"countBy\":\"Plan\"" in sent, sent)
    }
}
