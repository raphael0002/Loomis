package com.loomis.mobile.ui.screens

import androidx.compose.animation.EnterExitState
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Transition
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Outline
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.parts.ClockText
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.OneLine
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.elapsedSeconds
import com.loomis.mobile.ui.parts.hm
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.snug
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.LightColors
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

private const val TICKS = 60

/** The running timer over the whole phone. It grows out of its place above the bar, and goes back into it. */
@Composable
internal fun TimerPage(transition: Transition<EnterExitState>) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val home by actions.loomis.home.collectAsStateWithLifecycle()
    val timer = home?.timer
    // Shown until the page has gone: stopping ends the timer first.
    var shown by remember { mutableStateOf(timer) }
    LaunchedEffect(timer, home == null) {
        if (timer != null) shown = timer else if (home != null) go.leaveTimer()
    }
    DisposableEffect(phone) {
        phone.lightBars(true)
        onDispose { phone.lightBars(false) }
    }
    val still = LocalReducedMotion.current
    val open by transition.animateFloat({ tween(if (still) 0 else if (targetState == EnterExitState.Visible) 420 else 260, easing = Glide) }) {
        if (it == EnterExitState.Visible) 1f else 0f
    }
    val now = shown ?: return
    val deep by animateColorAsState(LoomisTheme.colors.deep(now.project.color), tween(400))
    val seconds = elapsedSeconds(now.startedMs)
    Column(
        Modifier.fillMaxSize().graphicsLayer {
            clip = true
            shape = Growing(open)
        }.background(deep).safeDrawingPadding().padding(start = 24.dp, end = 24.dp, bottom = 20.dp),
    ) {
        IconAction(Icons.Down, "Close timer", go::leaveTimer, Modifier.offset(x = (-14).dp), 26.dp, Color.White)
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), Arrangement.Center) {
            Text(now.project.name, color = Color.White, style = type(15f))
            Text(now.title, Modifier.padding(top = 4.dp).semantics { heading() }.snug(30f, 1.15f), Color.White, style = type(30f, Strong, -0.03f, 1.15f).copy(lineBreak = LineBreak.Heading))
            ClockText(seconds, type(84f, Strong, -0.06f, 1f, figures = true), Modifier.padding(top = 36.dp, bottom = 18.dp).offset(x = (-4).dp).snug(84f, 1f), Color.White)
            Ticks((seconds % TICKS).toInt())
            Text("${hm(now.loggedMinutes)} logged on this task so far", Modifier.padding(top = 16.dp), Color.White, style = type(15f))
        }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            WhiteButton("Switch task", Color.White.copy(alpha = 0.18f), Color.White, Medium, Modifier.weight(1f)) { go.open(Over.Switch) }
            WhiteButton("Stop and save", Color.White, LightColors.text, Strong, Modifier.weight(1f)) {
                actions.stopTimer(now)
                go.leaveTimer()
            }
        }
    }
}

@Composable
private fun WhiteButton(text: String, fill: Color, ink: Color, weight: FontWeight, modifier: Modifier, onClick: () -> Unit) = Box(
    modifier.press(onClick, CircleShape).background(fill, CircleShape).heightIn(min = 58.dp).padding(horizontal = 12.dp),
    Alignment.Center,
) { OneLine(text, style = type(16f, weight), color = ink) }

/** The minute in sixty strokes; the second that runs stands out. */
@Composable
private fun Ticks(second: Int) = Row(Modifier.fillMaxWidth().height(30.dp).clearAndSetSemantics { }, Arrangement.spacedBy(3.dp), Alignment.Bottom) {
    repeat(TICKS) { i ->
        val high = animateFloatAsState(if (i == second) 1f else if (i < second) 0.62f else 0.34f, tween(300))
        val clear = animateFloatAsState(if (i <= second) 1f else 0.35f, tween(300))
        Box(
            Modifier.weight(1f).fillMaxHeight().drawBehind {
                val tall = size.height * high.value
                drawRoundRect(Color.White, Offset(0f, size.height - tall), Size(size.width, tall), CornerRadius(2.dp.toPx()), alpha = clear.value)
            },
        )
    }
}

/** From the bar the timer has above the tabs to the whole page. */
private class Growing(private val open: Float) : Shape {
    override fun createOutline(size: Size, layoutDirection: LayoutDirection, density: Density): Outline {
        val left = 1f - open
        val round = with(density) { (28.dp * left).toPx() }
        return Outline.Rounded(
            RoundRect(
                size.width * 0.04f * left,
                size.height * 0.82f * left,
                size.width * (1f - 0.04f * left),
                size.height * (1f - 0.11f * left),
                CornerRadius(round),
            ),
        )
    }
}

/** Another of your open tasks to track instead. */
@Composable
internal fun SwitchSheet(onClosed: () -> Unit) {
    Watch(Screen.Tasks)
    val actions = LocalActions.current
    val data by actions.loomis.tasks.collectAsStateWithLifecycle()
    val open = data?.groups.orEmpty().flatMap { it.tasks }.filter { it.canTrack && !it.timing }
    Picker(if (data?.timer == null) "What are you working on?" else "Switch to", open.map { Option(it.id, it.title, it.project.name) { ProjectMark(it.project) } }, emptySet(), actions::startTimer, onClosed)
}
