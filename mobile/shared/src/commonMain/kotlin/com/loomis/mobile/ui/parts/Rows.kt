package com.loomis.mobile.ui.parts

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.DoneGreen
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.SwipeAmber
import com.loomis.mobile.ui.theme.SwipeGreen
import com.loomis.mobile.ui.theme.type
import kotlin.math.abs
import kotlinx.coroutines.launch

/** What a row does when it is pulled aside. One that [leaves] goes all the way out first. */
class Swipe(val text: String, val color: Color, val leaves: Boolean = false, val act: () -> Unit)

/**
 * A row that slides sideways to act. The phone ticks where letting go starts to count. Every
 * action here must also have a button or menu entry.
 */
@Composable
fun Swiped(right: Swipe?, left: Swipe?, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val scope = rememberCoroutineScope()
    val haptics = LocalHaptics.current
    val density = LocalDensity.current
    val enough = with(density) { 92.dp.toPx() }
    val most = with(density) { 170.dp.toPx() }
    val offset = remember { Animatable(0f) }
    var wide by remember { mutableIntStateOf(0) }
    var past by remember { mutableStateOf(false) }
    val way by remember { derivedStateOf { offset.value.compareTo(0f) } }
    val shown = if (way > 0) right else if (way < 0) left else null
    Box(modifier.clipToBounds().onSizeChanged { wide = it.width }) {
        if (shown != null) {
            Row(
                Modifier.matchParentSize().background(shown.color).padding(horizontal = 22.dp),
                if (way > 0) Arrangement.Absolute.Left else Arrangement.Absolute.Right,
                Alignment.CenterVertically,
            ) { Text(shown.text, color = Color.White, fontWeight = Strong) }
        }
        Box(
            Modifier.graphicsLayer { translationX = offset.value }.draggable(
                rememberDraggableState { delta ->
                    val next = (offset.value + delta).coerceIn(if (left == null) 0f else -most, if (right == null) 0f else most)
                    val now = abs(next) >= enough
                    if (now != past) haptics.threshold()
                    past = now
                    scope.launch { offset.snapTo(next) }
                },
                Orientation.Horizontal,
                enabled = right != null || left != null,
                onDragStopped = {
                    val swipe = (if (offset.value > 0) right else left).takeIf { past }
                    past = false
                    if (swipe?.leaves == true) {
                        offset.animateTo(wide.toFloat(), tween(170, easing = Glide))
                        swipe.act()
                        offset.snapTo(0f)
                    } else {
                        swipe?.act?.invoke()
                        offset.animateTo(0f, tween(200, easing = Glide))
                    }
                },
            ),
        ) { content() }
    }
}

/** When a task is due, and how that reads. */
@Composable
internal fun Task.dueWord(today: Int, done: Boolean): Pair<String, Color> {
    val colors = LoomisTheme.colors
    val day = due
    return when {
        done -> "Done" to colors.quiet
        day == null -> "No date" to colors.quiet
        dueGroup == DueGroup.Overdue -> "Overdue" to colors.bad.text
        day == today -> (dueMinute?.let { clockTime(it, LocalHere.current.fullDay) } ?: "Today") to colors.warn.text
        else -> dueDay(day, today) to colors.quiet
    }
}

/**
 * A task in a list, and what else to say [about] it. Swipe right to finish, left for tomorrow; the
 * ring and the menu, held open by a long press, do the same. While several are chosen the ring says
 * whether this one is.
 */
@Composable
fun TaskRow(
    task: Task,
    today: Int,
    onOpen: () -> Unit,
    onHold: () -> Unit,
    modifier: Modifier = Modifier,
    about: String = task.project.name,
    chosen: Boolean? = null,
    holdLabel: String = "More actions",
) {
    val actions = LocalActions.current
    val colors = LoomisTheme.colors
    val wasDone = task.state.category == StatusCategory.Done
    val done = actions.finishing[task.id] ?: wasDone
    val toggle = { actions.toggleDone(task, wasDone) }
    val tomorrow = { actions.setDue(task, today + 1, today) }
    val (due, tint) = task.dueWord(today, done)
    Swiped(
        right = if (task.canEdit && chosen == null) Swipe(if (done) "Reopen" else "Done", SwipeGreen, leaves = true, toggle) else null,
        left = if (task.canPlan && !done && chosen == null) Swipe("Tomorrow", SwipeAmber, act = tomorrow) else null,
        modifier.shakes(actions.refused[task.id]),
    ) {
        Row(
            Modifier.fillMaxWidth().background(if (chosen == true) colors.soft else colors.ground).urgent(task, done).clipToBounds().height(IntrinsicSize.Min).semantics {
                customActions = if (!task.canEdit || chosen != null) emptyList() else listOfNotNull(
                    CustomAccessibilityAction(if (done) "Reopen" else "Finish") { toggle(); true },
                    if (task.canPlan) CustomAccessibilityAction("Move to tomorrow") { tomorrow(); true } else null,
                )
            },
        ) {
            Box(
                Modifier.press(if (chosen == null) toggle else onOpen, enabled = task.canEdit || chosen != null, role = Role.Checkbox)
                    .semantics {
                        contentDescription = if (chosen == null) "Mark ${task.title} done" else "Choose ${task.title}"
                        toggleableState = ToggleableState(chosen ?: done)
                    }
                    .width(56.dp).fillMaxHeight().padding(start = 8.dp),
                Alignment.Center,
            ) { Tick(chosen ?: done, color = if (chosen == null) DoneGreen else colors.ownBubble) }
            Column(
                Modifier.weight(1f).tap(onOpen, label = if (chosen == null) "Open" else "Choose", holdLabel = holdLabel, onHold = onHold).underline()
                    .heightIn(min = 65.dp).padding(start = 6.dp, top = 11.dp, end = 20.dp, bottom = 11.dp),
                Arrangement.spacedBy(3.dp, Alignment.CenterVertically),
            ) {
                Text(
                    task.title,
                    color = if (done) colors.quiet else colors.text,
                    style = type(16f, Medium, -0.01f),
                    textDecoration = if (done) TextDecoration.LineThrough else null,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Square(colors.chosen(task.project.color), Modifier.padding(end = 7.dp))
                    Text(about, Modifier.weight(1f), colors.quiet, style = type(13f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (!done && task.priority != Priority.None) PriorityBars(task.priority, Modifier.padding(start = 7.dp).semantics { contentDescription = "${task.priority.label} priority" })
                    Text(due, Modifier.padding(start = 7.dp), tint, style = type(13f, Medium), maxLines = 1)
                }
            }
        }
    }
}

/** A bar down the left edge in the colour of the task's priority, and a wash from there while it presses. */
@Composable
internal fun Modifier.urgent(task: Task, done: Boolean): Modifier {
    if (done || task.priority == Priority.None) return this
    val color = LoomisTheme.colors.priority(task.priority)
    val wash by animateFloatAsState(if (task.pressing) 0.13f else 0f, if (LocalReducedMotion.current) snap() else tween(300))
    return drawBehind {
        if (wash > 0f) drawRect(Brush.horizontalGradient(listOf(color.copy(alpha = wash), color.copy(alpha = 0f)), endX = size.width * 0.6f))
        val (wide, gap) = 4.dp.toPx() to 11.dp.toPx()
        // Half of it lies outside: its right side alone is round.
        drawRoundRect(color, Offset(-wide, gap), Size(wide * 2, size.height - gap * 2), CornerRadius(wide))
    }
}

/** A hairline under a row. */
@Composable
internal fun Modifier.underline(color: Color = LoomisTheme.colors.line): Modifier = drawBehind {
    val y = size.height - 0.5.dp.toPx()
    drawLine(color, Offset(0f, y), Offset(size.width, y), 1.dp.toPx())
}

/** A row that opens something: a mark, two lines, and something at its end. */
@Composable
internal fun LinkRow(
    title: String,
    detail: String?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    height: Dp = 62.dp,
    gap: Dp = 14.dp,
    holdLabel: String = "More actions",
    onHold: (() -> Unit)? = null,
    end: (@Composable RowScope.() -> Unit)? = null,
    mark: @Composable () -> Unit,
) {
    val card = LocalPanel.current
    Row(
        modifier.fillMaxWidth().tap(onClick, if (card) Corners.Control else RectangleShape, holdLabel = holdLabel, onHold = onHold).heightIn(min = height)
            .padding(horizontal = if (card) 12.dp else 20.dp, vertical = 9.dp),
        Arrangement.spacedBy(gap),
        Alignment.CenterVertically,
    ) {
        mark()
        Column(Modifier.weight(1f)) {
            Text(title, style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (!detail.isNullOrEmpty()) Text(detail, color = LoomisTheme.colors.quiet, style = type(13f), maxLines = if (card) 2 else 1, overflow = TextOverflow.Ellipsis)
        }
        if (end != null) end() else if (card) Icon(Icons.Next, null, Modifier.size(15.dp), tint = LoomisTheme.colors.faint)
    }
}
