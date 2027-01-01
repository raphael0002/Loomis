package com.loomis.mobile.ui.parts

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.Tone
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.PI
import kotlin.math.cos
import kotlinx.coroutines.delay

/** An empty or failed page: what is so, and the one thing to do about it. */
@Composable
fun Message(
    icon: ImageVector,
    title: String,
    text: String,
    modifier: Modifier = Modifier,
    tone: Tone = LoomisTheme.colors.neutral,
    action: String? = null,
    onAction: () -> Unit = {},
) {
    Column(modifier.fillMaxWidth().padding(horizontal = 28.dp, vertical = 36.dp), Arrangement.spacedBy(5.dp), Alignment.CenterHorizontally) {
        Icon(icon, null, Modifier.padding(bottom = 8.dp).size(30.dp), tint = tone.mark)
        Text(title, textAlign = TextAlign.Center, style = type(16f, Strong, -0.012f, 1.3f))
        Text(text, Modifier.widthIn(max = 340.dp), LoomisTheme.colors.quiet, textAlign = TextAlign.Center, style = type(14f))
        if (action != null) SmallButton(action, onAction, Modifier.padding(top = 10.dp))
    }
}

/** Shows nothing at first: the cache usually answers before anyone could see it wait. */
@Composable
fun Loading(modifier: Modifier = Modifier) {
    var late by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(300)
        late = true
    }
    Box(modifier.fillMaxWidth().heightIn(min = 160.dp), Alignment.Center) { if (late) Waiting() }
}

/** Three dots that take turns. */
@Composable
fun Waiting(modifier: Modifier = Modifier, size: Dp = 10.dp) {
    val still = LocalReducedMotion.current
    val turn = if (still) null else rememberInfiniteTransition().animateFloat(0f, 1f, infiniteRepeatable(tween(1200, easing = LinearEasing)))
    Row(modifier.semantics { contentDescription = "Loading" }, Arrangement.spacedBy(size * 0.8f)) {
        repeat(3) { i ->
            Dot(
                LoomisTheme.colors.accent,
                Modifier.graphicsLayer {
                    val at = turn?.value ?: 0f
                    alpha = if (still) 0.7f else 0.3f + 0.7f * (0.5f + 0.5f * cos((at - i * 0.18f) * 2 * PI.toFloat()))
                },
                size,
            )
        }
    }
}

/** What went wrong, said where the person is looking and read out once. */
@Composable
fun Trouble(error: String, modifier: Modifier = Modifier) {
    val tone = LoomisTheme.colors.bad
    Row(
        modifier.fillMaxWidth().background(tone.fill, Corners.Control).padding(horizontal = 16.dp, vertical = 14.dp).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Icon(Icons.Warning, null, Modifier.size(20.dp), tint = tone.text)
        Text(error, Modifier.weight(1f), tone.text, style = type(14f, Medium))
    }
}

/** What just happened, over everything, with a way back when there is one. */
@Composable
fun Toasts(modifier: Modifier = Modifier) {
    val actions = LocalActions.current
    val patience = LocalAccessibilityManager.current
    val toast = actions.toast
    LaunchedEffect(toast) {
        if (toast == null) return@LaunchedEffect
        delay(patience?.calculateRecommendedTimeoutMillis(TOAST_MS, containsText = true, containsControls = toast.undo) ?: TOAST_MS)
        actions.hush(toast)
    }
    val slide = moving.slowSpatialSpec<IntOffset>()
    val fade = moving.slowEffectsSpec<Float>()
    val gone = moving.fastEffectsSpec<Float>()
    val rise = with(LocalDensity.current) { 10.dp.roundToPx() }
    AnimatedContent(
        toast,
        modifier,
        transitionSpec = { slideInVertically(slide) { rise } + fadeIn(fade) togetherWith fadeOut(gone) using null },
        contentAlignment = Alignment.TopCenter,
    ) { shown ->
        if (shown == null) return@AnimatedContent Box(Modifier.fillMaxWidth())
        val colors = LoomisTheme.colors
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp).floats(round(17)).background(colors.main, round(17)).heightIn(min = 50.dp)
                .padding(start = 16.dp, top = 3.dp, end = 5.dp, bottom = 3.dp).semantics { liveRegion = LiveRegionMode.Polite },
            Arrangement.spacedBy(10.dp),
            Alignment.CenterVertically,
        ) {
            Text(shown.text, Modifier.weight(1f).padding(vertical = 8.dp), colors.onMain, style = type(14.5f, Medium))
            if (shown.undo) {
                Box(Modifier.press(actions::undo, Corners.Small).padding(vertical = 4.dp).background(colors.onMain.copy(alpha = 0.16f), Corners.Small).heightIn(min = 36.dp).padding(horizontal = 14.dp), Alignment.Center) {
                    Text("Undo", color = colors.onMain, style = type(14f, Strong))
                }
            }
        }
    }
}

private const val TOAST_MS = 3800L
