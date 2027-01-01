package com.loomis.mobile.ui.parts

import androidx.compose.animation.animateColorAsState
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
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
import com.loomis.mobile.ui.theme.DoneGreen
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
        dueGroup == DueGroup.Overdue -> (if (day < today) "${count(today - day, "day")} late" else "Late") to colors.bad.text
        day == today -> (dueMinute?.let { clockTime(it, LocalHere.current.fullDay) } ?: "Today") to colors.warn.text
        else -> dueDay(day, today) to colors.quiet
    }
}

/** When a task is due, with a sign. What is late stands on a tint, so that a glance finds it. */
@Composable
internal fun DueMark(task: Task, today: Int, done: Boolean, modifier: Modifier = Modifier) {
    val (due, tint) = task.dueWord(today, done)
    val late = !done && task.dueGroup == DueGroup.Overdue
    Row(
        modifier.then(if (late) Modifier.background(LoomisTheme.colors.bad.fill, round(7)).padding(start = 5.dp, end = 7.dp, top = 2.dp, bottom = 2.dp) else Modifier),
        Arrangement.spacedBy(4.dp),
        Alignment.CenterVertically,
    ) {
        Icon(if (late) Icons.Warning else Icons.Calendar, null, Modifier.size(13.dp), tint = tint)
        Text(due, color = tint, style = type(12.5f, Medium, figures = true), maxLines = 1)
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
    Swiped(
        right = if (task.canEdit && chosen == null) Swipe(if (done) "Reopen" else "Done", SwipeGreen, if (done) Icons.Refresh else Icons.Check, leaves = true) { actions.toggleDone(task, wasDone, seen = false) } else null,
        left = if (task.canPlan && !done && chosen == null) Swipe("Tomorrow", SwipeAmber, Icons.Calendar, leaves = true, act = tomorrow) else null,
        modifier.shakes(actions.refused[task.id]),
    ) {
        Row(
            Modifier.fillMaxWidth().background(if (chosen == true) colors.soft else colors.card).urgency(task, done).parted().height(IntrinsicSize.Min).semantics {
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
                    .width(WORDS).fillMaxHeight(),
                Alignment.Center,
            ) { Tick(chosen ?: done, color = if (chosen == null) DoneGreen else colors.ownBubble) }
            Column(
                Modifier.weight(1f).tap(onOpen, label = if (chosen == null) "Open" else "Choose", holdLabel = holdLabel, onHold = onHold)
                    .heightIn(min = 60.dp).padding(top = 10.dp, end = 14.dp, bottom = 10.dp),
                Arrangement.spacedBy(5.dp, Alignment.CenterVertically),
            ) {
                Text(
                    task.title,
                    color = if (done) colors.quiet else colors.text,
                    style = type(15f, Medium, -0.005f, 1.33f),
                    textDecoration = if (done) TextDecoration.LineThrough else null,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (!done && task.priority != Priority.None) PriorityTag(task.priority)
                    if (done || task.due != null) DueMark(task, today, done)
                    Row(Modifier.weight(1f), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                        Square(colors.chosen(task.project.color))
                        Text(about, color = colors.quiet, style = type(12.5f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

/** Urgent work stands on a tint of its colour until it is done. */
@Composable
internal fun Modifier.urgency(task: Task, done: Boolean): Modifier {
    val fill = LoomisTheme.colors.urgent.fill
    val tint = animateColorAsState(if (!done && task.priority == Priority.Urgent) fill else fill.copy(alpha = 0f), tween(300))
    return drawBehind { drawRect(tint.value) }
}

/** A hairline over what stands at the bottom of a page. */
@Composable
internal fun Modifier.overline(color: Color = LoomisTheme.colors.line): Modifier = drawBehind {
    val y = 0.5.dp.toPx()
    drawLine(color, Offset(0f, y), Offset(size.width, y), 1.dp.toPx())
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
    height: Dp = 60.dp,
    gap: Dp = 12.dp,
    holdLabel: String = "More actions",
    onHold: (() -> Unit)? = null,
    end: (@Composable RowScope.() -> Unit)? = null,
    mark: @Composable () -> Unit,
) {
    val card = LocalPanel.current
    Row(
        modifier.fillMaxWidth().tap(onClick, holdLabel = holdLabel, onHold = onHold).parted().heightIn(min = height)
            .padding(horizontal = if (card) 14.dp else 16.dp, vertical = 9.dp),
        Arrangement.spacedBy(gap),
        Alignment.CenterVertically,
    ) {
        mark()
        Column(Modifier.weight(1f)) {
            Text(title, style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (!detail.isNullOrEmpty()) Text(detail, color = LoomisTheme.colors.quiet, style = type(13f), maxLines = if (card) 2 else 1, overflow = TextOverflow.Ellipsis)
        }
        if (end != null) end() else if (card) Icon(Icons.Next, null, Modifier.size(15.dp), tint = LoomisTheme.colors.faint)
    }
}
