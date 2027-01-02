package com.loomis.mobile

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.ui.text.TextRange
import com.loomis.mobile.ui.parts.mark
import com.loomis.mobile.ui.screens.dueDays
import kotlin.test.Test
import kotlin.test.assertEquals

class WriteTest {
    private fun marked(text: String, from: Int, to: Int, vararg signs: String): Pair<String, TextRange> {
        val words = TextFieldState(text, TextRange(from, to))
        signs.forEach(words::mark)
        return words.text.toString() to words.selection
    }

    @Test
    fun a_mark_goes_around_what_is_chosen_and_the_words_stay_chosen() {
        assertEquals("say **hello**" to TextRange(6, 11), marked("say hello", 4, 9, "**"))
        assertEquals("say hello" to TextRange(4, 9), marked("say hello", 4, 9, "**", "**"))
    }

    @Test
    fun with_nothing_chosen_the_cursor_waits_between_the_marks() {
        assertEquals("say ||||" to TextRange(6, 6), marked("say ", 4, 4, "||"))
    }

    @Test
    fun slanting_bold_words_keeps_them_bold() {
        assertEquals("***hello***" to TextRange(3, 8), marked("hello", 0, 5, "**", "*"))
        assertEquals("**hello**" to TextRange(2, 7), marked("hello", 0, 5, "**", "*", "*"))
        assertEquals("*hello*" to TextRange(1, 6), marked("hello", 0, 5, "**", "*", "**"))
    }

    @Test
    fun aNewTaskOffersTheDaysNearby() {
        // 2027-01-02 is a Saturday.
        assertEquals(listOf(null to "No date", 20820 to "Today", 20821 to "Tomorrow", 20822 to "Monday", 20827 to "In a week"), dueDays(20820))
        // On a Sunday Monday is tomorrow, on a Monday it is a week away: no day stands there twice.
        assertEquals(listOf(null, 20821, 20822, 20828), dueDays(20821).map { it.first })
        assertEquals(listOf("No date", "Today", "Tomorrow", "Monday"), dueDays(20822).map { it.second })
    }
}
