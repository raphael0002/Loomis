package com.loomis.mobile

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.IntSize
import com.loomis.mobile.ui.screens.Cut
import kotlin.test.Test
import kotlin.test.assertEquals

class CutTest {
    private val wide = IntSize(800, 400)

    @Test
    fun aWholePictureGivesTheSquareInItsMiddle() {
        assertEquals(IntRect(200, 0, 600, 400), Cut(Offset(400f, 200f), 1f).rect(wide))
    }

    @Test
    fun aPictureNeverLeavesTheWindow() {
        val corner = Cut(Offset(-50f, 9000f), 2f).within(wide)
        assertEquals(IntRect(0, 200, 200, 400), corner.rect(wide))
        assertEquals(1f, Cut(Offset(400f, 200f), 0.2f).within(wide).zoom)
        val smallest = IntSize(65, 64)
        val part = Cut(Offset(65f, 64f), 4f).within(smallest).rect(smallest)
        assertEquals(IntRect(49, 48, 65, 64), part)
    }
}
