package com.loomis.mobile.ui.parts

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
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
import androidx.compose.runtime.getValue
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
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.SwipeAmber
import com.loomis.mobile.ui.theme.SwipeGreen
import com.loomis.mobile.ui.theme.type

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
        right = if (task.canEdit && chosen == null) Swipe(if (done) "Reopen" else "Done", SwipeGreen, if (done) Icons.Refresh else Icons.Check, leaves = true) { actions.toggleDone(task, wasDone, seen = false) } else null,
        left = if (task.canPlan && !done && chosen == null) Swipe("Tomorrow", SwipeAmber, Icons.Calendar, leaves = true, act = tomorrow) else null,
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

/** A card's light from above in its priority's colour: the more it matters the stronger, and stronger once it presses. */
@Composable
internal fun Modifier.glow(task: Task, done: Boolean): Modifier {
    val strength = when (task.priority) {
        Priority.Urgent -> 0.2f
        Priority.High -> if (task.pressing) 0.15f else 0.09f
        Priority.Medium -> if (task.pressing) 0.1f else 0f
        Priority.Low, Priority.None -> 0f
    }
    val color = LoomisTheme.colors.priority(task.priority)
    val light by animateFloatAsState(if (done) 0f else strength, if (LocalReducedMotion.current) snap() else tween(300))
    return drawBehind {
        if (light > 0f) drawRect(Brush.verticalGradient(listOf(color.copy(alpha = light), color.copy(alpha = 0f)), endY = size.height * 0.6f))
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
