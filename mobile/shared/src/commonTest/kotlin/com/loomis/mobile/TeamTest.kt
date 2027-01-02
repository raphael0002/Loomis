package com.loomis.mobile

import com.loomis.mobile.ui.parts.firstDay
import com.loomis.mobile.ui.model.Level
import com.loomis.mobile.ui.model.Permission
import com.loomis.mobile.ui.parts.DAY_MS
import com.loomis.mobile.ui.screens.runsOut
import com.loomis.mobile.ui.screens.words
import kotlin.test.Test
import kotlin.test.assertEquals

class TeamTest {
    @Test
    fun anInvitationSaysWhenItRunsOut() {
        val now = 20_000 * DAY_MS
        assertEquals("Expired", runsOut(now, now))
        assertEquals("Expired", runsOut(now - 3 * DAY_MS, now))
        assertEquals("Expires today", runsOut(now + 1, now))
        assertEquals("Expires in 1 day", runsOut(now + DAY_MS, now))
        assertEquals("Expires in 6 days", runsOut(now + 7 * DAY_MS - 1, now))
    }

    @Test
    fun levelsAreSaidAsThePermissionMeansThem() {
        assertEquals("In all projects", Level.All.words(Permission.EditTasks))
        assertEquals("Everyone", Level.All.words(Permission.SeeTime))
        assertEquals("Yes", Level.All.words(Permission.CallPeople))
        assertEquals("Theirs", Level.Team.words(Permission.SeeProjects))
    }

    @Test
    fun a_first_day_that_passed_is_not_late() {
        assertEquals("Jan 5, in 4 days", firstDay(20458, 20454))
        assertEquals("Jan 1, today", firstDay(20454, 20454))
        assertEquals("Jan 1", firstDay(20454, 20458))
    }
}
