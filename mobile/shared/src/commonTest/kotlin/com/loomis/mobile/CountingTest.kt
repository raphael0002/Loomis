package com.loomis.mobile

import com.loomis.mobile.ui.parts.counting
import com.loomis.mobile.ui.parts.figuresOf
import kotlin.test.Test
import kotlin.test.assertEquals

class CountingTest {
    @Test
    fun figuresCountAndWordsStay() {
        assertEquals("15h 8m", counting(emptyList(), "30h 15m", 0.5f))
        assertEquals("30h 15m", counting(emptyList(), "30h 15m", 1f))
        assertEquals("No tasks", counting(emptyList(), "No tasks", 0.2f))
    }

    @Test
    fun aChangedNumberStartsWhereItWas() {
        assertEquals("25%", counting(figuresOf("20%"), "30%", 0.5f))
    }

    /** The second part of 1,005 keeps its noughts. */
    @Test
    fun noughtsStay() = assertEquals("1,003", counting(listOf(1, 0), "1,005", 0.6f))

    /** More signs than a number has. */
    @Test
    fun aLongNameIsLeftAlone() = assertEquals("99999999999999999999", counting(emptyList(), "99999999999999999999", 0.5f))
}
