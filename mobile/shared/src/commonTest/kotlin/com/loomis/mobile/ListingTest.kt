package com.loomis.mobile

import com.loomis.mobile.core.Call
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.TaskChange
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.GroupBy
import com.loomis.mobile.ui.model.ListGroup
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.Showing
import com.loomis.mobile.ui.model.TasksTo
import com.loomis.mobile.ui.screens.on
import com.loomis.mobile.ui.screens.shown
import com.loomis.mobile.ui.screens.unsaved
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class ListingTest {
    @Test
    fun milestonesOfOneNameAreGroupsApart() {
        val groups = listOf(ListGroup("Beta", plan = "m1", tasks = emptyList()), ListGroup("Beta", plan = "m2", tasks = emptyList()), ListGroup("No milestone", tasks = emptyList()))
        assertEquals(3, groups.map { it.key }.toSet().size)
    }

    @Test
    fun aBarIsNeverWiderThanItsTimeline() {
        assertEquals(5, shown(12, 16, 10..40))
        assertEquals(31, shown(-700_000, 2_900_000, 10..40), "a mistyped year")
        assertEquals(1, shown(20, 19, 10..40), "a day at least")
        assertEquals(1, shown(90, 95, 10..40))
    }

    @Test
    fun everyChoiceOfAFilterCounts() {
        assertEquals(0, Showing(group = GroupBy.None).on)
        assertEquals(4, Showing(assignees = listOf(null, "a"), priorities = listOf(Priority.Low), archived = true).on)
    }

    @Test
    fun aViewSaysWhatItDoesNotKeep() {
        assertNull(Showing(states = listOf("a"), milestones = listOf(null), releases = listOf("b"), group = GroupBy.Priority).unsaved())
        assertEquals("Not kept in a view: labels.", Showing(labels = listOf("a")).unsaved())
        assertEquals(
            "Not kept in a view: due dates, sprints, grouping by milestone.",
            Showing(due = listOf(DueGroup.Overdue), sprints = listOf(null), group = GroupBy.Milestone).unsaved(),
        )
    }

    /** The other side reads "nobody" from a null in the list, and "nothing chosen" from an empty one. */
    @Test
    fun nobodyGoesOutAsNull() {
        val sent = LoomisJson.encodeToString(Call.serializer(), Call.ShowAs("p", Showing(assignees = listOf(null))))
        assertEquals(true, "\"assignees\":[null]" in sent, sent)
        val change = LoomisJson.encodeToString(Call.serializer(), Call.EditTasks(listOf("t"), TaskChange.Sprint(null)))
        assertEquals("""{"t":"EditTasks","ids":["t"],"change":{"t":"Sprint"}}""", change)
        assertEquals("""{"t":"MoveTasks","ids":["t"],"to":{"t":"Done"}}""", LoomisJson.encodeToString(Call.serializer(), Call.MoveTasks(listOf("t"), TasksTo.Done)))
    }
}
