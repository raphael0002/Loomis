package com.loomis.mobile

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntSize
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Seat
import com.loomis.mobile.ui.model.Show
import com.loomis.mobile.ui.model.Shows
import com.loomis.mobile.ui.parts.Prefs
import com.loomis.mobile.ui.parts.Reel
import com.loomis.mobile.ui.screens.lead
import com.loomis.mobile.ui.screens.offered
import com.loomis.mobile.ui.screens.within
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class FilmsTest {
    private val ben = Reel("ben", Show.Camera)
    private val cleo = Reel("cleo", Show.Camera)

    @Test
    fun theSmallCardShowsAScreenThenWhoTalks() {
        val screen = Reel("cleo", Show.Screen)
        assertEquals(screen, lead(setOf(ben, cleo, screen), "me", mapOf("ben" to 3), ben))
        assertEquals(cleo, lead(setOf(ben, cleo), "me", mapOf("ben" to 1, "cleo" to 2), ben))
        assertEquals(cleo, lead(setOf(ben, cleo), "me", emptyMap(), cleo), "it stays with whom it showed")
        assertEquals(ben, lead(setOf(ben), "me", emptyMap(), cleo))
        assertNull(lead(setOf(Reel("me", Show.Camera)), "me", emptyMap(), null), "nobody needs to watch themselves")
    }

    @Test
    fun onlyAScreenThatIsNotWatchedIsOffered() {
        val seat = { id: String, me: Boolean -> Seat(Person(id, id, slot = 0), me = me, shows = Shows(screen = true)) }
        val seats = listOf(seat("me", true), seat("ben", false), seat("cleo", false))
        assertEquals("ben", offered(seats, emptySet())?.person?.id)
        assertEquals("cleo", offered(seats, setOf("ben"))?.person?.id)
        assertNull(offered(seats, setOf("ben", "cleo")), "nobody watches their own")
    }

    @Test
    fun theCameraSkipsTheQuestionOnlyForWhoWishedIt() {
        val kept = mutableMapOf<String, String>()
        Prefs(kept::get, kept::set).turnCameraOn("ben", atOnce = true)
        val later = Prefs(kept::get, kept::set)
        assertTrue(later.turnsCameraOn("ben"))
        assertFalse(later.turnsCameraOn("cleo"))
        later.turnCameraOn("ben", atOnce = false)
        assertFalse(Prefs(kept::get, kept::set).turnsCameraOn("ben"))
    }

    @Test
    fun aPictureStaysAtItsEdges() {
        val size = IntSize(1000, 2000)
        assertEquals(0f, within(Offset(50f, -50f), 1f, size).getDistance())
        assertEquals(Offset(500f, -1000f), within(Offset(900f, -4000f), 2f, size))
    }
}
