package com.loomis.mobile

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.luminance
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.screens.projectColors
import com.loomis.mobile.ui.theme.BadgeRed
import com.loomis.mobile.ui.theme.DarkColors
import com.loomis.mobile.ui.theme.LightColors
import com.loomis.mobile.ui.theme.RaisedColors
import com.loomis.mobile.ui.theme.SwipeAmber
import com.loomis.mobile.ui.theme.SwipeGreen
import kotlin.test.Test
import kotlin.test.assertEquals

class ContrastTest {
    private fun ratio(text: Color, ground: Color): Float {
        val (low, high) = listOf(text.luminance(), ground.luminance()).sorted()
        return (high + 0.05f) / (low + 0.05f)
    }

    @Test
    fun textIsReadableEverywhere() {
        val weak = listOf(LightColors, LightColors.copy(ground = LightColors.card), DarkColors, RaisedColors).flatMap { colors ->
            val name = if (colors.dark) "dark" else "light"
            val grounds = mapOf("page" to colors.ground, "card" to colors.card, "soft" to colors.soft, "track" to colors.track)
            val pairs = buildMap {
                grounds.forEach { (ground, fill) ->
                    put("text on $ground", colors.text to fill)
                    put("second text on $ground", colors.text2 to fill)
                    put("quiet text on $ground", colors.quiet to fill)
                }
                put("text on a chosen segment", colors.text to colors.chosen)
                put("main button", colors.onMain to colors.main)
                listOf("page" to colors.ground, "card" to colors.card, "soft" to colors.soft).forEach { (ground, fill) -> put("text action on $ground", colors.link to fill) }
                // An urgent row stands on a tint.
                colors.urgent.fill.compositeOver(colors.card).let { tint ->
                    mapOf("text" to colors.text, "quiet" to colors.quiet, "late" to colors.bad.text, "today" to colors.warn.text, "urgent" to colors.urgent.text).forEach { (what, ink) -> put("$what on urgent", ink to tint) }
                }
                put("unread count", colors.ground to colors.accent)
                put("own message", Color.White to colors.ownBubble)
                put("badge", Color.White to BadgeRed)
                put("swipe to finish", Color.White to SwipeGreen)
                put("swipe to move", Color.White to SwipeAmber)
                listOf("neutral" to colors.neutral, "info" to colors.info, "ok" to colors.ok, "warn" to colors.warn, "bad" to colors.bad, "urgent" to colors.urgent, "high" to colors.high, "medium" to colors.medium, "low" to colors.low).forEach { (tone, it) ->
                    listOf("page" to colors.ground, "card" to colors.card).forEach { (ground, fill) -> put("$tone on $ground", it.text to it.fill.compositeOver(fill)) }
                    put("$tone word", it.text to colors.ground)
                }
                colors.avatars.forEachIndexed { i, (ground, text) -> put("avatar $i", text to ground) }
                projectColors.forEach { (hex, color) -> put("timer in $color", Color.White to colors.deep(hex)) }
                listOf("#FFFF00", "#AABBCC", "#EF4444").forEach { put("timer in $it", Color.White to colors.deep(it)) }
            }
            pairs.mapNotNull { (what, pair) -> ratio(pair.first, pair.second).takeIf { it < 4.5f }?.let { "$name $what: $it" } }
        }
        assertEquals(emptyList(), weak)
    }

    @Test
    fun theSignOfEveryPriorityShows() {
        val weak = listOf(LightColors, DarkColors, RaisedColors).flatMap { colors ->
            Priority.entries.filter { ratio(colors.priority(it).mark, colors.card) < 2.9f }.map { "$it, dark: ${colors.dark}" }
        }
        assertEquals(emptyList(), weak)
    }

    @Test
    fun theSignOfEveryStatusShows() {
        val weak = listOf(LightColors, DarkColors).flatMap { colors ->
            Presence.entries.filter { presence -> listOf(colors.ground, colors.card).any { ratio(colors.presence(presence), it) < 3f } }.map { "$it, dark: ${colors.dark}" }
        }
        assertEquals(emptyList(), weak)
    }
}
