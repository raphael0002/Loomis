package com.loomis.mobile

import com.loomis.mobile.ui.model.Bar
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.LinkRule
import com.loomis.mobile.ui.model.PlanLink
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.Progress
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.State
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.screens.TiePart
import com.loomis.mobile.ui.screens.months
import com.loomis.mobile.ui.screens.ties
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** What the rows of the timeline draw. */
class TimelineTest {
    private val web = ProjectRef("web", "WEB", "Website", "#6366F1")

    private fun bar(id: String, start: Int, end: Int) = Bar(
        Task(
            id = id, key = id, title = id, project = web, state = State("todo", "Todo", StatusCategory.Todo), priority = Priority.None, labels = emptyList(),
            dueGroup = DueGroup.Undated, subtasks = Progress(), canEdit = true, canTrack = true, timing = false,
        ),
        start, end, 0,
    )

    private val bars = listOf(bar("a", 10, 12), bar("b", 11, 14), bar("c", 20, 22))

    private fun tied(before: String, after: String, rule: LinkRule = LinkRule.FinishStart) =
        ties(bars, listOf(PlanLink(before, after, rule, 0))).toList().sortedBy { it.first }.map { (row, some) -> row to some.single() }

    @Test
    fun aLinkLeavesOneRowPassesOthersAndArrives() {
        val down = tied("a", "c")
        assertEquals(listOf(0 to TiePart.Leaves, 1 to TiePart.Passes, 2 to TiePart.Arrives), down.map { it.first to it.second.part })
        assertTrue(down.all { it.second.down && it.second.from == 13 && it.second.to == 20 })
        val up = tied("c", "a")
        assertEquals(listOf(0 to TiePart.Arrives, 1 to TiePart.Passes, 2 to TiePart.Leaves), up.map { it.first to it.second.part })
        assertTrue(up.none { it.second.down })
    }

    @Test
    fun aLinkHoldsTheEndsItsRuleNames() {
        fun ends(rule: LinkRule) = tied("a", "c", rule).first().second.let { it.from to it.to }
        assertEquals(10 to 20, ends(LinkRule.StartStart))
        assertEquals(13 to 23, ends(LinkRule.FinishFinish))
    }

    @Test
    fun aLinkToWhatHasNoBarIsNotDrawn() = assertTrue(ties(bars, listOf(PlanLink("a", "milestone", LinkRule.FinishStart, 0))).isEmpty())

    @Test
    fun monthsStartAtTheEdgeAndAtEachFirst() {
        // 20794 is December 7, 2026.
        assertEquals(listOf(20794 to 20818, 20819 to 20849, 20850 to 20855), months(20794..20855))
    }
}
