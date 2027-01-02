package com.loomis.mobile

import androidx.compose.ui.geometry.Offset
import com.loomis.mobile.ui.parts.landing
import com.loomis.mobile.ui.parts.sideways
import kotlin.test.Test
import kotlin.test.assertEquals

class ShelfTest {
    @Test
    fun theFirstMovementDecides() {
        val ways = listOf(Offset(20f, 3f), Offset(-20f, 12f), Offset(3f, 20f), Offset(-15f, -20f), Offset(18f, 18f), Offset(0f, -9f))
        assertEquals(listOf(true, true, false, false, false, false), ways.map(::sideways))
    }

    @Test
    fun aSwipeLandsOnACard() {
        assertEquals(300f, landing(40f, 900f, 300f, 1_000f), "flung on")
        assertEquals(300f, landing(560f, -900f, 300f, 1_000f), "flung back")
        assertEquals(0f, landing(140f, 0f, 300f, 1_000f), "put down near the first")
        assertEquals(1_000f, landing(950f, 900f, 300f, 1_000f), "never past the end")
    }

    /** Columns of a board: a folded one is narrow. */
    @Test
    fun cardsOfDifferentWidthsAreLandedOnToo() {
        val stops = listOf(0f, 60f, 360f, 660f)
        assertEquals(60f, landing(10f, 900f, stops, 700f), "flung on")
        assertEquals(360f, landing(400f, -900f, stops, 700f), "flung back")
        assertEquals(360f, landing(300f, 0f, stops, 700f), "put down")
        assertEquals(500f, landing(480f, 900f, stops, 500f), "never past the end")
        assertEquals(20f, landing(20f, 0f, emptyList(), 500f), "with nothing to land on")
    }
}
