package com.loomis.mobile

import com.loomis.mobile.ui.model.Burn
import com.loomis.mobile.ui.model.PastSprint
import com.loomis.mobile.ui.model.Work
import com.loomis.mobile.ui.screens.daysLeft
import com.loomis.mobile.ui.screens.paceWords
import com.loomis.mobile.ui.screens.scopeWords
import com.loomis.mobile.ui.screens.sprintDays
import com.loomis.mobile.ui.screens.velocity
import kotlin.test.Test
import kotlin.test.assertEquals

class SprintWordsTest {
    @Test
    fun daysNameTheMonthOnce() {
        // 20794 is December 7, 2026.
        assertEquals("Dec 7 – 20", sprintDays(20794, 20807))
        assertEquals("Dec 21 – Jan 3", sprintDays(20808, 20821))
        assertEquals("Last day", daysLeft(5, 5))
        assertEquals("1 day left", daysLeft(6, 5))
        assertEquals("8 days left", daysLeft(13, 5))
        assertEquals("1 day over", daysLeft(4, 5))
        assertEquals("2 days over", daysLeft(3, 5))
    }

    @Test
    fun paceAndScopeSayWhichWay() {
        fun burn(behind: Int, first: Int = 20, now: Int = 20) = Burn(first, now, 0, behind, emptyList())
        assertEquals("On pace", paceWords(burn(0), true))
        assertEquals("4.5 pts behind", paceWords(burn(45), true))
        assertEquals("2 tasks ahead", paceWords(burn(-20), false))
        assertEquals("No change", scopeWords(burn(0)))
        assertEquals("+3 since start", scopeWords(burn(0, now = 23)))
        assertEquals("−2 since start", scopeWords(burn(0, now = 18)))
    }

    @Test
    fun velocityComparesOnlyWhatIsMeasuredAlike() {
        fun past(id: Int, points: Boolean) = PastSprint("$id", "Sprint $id", id * 14, id * 14 + 13, Work(points, 1, 0, 0, 2, 50, 2, 1))
        // Newest first, as the core sends them.
        val mixed = listOf(past(4, true), past(3, true), past(2, false), past(1, true))
        assertEquals(listOf("1", "3", "4"), velocity(mixed).map { it.id })
        assertEquals((3..10).map { "$it" }, velocity((10 downTo 1).map { past(it, false) }).map { it.id })
    }
}
