package com.loomis.mobile.ui.parts

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseInOut
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.keyframes
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.layout.findRootCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.bouncySpec
import com.loomis.mobile.ui.theme.moving
import kotlinx.coroutines.delay

private const val OVER = 2000

/** Milliseconds since what is on the page came in. One clock for all of it: a row scrolled to later is simply there. */
private val LocalEntrance = staticCompositionLocalOf<State<Float>> { mutableFloatStateOf(OVER.toFloat()) }

/** Starts the entrance of [content]; when not [fresh], it stands there already. */
@Composable
internal fun Entering(fresh: Boolean = true, content: @Composable () -> Unit) {
    val still = LocalReducedMotion.current
    val clock = remember { Animatable(if (fresh && !still) 0f else OVER.toFloat()) }
    LaunchedEffect(Unit) { clock.animateTo(OVER.toFloat(), tween(OVER, easing = LinearEasing)) }
    CompositionLocalProvider(LocalEntrance provides clock.asState(), content = content)
}

/** How far along something is that starts [delay] into the entrance and takes [lasts]. */
private fun State<Float>.along(delay: Int, lasts: Int, easing: Easing = Glide): Float =
    easing.transform(((value - delay) / lasts).coerceIn(0f, 1f))

@Composable
internal fun entrance(lasts: Int, easing: Easing): () -> Float {
    val clock = LocalEntrance.current
    return remember(clock, lasts, easing) { { clock.along(0, lasts, easing) } }
}

/** Fades in while it rises a little, what stands lower on the page a moment later. */
@Composable
internal fun Modifier.arrives(delay: Int = 0): Modifier {
    val clock = LocalEntrance.current
    val lower = remember { mutableIntStateOf(0) }
    return onPlaced { lower.intValue = (it.positionInRoot().y / it.findRootCoordinates().size.height * 160).toInt().coerceIn(0, 160) }.graphicsLayer {
        val along = clock.along(delay + lower.intValue, 320)
        alpha = along
        translationY = (1f - along) * 10.dp.toPx()
    }
}

/** A bar that fills from its start. */
@Composable
internal fun Modifier.fills(delay: Int = 0): Modifier {
    val clock = LocalEntrance.current
    return graphicsLayer {
        scaleX = clock.along(delay, 700)
        transformOrigin = TransformOrigin(0f, 0.5f)
    }
}

/** A column that stands up. */
@Composable
internal fun Modifier.stands(delay: Int = 0): Modifier {
    val clock = LocalEntrance.current
    return graphicsLayer {
        scaleY = clock.along(delay, 500)
        transformOrigin = TransformOrigin(0.5f, 1f)
    }
}

/** Says something is running now. */
@Composable
internal fun Modifier.pulses(on: Boolean = true): Modifier {
    if (!on || LocalReducedMotion.current) return this
    val alpha = rememberInfiniteTransition().animateFloat(1f, 0.35f, infiniteRepeatable(tween(800, easing = EaseInOut), RepeatMode.Reverse))
    return graphicsLayer { this.alpha = alpha.value }
}

/** Jumps past its size and back each time [on] becomes true. */
@Composable
internal fun Modifier.pops(on: Boolean, atOnce: Boolean = false): Modifier {
    val still = LocalReducedMotion.current
    val size = remember { Animatable(1f) }
    val before = remember { booleanArrayOf(on && !atOnce) }
    LaunchedEffect(on) {
        if (on && !before[0] && !still) {
            size.snapTo(0.4f)
            size.animateTo(
                1f,
                keyframes {
                    durationMillis = 320
                    0.4f at 0 using Glide
                    1.25f at 192 using Glide
                },
            )
        }
        before[0] = on
    }
    return graphicsLayer {
        scaleX = size.value
        scaleY = size.value
    }
}

/** A row that arrives with its page, and later leaves, comes or changes place in its list. It is gone before another stands there. */
@Composable
internal fun LazyItemScope.moves(): Modifier =
    (if (LocalReducedMotion.current) Modifier.animateItem(tween(200, 60), null, tween(80)) else Modifier.animateItem(tween(200, 60), fadeOutSpec = tween(80))).arrives()

/** A refused change shakes the thing it was made on. */
@Composable
internal fun Modifier.shakes(times: Int?): Modifier {
    val offset = remember { Animatable(0f) }
    val still = LocalReducedMotion.current
    val seen = remember { times }
    LaunchedEffect(times) {
        if (times == seen || still) return@LaunchedEffect
        for (x in listOf(-9f, 8f, -6f, 4f, 0f)) offset.animateTo(x, tween(55))
    }
    return graphicsLayer { translationX = offset.value * density }
}

/** A button: it gives way a little under the finger. Its look comes after this. */
@Composable
internal fun Modifier.press(
    onClick: () -> Unit,
    shape: Shape = RectangleShape,
    enabled: Boolean = true,
    label: String? = null,
    role: Role = Role.Button,
    holdLabel: String? = null,
    onHold: (() -> Unit)? = null,
): Modifier {
    val touch = remember { MutableInteractionSource() }
    val down by touch.collectIsPressedAsState()
    val focused by touch.collectIsFocusedAsState()
    val size = animateFloatAsState(if (down && !LocalReducedMotion.current) 0.97f else 1f, if (down) tween(120) else moving.bouncySpec())
    return graphicsLayer {
        scaleX = size.value
        scaleY = size.value
    }
        .then(if (focused) Modifier.border(2.5.dp, LoomisTheme.colors.accent, shape) else Modifier)
        .combinedClickable(touch, null, enabled, label, role, onLongClickLabel = holdLabel, onLongClick = onHold, onClick = onClick)
}

/** A row that lights up under the finger instead. */
@Composable
internal fun Modifier.tap(
    onClick: () -> Unit,
    shape: Shape = RectangleShape,
    enabled: Boolean = true,
    label: String? = null,
    role: Role? = Role.Button,
    holdLabel: String? = null,
    onHold: (() -> Unit)? = null,
): Modifier {
    val touch = remember { MutableInteractionSource() }
    val down by touch.collectIsPressedAsState()
    val focused by touch.collectIsFocusedAsState()
    val soft = LoomisTheme.colors.soft
    val fill by animateColorAsState(if (down) soft else soft.copy(alpha = 0f), tween(150))
    return then(if (focused) Modifier.border(2.5.dp, LoomisTheme.colors.accent, shape) else Modifier)
        .combinedClickable(touch, null, enabled, label, role, onLongClickLabel = holdLabel, onLongClick = onHold, onClick = onClick)
        .background(fill, shape)
}

/** A white sheet on the page with a fine edge, which most things of a page stand on. */
@Composable
internal fun Modifier.card(shape: Shape = Corners.Card): Modifier =
    clip(shape).background(LoomisTheme.colors.card).border(1.dp, LoomisTheme.colors.line, shape)

/** The one shadow, for what floats. */
@Composable
internal fun Modifier.floats(shape: Shape): Modifier =
    dropShadow(shape, Shadow(radius = 30.dp, color = LoomisTheme.colors.shadow, offset = DpOffset(0.dp, 10.dp)))

internal fun round(radius: Int): Shape = RoundedCornerShape(radius.dp)

internal val Clear = Color.Transparent
