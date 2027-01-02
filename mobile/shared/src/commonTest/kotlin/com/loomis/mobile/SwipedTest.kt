package com.loomis.mobile

import com.loomis.mobile.ui.parts.Pull
import com.loomis.mobile.ui.parts.arms
import com.loomis.mobile.ui.parts.counts
import com.loomis.mobile.ui.parts.pulled
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class SwipedTest {
    private val task = Pull(free = 1000f, give = 0f, enough = 600f)
    private val reply = Pull(free = 84f, give = 56f, enough = 76f)
    private val nothing = Pull(free = 0f, give = 24f, enough = Float.POSITIVE_INFINITY)

    @Test
    fun theRowGoesWithTheFinger() {
        assertEquals(170f, task.pulled(170f))
        assertEquals(-640f, task.pulled(-640f), "no stop on the way")
        assertEquals(1000f, task.pulled(1200f))
        assertEquals(0f, task.pulled(0f))
    }

    @Test
    fun beyondItsWayItIsLikeRubber() {
        assertEquals(84f, reply.pulled(84f))
        val steps = listOf(100f, 200f, 400f, 4000f).map(reply::pulled)
        assertEquals(steps.sorted(), steps)
        assertTrue(steps.all { it > 84f && it < 140f })
        assertEquals(-reply.pulled(200f), reply.pulled(-200f))
        assertTrue(nothing.pulled(500f) < 24f)
    }

    @Test
    fun halfWayDoesNotCount() {
        assertFalse(task.arms(500f, before = false))
        assertTrue(task.arms(600f, before = false))
        assertTrue(task.arms(-600f, before = false))
        assertFalse(nothing.arms(nothing.pulled(900f), before = false))
        assertTrue(reply.arms(reply.pulled(90f), before = false))
    }

    @Test
    fun pullingBackTakesItBackWithoutFlutter() {
        assertTrue(task.arms(580f, before = true), "a finger that trembles at the edge")
        assertFalse(task.arms(530f, before = true))
    }

    @Test
    fun aFlickDoesNotCountAndAThrowBackTakesItBack() {
        assertFalse(counts(armed = false, side = 1f, speed = 9000f, thrown = 600f))
        assertTrue(counts(armed = true, side = 1f, speed = 0f, thrown = 600f))
        assertTrue(counts(armed = true, side = -1f, speed = -2000f, thrown = 600f))
        assertFalse(counts(armed = true, side = 1f, speed = -2000f, thrown = 600f))
        assertFalse(counts(armed = true, side = -1f, speed = 2000f, thrown = 600f))
    }
}
