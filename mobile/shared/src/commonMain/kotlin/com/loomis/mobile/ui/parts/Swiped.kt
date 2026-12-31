package com.loomis.mobile.ui.parts

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.bouncySpec
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.abs
import kotlin.math.sign
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What a row does when it is pulled aside. One that [leaves] has to go most of the way, and then flies out. */
class Swipe(val text: String, val color: Color, val icon: ImageVector, val leaves: Boolean = false, val act: () -> Unit)

/** In pixels: how far a row goes with the finger, how much it gives beyond that, and from where letting go counts. */
internal class Pull(val free: Float, val give: Float, val enough: Float)

private fun Density.pull(swipe: Swipe?, wide: Float) = when {
    swipe == null -> Pull(0f, 24.dp.toPx(), Float.POSITIVE_INFINITY)
    swipe.leaves -> Pull(wide, 0f, wide * 0.6f)
    else -> Pull(84.dp.toPx(), 56.dp.toPx(), 76.dp.toPx())
}

/** Where a row stands when the finger went [travel]. Beyond what is free it follows less and less, like rubber. */
internal fun Pull.pulled(travel: Float): Float {
    val over = abs(travel) - free
    return if (over <= 0) travel else sign(travel) * (free + give * over / (over + give))
}

/** Whether letting go counts now. Once it does it takes a little more to lose that, so a finger at the edge does not flutter. */
internal fun Pull.arms(offset: Float, before: Boolean) = abs(offset) >= if (before) enough * 0.9f else enough

/** Letting go counts only from far enough, however fast; and not while the finger throws the row back. */
internal fun counts(armed: Boolean, side: Float, speed: Float, thrown: Float) = armed && speed * side > -thrown

/**
 * A row that goes sideways with the finger to act. The phone ticks where letting go starts to count and
 * where it stops to; before that the row springs back. Every action here must also have a button or menu entry.
 */
@Composable
fun Swiped(right: Swipe?, left: Swipe?, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val scope = rememberCoroutineScope()
    val haptics = LocalHaptics.current
    val still = LocalReducedMotion.current
    val offset = remember { Animatable(0f, 1f) }
    var armed by remember { mutableStateOf(false) }
    // Kept while its row is away: what the row offers next may be something else.
    var leaving by remember { mutableStateOf<Swipe?>(null) }
    // Where the finger took the row: the bounce past its place shows nothing of the other side.
    var side by remember { mutableFloatStateOf(0f) }
    val shown by remember { derivedStateOf { if (offset.value * side > 0) side else 0f } }
    val toRight by rememberUpdatedState(right)
    val toLeft by rememberUpdatedState(left)
    val out: FiniteAnimationSpec<Float> = if (still) snap() else spring(Spring.DampingRatioNoBouncy, 900f, 1f)
    val calm: FiniteAnimationSpec<Float> = if (still) snap() else spring(Spring.DampingRatioNoBouncy, 420f, 1f)
    val home: FiniteAnimationSpec<Float> = if (still) snap() else spring(0.68f, 420f, 1f)

    fun letGo(speed: Float, thrown: Float, wide: Float) {
        val swipe = (if (side > 0) toRight else toLeft).takeIf { counts(armed, side, speed, thrown) }
        leaving = swipe?.takeIf { it.leaves }
        scope.launch {
            if (swipe?.leaves == true) {
                // Also when the page is left while the row still flies: it was let go of.
                try {
                    offset.animateTo(side * wide, out, speed)
                } finally {
                    swipe.act()
                }
                // The list closes the gap meanwhile. A row that has its place in it still comes back.
                delay(GAP_MS)
                offset.animateTo(0f, calm)
                leaving = null
            } else {
                swipe?.act()
                offset.animateTo(0f, home, speed)
            }
            armed = false
        }
        if (swipe == null) armed = false
    }

    Box(
        modifier.clipToBounds().pointerInput(right != null || left != null, still) {
            if (toRight == null && toLeft == null) return@pointerInput
            val thrown = 600.dp.toPx()
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                if (leaving != null) return@awaitEachGesture
                val speed = VelocityTracker()
                speed.addPointerInputChange(down)
                // A finger that scrolls the list is let go for good.
                if (!awaitSideways(down, speed)) return@awaitEachGesture
                // A row caught on its way back goes on from there.
                var travel = offset.value
                val whole = horizontalDrag(down.id) { change ->
                    travel += change.positionChange().x
                    change.consume()
                    speed.addPointerInputChange(change)
                    if (travel != 0f) side = sign(travel)
                    val pull = pull(if (travel > 0) toRight else toLeft, size.width.toFloat())
                    val to = pull.pulled(travel)
                    val now = pull.arms(to, armed)
                    if (now != armed) haptics.threshold()
                    armed = now
                    scope.launch(start = CoroutineStart.UNDISPATCHED) { offset.snapTo(to) }
                }
                // Taken away by the system, not let go of.
                if (!whole) armed = false
                letGo(speed.calculateVelocity().x, thrown, size.width.toFloat())
            }
        },
    ) {
        val swipe = if (shown > 0) leaving ?: right else if (shown < 0) leaving ?: left else null
        if (swipe != null) Behind(swipe, armed || leaving != null, shown > 0, Modifier.matchParentSize())
        Box(Modifier.graphicsLayer { translationX = offset.value }) { content() }
    }
}

/** What letting go would do. It takes on its colour, and the mark pops, from where that counts. */
@Composable
private fun Behind(swipe: Swipe, armed: Boolean, atLeft: Boolean, modifier: Modifier) {
    val colors = LoomisTheme.colors
    val fill by animateColorAsState(if (armed) swipe.color else colors.soft, tween(140))
    val ink by animateColorAsState(if (armed) Color.White else colors.text2, tween(140))
    val size = animateFloatAsState(if (armed) 1.2f else 0.9f, moving.bouncySpec())
    Row(
        modifier.background(fill).padding(horizontal = 22.dp),
        Arrangement.spacedBy(10.dp, if (atLeft) Alignment.Start else Alignment.End),
        Alignment.CenterVertically,
    ) {
        val mark = @Composable { Icon(swipe.icon, null, Modifier.size(22.dp).graphicsLayer { scaleX = size.value; scaleY = size.value }, ink) }
        if (atLeft) mark()
        OneLine(swipe.text, style = type(16f, Strong), color = ink)
        if (!atLeft) mark()
    }
}

/** How long a row that flew out stays away: as long as its list may take to move it or leave it out. */
private const val GAP_MS = 500L
