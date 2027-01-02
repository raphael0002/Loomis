package com.loomis.mobile

import com.loomis.mobile.ui.screens.Place
import com.loomis.mobile.ui.screens.Tab
import com.loomis.mobile.ui.screens.TaskView
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

class PlaceTest {
    @Test
    fun aPlaceComesBackAsItWasKept() {
        val place = Place(Tab.Tasks, TaskView.List, "p", mine = false, own = TaskView.Board)
        val kept = with(Place.Saver) { androidx.compose.runtime.saveable.SaverScope { true }.save(place) }
        val back = assertNotNull(Place.Saver.restore(assertNotNull(kept)))
        assertEquals(listOf(Tab.Tasks, TaskView.List, "p", false, TaskView.Board), listOf(back.tab, back.view, back.project, back.mine, back.own))
    }

    /** The app was updated while the phone still kept where it was. */
    @Test
    fun aPlaceKeptByAnEarlierVersionIsRead() {
        val old = assertNotNull(Place.Saver.restore(listOf("Tasks", "Timeline", "p", "false")))
        assertEquals(TaskView.Board, old.view)
        assertTrue(old.mine)
        assertEquals(TaskView.List, old.own)
        assertEquals(TaskView.Board, assertNotNull(Place.Saver.restore(listOf("Today", "Mine", "", "false"))).view)
    }

    /** Today is called Home now, and what was Reports is one of the pages under More. */
    @Test
    fun aTabWithAnotherNameNowIsFound() {
        fun tab(name: String) = assertNotNull(Place.Saver.restore(listOf(name, "Board", "", "false", "true", "List"))).tab
        assertEquals(listOf(Tab.Home, Tab.More, Tab.Home), listOf(tab("Today"), tab("Reports"), tab("Gone")))
    }
}
