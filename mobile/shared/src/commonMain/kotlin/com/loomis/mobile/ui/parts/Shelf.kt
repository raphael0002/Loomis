package com.loomis.mobile.ui.parts

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.scrollBy
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.moving
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.round
import kotlin.math.roundToInt
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * Cards side by side. Each swipe lands one of them at the edge; [step] is a card and the gap after
 * it, or [stops] says where the cards begin when they are not equally wide. The first movement of a finger
 * decides: only one that goes mostly sideways moves the shelf.
 */
@Composable
internal fun Shelf(
    step: Dp,
    modifier: Modifier = Modifier,
    scroll: ScrollState = rememberScrollState(),
    padding: PaddingValues = PaddingValues(horizontal = 16.dp),
    gap: Dp = 10.dp,
    enabled: Boolean = true,
    stops: (() -> List<Float>)? = null,
    content: @Composable RowScope.() -> Unit,
) = Row(
    modifier.slides(scroll, step, enabled, stops).horizontalScroll(scroll, enabled = false).padding(padding),
    Arrangement.spacedBy(gap),
    Alignment.Top,
    content,
)

/** Whether a finger that has moved [by] means to go sideways. One that cannot tell goes up or down. */
internal fun sideways(by: Offset): Boolean = abs(by.x) > abs(by.y)

/** Where a shelf at [at] of [most] comes to rest: at the next card the way it was flung, else at the nearest. */
internal fun landing(at: Float, velocity: Float, step: Float, most: Float): Float {
    val cards = at / step
    val to = if (velocity > 0) ceil(cards) else if (velocity < 0) floor(cards) else round(cards)
    return (to * step).coerceIn(0f, most)
}

/** The same where the cards begin at [stops], which go up. */
internal fun landing(at: Float, velocity: Float, stops: List<Float>, most: Float): Float {
    val within = stops.map { it.coerceIn(0f, most) }
    val to = if (velocity > 0) within.find { it > at } else if (velocity < 0) within.findLast { it < at } else within.minByOrNull { abs(it - at) }
    return to ?: at.coerceIn(0f, most)
}

/** Slower than this a finger puts the shelf down; it does not fling it. */
private val FLING = 120.dp

@Composable
private fun Modifier.slides(scroll: ScrollState, step: Dp, enabled: Boolean, stops: (() -> List<Float>)?): Modifier {
    if (!enabled) return this
    val scope = rememberCoroutineScope()
    val far = with(LocalDensity.current) { step.toPx() }
    val starts by rememberUpdatedState(stops)
    fun lands(at: Float, velocity: Float) = starts?.let { landing(at, velocity, it(), scroll.maxValue.toFloat()) } ?: landing(at, velocity, far, scroll.maxValue.toFloat())
    val glide = moving.defaultSpatialSpec<Float>()
    val still = LocalReducedMotion.current
    return semantics {
        scrollBy { x, _ ->
            scope.launch { scroll.animateScrollTo(lands(scroll.value + x, x).roundToInt()) }
            true
        }
    }.pointerInput(scroll, far, glide, still) {
        var landing: Job? = null
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val speed = VelocityTracker()
            speed.addPointerInputChange(down)
            if (!awaitSideways(down, speed)) return@awaitEachGesture
            landing?.cancel()
            while (true) {
                val change = awaitPointerEvent(PointerEventPass.Initial).changes.find { it.id == down.id } ?: break
                speed.addPointerInputChange(change)
                scroll.dispatchRawDelta(-change.positionChange().x)
                change.consume()
                if (!change.pressed) break
            }
            val velocity = -speed.calculateVelocity().x
            val to = lands(scroll.value.toFloat(), if (abs(velocity) < FLING.toPx()) 0f else velocity).roundToInt()
            landing = scope.launch { if (still) scroll.scrollTo(to) else scroll.animateScrollTo(to, glide) }
        }
    }
}

/** Waits until the finger has moved far enough to tell, before anything under it does. False when it goes up or down instead. */
internal suspend fun AwaitPointerEventScope.awaitSideways(down: PointerInputChange, speed: VelocityTracker): Boolean {
    var gone = Offset.Zero
    while (true) {
        val change = awaitPointerEvent(PointerEventPass.Initial).changes.find { it.id == down.id } ?: return false
        if (!change.pressed) return false
        speed.addPointerInputChange(change)
        gone += change.positionChange()
        if (gone.getDistance() < viewConfiguration.touchSlop) continue
        if (!sideways(gone)) return false
        change.consume()
        // This event comes again in its later passes, used up. A drag that met it there would end at once.
        awaitPointerEvent(PointerEventPass.Final)
        return true
    }
}
