package com.loomis.mobile

import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEvent
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerId
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.platform.ViewConfiguration
import androidx.compose.ui.unit.IntSize
import com.loomis.mobile.ui.parts.awaitSideways
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** A finger, given to the code as Compose does it: every event comes in three passes, the same changes in each. */
private class Finger(points: List<Offset>) : AwaitPointerEventScope {
    val down = PointerInputChange(PointerId(1), 0, points[0], true, 0, points[0], false, false)
    private val events = points.indices.drop(1).map { i -> at(i * 16L, points[i], points[i - 1], true) } +
        at(points.size * 16L, points.last(), points.last(), false)
    private var next = 0

    private fun at(time: Long, to: Offset, from: Offset, pressed: Boolean) =
        PointerEvent(listOf(PointerInputChange(PointerId(1), time, to, pressed, time - 16, from, true, false)))

    override suspend fun awaitPointerEvent(pass: PointerEventPass): PointerEvent {
        while (next % 3 != pass.ordinal) next++
        currentEvent = events[next / 3]
        next++
        return currentEvent
    }

    override var currentEvent = events[0]
        private set
    override val size = IntSize(1000, 200)
    override val extendedTouchPadding = Size.Zero
    override val density = 1f
    override val fontScale = 1f
    override val viewConfiguration = object : ViewConfiguration {
        override val longPressTimeoutMillis = 400L
        override val doubleTapTimeoutMillis = 300L
        override val doubleTapMinTimeMillis = 40L
        override val touchSlop = 16f
    }
}

private fun <T> Finger.run(block: suspend Finger.() -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(this, Continuation(EmptyCoroutineContext) { result = it })
    return checkNotNull(result) { "still waits" }.getOrThrow()
}

class SidewaysTest {
    @Test
    fun theRowStaysWithTheFingerToTheEnd() {
        val finger = Finger((0..20).map { Offset(100f + it * 20f, 50f) })
        var travel = 0f
        val whole = finger.run {
            assertTrue(awaitSideways(down, VelocityTracker()))
            horizontalDrag(down.id) { change ->
                travel += change.positionChange().x
                change.consume()
            }
        }
        assertTrue(whole, "the drag was taken away on its way")
        assertEquals(380f, travel, "all but the step that told the direction")
    }

    @Test
    fun aFingerThatScrollsIsLetGo() {
        val finger = Finger((0..5).map { Offset(100f, 50f + it * 20f) })
        assertFalse(finger.run { awaitSideways(down, VelocityTracker()) })
    }
}
