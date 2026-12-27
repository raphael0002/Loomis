package com.loomis.mobile.ui.parts

import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.gestures.snapping.SnapLayoutInfoProvider
import androidx.compose.foundation.gestures.snapping.rememberSnapFlingBehavior
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.round

/** Cards side by side. Each fling lands one of them at the edge; [step] is a card and the gap after it. */
@Composable
internal fun Shelf(
    step: Dp,
    modifier: Modifier = Modifier,
    scroll: ScrollState = rememberScrollState(),
    padding: PaddingValues = PaddingValues(horizontal = 20.dp),
    gap: Dp = 10.dp,
    enabled: Boolean = true,
    content: @Composable RowScope.() -> Unit,
) {
    val far = with(LocalDensity.current) { step.toPx() }
    val steps = remember(scroll, far) { Steps(scroll, far) }
    Row(
        modifier.horizontalScroll(scroll, enabled, rememberSnapFlingBehavior(steps)).padding(padding),
        Arrangement.spacedBy(gap),
        Alignment.Top,
        content,
    )
}

private class Steps(private val scroll: ScrollState, private val step: Float) : SnapLayoutInfoProvider {
    override fun calculateApproachOffset(velocity: Float, decayOffset: Float) = 0f

    override fun calculateSnapOffset(velocity: Float): Float {
        val at = scroll.value / step
        val to = if (velocity > 0) ceil(at) else if (velocity < 0) floor(at) else round(at)
        return (to * step).coerceIn(0f, scroll.maxValue.toFloat()) - scroll.value
    }
}
