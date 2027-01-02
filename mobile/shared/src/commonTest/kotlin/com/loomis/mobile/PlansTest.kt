package com.loomis.mobile

import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.TaskChange
import com.loomis.mobile.ui.model.Plan
import com.loomis.mobile.ui.model.PlansData
import com.loomis.mobile.ui.model.Reach
import com.loomis.mobile.ui.parts.doneWords
import com.loomis.mobile.ui.parts.whenWords
import com.loomis.mobile.ui.screens.PlanKind
import com.loomis.mobile.ui.screens.of
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertIs
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** 2026-12-28. */
private const val TODAY = 20_815

private const val TASK = """{"id":"t1","key":"WEB-1","title":"Fix login","project":{"id":"p","key":"WEB","name":"Website","color":"#5E6AD2"},
"state":{"id":"s","name":"Backlog","category":"Backlog"},"priority":"None","labels":[],"dueGroup":"Undated","subtasks":{"done":0,"total":0,"percent":0},
"canEdit":true,"canTrack":true,"timing":false}"""

private const val PLANS = """{"t":"Plans","today":$TODAY,"project":{"id":"p","key":"WEB","name":"Website","color":"#5E6AD2"},
"milestones":[{"id":"m1","name":"Beta ready","about":"Friends can try it","day":${TODAY - 3},"released":null,"done":6,"total":10,"reach":"Late","tasks":[$TASK]},
{"id":"m2","name":"Launch","about":"","day":null,"released":null,"done":0,"total":0,"reach":"Undated","tasks":[]}],
"releases":[{"id":"r1","name":"1.0","about":"","day":${TODAY - 1},"released":$TODAY,"done":1,"total":1,"reach":"Reached","tasks":[]}],"canPlan":true}"""

class PlansTest {
    private fun plans(): PlansData = assertIs<Event.Plans>(Event.parse(PLANS)).data

    @Test
    fun thePageIsRead() {
        val data = plans()
        assertTrue(data.canPlan)
        assertEquals(listOf("Beta ready", "Launch"), data.of(PlanKind.Milestone).map { it.name })
        assertEquals(listOf(Reach.Late, Reach.Undated), data.milestones.map { it.reach })
        assertEquals("Fix login", data.milestones.first().tasks.single().title)
        assertNull(data.milestones.last().day)
        assertEquals(TODAY, data.of(PlanKind.Release).single().released)
    }

    @Test
    fun aPlanSaysWhenItIsAndHowFar() {
        val data = plans()
        assertEquals(listOf("Dec 25, 3 days late", "No date"), data.milestones.map { it.whenWords(TODAY) })
        assertEquals("Released Dec 28", data.releases.single().whenWords(TODAY))
        assertEquals(listOf("6 of 10 tasks done", "No tasks yet"), data.milestones.map { it.doneWords() })
        assertEquals("1 of 1 task done", data.releases.single().doneWords())
        fun words(day: Int, reach: Reach) = Plan("m", "Beta", "", day, null, 0, 0, reach, emptyList()).whenWords(TODAY)
        assertEquals("Jan 5, in 8 days", words(TODAY + 8, Reach.Upcoming))
        assertEquals("Dec 29, in 1 day", words(TODAY + 1, Reach.Upcoming))
        assertEquals("Dec 28, today", words(TODAY, Reach.Upcoming))
        assertEquals("Dec 25", words(TODAY - 3, Reach.Reached))
    }

    @Test
    fun callsAreWrittenAsTheCoreReadsThem() {
        fun written(call: Call) = LoomisJson.encodeToString(Call.serializer(), call)
        assertEquals("""{"t":"MakePlan","project":"p","release":true,"name":"1.2","about":"","day":5}""", written(Call.MakePlan("p", true, "1.2", "", 5)))
        assertEquals("""{"t":"EditPlan","id":"m","name":"Beta","about":"x"}""", written(Call.EditPlan("m", "Beta", "x", null)))
        assertEquals("""{"t":"Ship","id":"a","rest":"b"}""", written(Call.Ship("a", "b")))
        assertEquals("""{"t":"Ship","id":"a"}""", written(Call.Ship("a", null)))
        assertEquals("""{"t":"EditTask","id":"t","change":{"t":"Release","value":"r"}}""", written(Call.EditTask("t", TaskChange.Release("r"))))
        assertEquals("""{"t":"EditTask","id":"t","change":{"t":"Milestone"}}""", written(Call.EditTask("t", TaskChange.Milestone(null))))
        assertEquals("""{"t":"Plans","id":"p"}""", LoomisJson.encodeToString(Screen.serializer(), Screen.Plans("p")))
    }
}
