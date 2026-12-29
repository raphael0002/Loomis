package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.TaskChange
import com.loomis.mobile.core.TriageAction
import com.loomis.mobile.core.TriageCall
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Dot
import com.loomis.mobile.ui.parts.Draft
import com.loomis.mobile.ui.parts.Field
import com.loomis.mobile.ui.parts.FieldPicker
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.dueAt
import com.loomis.mobile.ui.parts.dueDay
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.points
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.serialization.builtins.serializer

/** What can be done with a task without opening it, or from its own page. */
@Composable
internal fun TaskMenu(task: Task, page: Boolean, archived: Boolean, parent: Task?, onClosed: () -> Unit) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val here = LocalHere.current
    val home by actions.loomis.home.collectAsStateWithLifecycle()
    val timer = home?.timer?.takeIf { it.task == task.id }
    val open by actions.loomis.openTasks.collectAsStateWithLifecycle()
    val data = open[task.id].takeIf { page && !archived }
    var asking by rememberSaveable { mutableStateOf(false) }
    if (asking) {
        return Confirm(
            "Archive this task?",
            "“${task.title}” leaves the lists and boards for everybody. It can be restored from its page.",
            "Archive",
            { actions.send(Call.EditTask(task.id, TaskChange.Archived(true)), "Task archived") { if (page) go.leaveTask(task.id) } },
            onClosed,
        )
    }
    Sheet(task.title, onClosed) { close ->
        val after = { act: () -> Unit -> { close(); act() } }
        SheetRows {
            if (!page) {
                SheetRow("Open", end = task.key, onClick = after { go.task(task.id) })
                if (task.canEdit) {
                    SheetRow("Status", end = task.state.name, onClick = after { go.open(Over.Edit(task, Field.Status)) })
                    if (task.canPlan) SheetRow("Due", end = task.due?.let { dueAt(it, task.dueMinute, here) } ?: "No date", onClick = after { go.open(Over.Edit(task, Field.Due)) })
                    SheetRow("Assignee", end = task.assignee?.first ?: "Nobody", onClick = after { go.open(Over.Edit(task, Field.Assignee)) })
                    SheetRow("Sprint", onClick = after { go.open(Over.SprintOf(task)) })
                }
                if (task.canTrack) {
                    SheetRow(
                        if (timer != null) "Stop the timer" else "Start timer",
                        onClick = after { if (timer != null) actions.stopTimer(timer) else actions.startTimer(task.id) },
                    )
                }
            }
            if (task.canTrack) SheetRow("Log time", onClick = after { go.logTime(task.id) })
            if (page && task.canEdit && !archived) SheetRow("Link to another task", onClick = after { go.open(Over.Link(task, parent)) })
            if (page && !archived) SheetRow("Dates and links", onClick = after { go.open(Over.Dates(task.project.id, task.id)) })
            if (data != null && task.canEdit && !data.triage) SheetRow("Send to triage", onClick = after { actions.triage(task, TriageAction.Send) })
            // Whoever may add tasks may add labels, and save templates.
            if (data?.options?.canLabel == true) SheetRow("Save as template", onClick = after { actions.send(TriageCall.SaveTemplate(task.id), "Saved as a template") })
            SheetRow("Share in chat", onClick = after { go.open(Over.Share(task)) })
            if (!task.canEdit) return@SheetRows
            if (archived) {
                SheetRow("Restore task", onClick = after { actions.send(Call.EditTask(task.id, TaskChange.Archived(false)), "Task restored") })
            } else {
                SheetRow("Archive task", color = LoomisTheme.colors.bad.text) { asking = true }
            }
        }
    }
}

/** Changes one thing about a task. */
@Composable
internal fun EditSheet(task: Task, field: Field, onClosed: () -> Unit) {
    Watch(Screen.Task(task.id))
    val actions = LocalActions.current
    val here = LocalHere.current
    val today = here.today
    val open by actions.loomis.openTasks.collectAsStateWithLifecycle()
    val data = open[task.id]
    if (data == null) {
        LaunchedEffect(Unit) {
            delay(2000)
            onClosed()
        }
        return
    }
    val it = data.task
    // Labels are sent as a whole, so a quick second one builds on the first and not on what has arrived.
    var labels by remember { mutableStateOf<Set<String>?>(null) }
    val now = Draft(it.state.id, it.priority, it.assignee?.id, labels ?: it.labels.mapTo(LinkedHashSet()) { label -> label.id }, it.due, it.dueMinute, data.start, it.estimate, data.kind)
    fun label(all: Set<String>) {
        labels = all
        actions.send(Call.EditTask(it.id, TaskChange.Labels(all.toList())), task = it.id, failed = { labels = null })
    }
    var making by rememberSaveable { mutableStateOf(false) }
    if (making) return NewLabelSheet(it.project.id, data.options.labels.size, { id -> label(now.labels + id) }) { making = false }
    FieldPicker(field, data.options, today, now, { next ->
        if (next == now) return@FieldPicker
        val change = { change: TaskChange, said: String -> actions.send(Call.EditTask(it.id, change), said, it.id) }
        when (field) {
            Field.Status -> {
                val state = data.options.states.find { state -> state.id == next.state } ?: return@FieldPicker
                val said = if (state.category == StatusCategory.Done) "Done. Nice work" else "Moved to ${state.name}"
                actions.send(Call.MoveTask(it.id, state.id), said, it.id)
            }
            Field.Priority -> change(TaskChange.SetPriority(next.priority), "Priority changed")
            Field.Assignee -> {
                val person = data.options.people.find { person -> person.id == next.assignee }
                change(TaskChange.Assignee(next.assignee), if (person == null) "Nobody is on it now" else "Assigned to ${person.first}")
            }
            Field.Kind -> change(TaskChange.Kind(next.kind), "Type changed")
            Field.Labels -> label(next.labels)
            Field.Points -> change(TaskChange.Estimate(next.points), if (next.points == null) "Estimate removed" else "Estimated at ${points(next.points)}")
            Field.Start -> change(TaskChange.Start(next.start), if (next.start == null) "Start date removed" else "Starts ${dueDay(next.start, today).inside}")
            Field.Due -> {
                val day = next.due
                if (day != null && next.dueMinute != now.dueMinute) {
                    actions.setDueAt(it, day, next.dueMinute, here)
                } else {
                    actions.setDue(it, day, today)
                }
            }
        }
    }, { making = true }, onClosed)
}

/** A label for the tasks of [project], which has [count] so far: each takes the next colour. */
@Composable
internal fun NewLabelSheet(project: String, count: Int, onMade: (String) -> Unit, onClosed: () -> Unit) {
    val haptics = LocalHaptics.current
    val actions = LocalActions.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var name by rememberSaveable { mutableStateOf("") }
    val color = projectColors[count % projectColors.size].first
    Sheet("New label", onClosed) { close ->
        fun make() {
            if (name.isBlank()) return actions.refuse("Give the label a name first")
            sending.send(Call.MakeLabel(project, name.trim(), color)) { reply ->
                haptics.confirm()
                reply.read(String.serializer())?.let(onMade)
                close()
            }
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
        Form({ MainButton("Create label", ::make, enabled = !sending.busy) }) {
            Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                Dot(LoomisTheme.colors.chosen(color))
                Plain(name, { name = it }, "Bug, design, waiting", type(22f, Medium, -0.02f), Modifier.weight(1f).padding(vertical = 4.dp).focusRequester(focus), onDone = ::make)
            }
        }
    }
}
