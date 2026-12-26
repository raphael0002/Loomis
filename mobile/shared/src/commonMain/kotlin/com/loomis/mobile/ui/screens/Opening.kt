package com.loomis.mobile.ui.screens

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.material3.toPath
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.PI
import kotlin.math.cos
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull


/**
 * The first moments after a cold start. The phone's own splash grows the mark while the app loads (splash.xml);
 * this shows it whole, adds the name, and sets the mark down in its place on the first screen.
 */
@Stable
class Opening {
    /** The phone's splash is gone and the app is what is seen. */
    var uncovered by mutableStateOf(false)
    internal var over by mutableStateOf(false)
    internal var tint by mutableStateOf(Color.Unspecified)
    internal var place: LayoutCoordinates? = null
}

internal val LocalOpening = staticCompositionLocalOf<Opening?> { null }

/** Where the mark lands. It stays unseen until then. */
@Composable
internal fun Modifier.landing(tint: Color): Modifier {
    val opening = LocalOpening.current ?: return this
    return onGloballyPositioned {
        opening.place = it
        opening.tint = tint
    }.graphicsLayer { alpha = if (opening.over) 1f else 0f }
}

/** Shows [content] under the mark until the first screen is [ready], and never makes it wait. */
@Composable
internal fun Opened(opening: Opening?, ready: Boolean, onShown: () -> Unit, content: @Composable () -> Unit) {
    val shown by rememberUpdatedState(onShown)
    val done by rememberUpdatedState(ready)
    if (opening == null) {
        LaunchedEffect(Unit) {
            snapshotFlow { done }.first { it }
            shown()
        }
        return content()
    }
    val still = LocalReducedMotion.current
    val haptics = LocalHaptics.current
    val flight = moving.defaultSpatialSpec<Float>()
    val fade = moving.defaultEffectsSpec<Float>()
    val go = remember { Animatable(0f) }
    val clear = remember { Animatable(0f) }
    var ran by remember { mutableFloatStateOf(0f) }
    var uncovered by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    var ground by remember { mutableStateOf<LayoutCoordinates?>(null) }
    LaunchedEffect(opening) {
        // The phone needs a quick frame or two from the app to change over, so the first screen is
        // built after that. A phone that never says so must not keep anyone here.
        withTimeoutOrNull(COVERED_MS) { snapshotFlow { opening.uncovered }.first { it } }
        uncovered = true
        coroutineScope {
            val clock = launch {
                val start = withFrameMillis { it }
                haptics.tick()
                while (isActive) withFrameMillis { ran = (it - start).toFloat() }
            }
            snapshotFlow { done }.first { it }
            leaving = true
            shown()
            // The screen's first drawing is the slow one. It happens here, unseen, so that the flight is smooth.
            repeat(2) { withFrameMillis { } }
            launch { clear.animateTo(1f, fade) }
            go.animateTo(1f, flight)
            clock.cancel()
        }
        opening.over = true
    }
    Box(Modifier.fillMaxSize().onGloballyPositioned { ground = it }) {
        Box(
            Modifier.fillMaxSize().graphicsLayer {
                alpha = clear.value.coerceAtLeast(if (leaving) 0.01f else 0f)
                translationY = if (still) 0f else (1f - go.value) * 28.dp.toPx()
            },
        ) { if (uncovered) content() }
        if (opening.over) return@Box
        // Nothing can be pressed before it can be seen; once the screen comes up, taps go through to it.
        if (!leaving) Box(Modifier.fillMaxSize().pointerInput(Unit) { awaitPointerEventScope { while (true) awaitPointerEvent().changes.forEach { it.consume() } } })
        Mark(opening, still, { ran }, { go.value }, { clear.value }) { ground }
        // The first frame is the mark alone: loading a font for the word would hold it back.
        if (uncovered) Text(
            "Loomis",
            Modifier.align(Alignment.Center).offset(y = 92.dp).clearAndSetSemantics { }.graphicsLayer {
                val along = FastOutSlowInEasing.transform((if (still) 1f else ran / WORD_MS).coerceIn(0f, 1f))
                alpha = along * (1f - 2 * clear.value).coerceAtLeast(0f)
                translationY = (1f - along) * 14.dp.toPx()
            },
            style = type(28f, Strong, -0.035f),
        )
    }
}

private const val COVERED_MS = 400L
private const val WORD_MS = 240

/** The mark, from the middle of the window to where it lands. */
@Composable
private fun Mark(opening: Opening, still: Boolean, ran: () -> Float, go: () -> Float, clear: () -> Float, ground: () -> LayoutCoordinates?) {
    val color = LoomisTheme.colors.accent
    val mark = remember { PathParser().parsePathString(Icons.SYMBOL).toPath() }
    Canvas(Modifier.fillMaxSize().clearAndSetSemantics { }) {
        // The mark's box, as wide as in splash.xml.
        val size = 128.dp.toPx()
        val from = Rect(center - Offset(size / 2, size / 2), Size(size, size))
        val to = opening.place?.takeIf { it.isAttached && !still }?.let { ground()?.localBoundingBoxOf(it, false) }
        val along = if (to == null) 0f else go()
        val left = from.left + ((to?.left ?: 0f) - from.left) * along
        val top = from.top + ((to?.top ?: 0f) - from.top) * along
        val wide = from.width + ((to?.width ?: 0f) - from.width) * along
        val late = (ran() - WORD_MS).coerceAtLeast(0f)
        val breath = if (still) 1f else 1f - 0.18f * (1f - cos(late / PULSE_MS * 2 * PI.toFloat())) * (1f - go().coerceIn(0f, 1f))
        val tint = if (to == null) color else lerp(color, opening.tint, along.coerceIn(0f, 1f))
        val alpha = if (to == null) 1f - clear() else breath
        withTransform({
            translate(left, top)
            scale(wide / 256f, wide / 256f, Offset.Zero)
        }) {
            drawPath(mark, tint, alpha)
        }
    }
}

private const val PULSE_MS = 2400f
