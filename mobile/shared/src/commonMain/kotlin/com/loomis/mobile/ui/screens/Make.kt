package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.max
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.Draft
import com.loomis.mobile.ui.parts.Field
import com.loomis.mobile.ui.parts.FieldPicker
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Group
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.among
import com.loomis.mobile.ui.parts.clockTime
import com.loomis.mobile.ui.parts.hm
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.likelyDays
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.soft
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
import kotlin.math.min
import kotlinx.serialization.Serializable

/**
 * A new task as far as it is written. It outlives the sheet, so closing that by accident loses
 * nothing. Sheets get the state itself: a value handed down could arrive after the next letter.
 */
@Serializable
data class TaskDraft(val title: String = "", val details: String = "", val project: String? = null, val fields: Draft = Draft()) {
    private val isEmpty: Boolean get() = title.isBlank() && details.isBlank()

    /** Opened again from the project [start]: the words stay. A new one is yours and for today. */
    fun opened(start: String?, me: String, today: Int): TaskDraft = when {
        isEmpty -> TaskDraft(project = start ?: project, fields = Draft(assignee = me, due = today))
        start == null -> this
        else -> into(start)
    }

    /** Statuses and labels belong to a project. */
    fun into(next: String): TaskDraft = if (next == project) this else copy(project = next, fields = fields.copy(state = null, labels = emptySet()))
}

/** Time being written down, kept the same way. */
@Serializable
data class TimeDraft(val task: String? = null, val minutes: Int = 60, val day: Int? = null, val note: String = "")

/** What the plus button opens: a task to add, or time to write down. */
@Composable
internal fun MakeSheet(time: Boolean, task: MutableState<TaskDraft>, spent: MutableState<TimeDraft>, day: Int?, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val home by actions.loomis.home.collectAsStateWithLifecycle()
    val tracks = home?.canTrack != false
    val today = LocalHere.current.today
    var asked by rememberSaveable { mutableStateOf(time) }
    val timed = asked && tracks
    LaunchedEffect(Unit) { if (day != null && spent.value.day == null) spent.value = spent.value.copy(day = min(day, today)) }
    Sheet(if (timed) "Log time" else "New task", {
        spent.value = spent.value.copy(day = null)
        onClosed()
    }) { close ->
        if (tracks) Segments(listOf(false to "Task", true to "Time"), timed, { asked = it }, Modifier.padding(start = 20.dp, end = 20.dp, bottom = 18.dp))
        if (timed) LogTime(spent, close) else NewTask(task, close)
    }
}

@Composable
private fun ColumnScope.NewTask(kept: MutableState<TaskDraft>, close: () -> Unit) {
    Watch(Screen.Compose)
    var draft by kept
    val session = LocalSession.current
    val here = LocalHere.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val data by actions.loomis.compose.collectAsStateWithLifecycle()
    var more by rememberSaveable { mutableStateOf(false) }
    var field by rememberSaveable { mutableStateOf<Field?>(null) }
    var making by rememberSaveable { mutableStateOf(false) }
    val offer = data ?: return Loading()
    val chosen = offer.projects.find { it.project.id == draft.project } ?: offer.projects.firstOrNull()
        ?: return Quiet("There is no project you may add tasks to. Ask for a role that may, or make a project first.", Modifier.padding(start = 20.dp, end = 20.dp, bottom = 24.dp), 15f)
    val options = chosen.options
    val fields = draft.fields
    // Someone from another project is nobody in this one.
    val who = fields.assignee?.takeIf { id -> options.people.any { it.id == id } }
    val today = here.today

    fun set(next: Draft) {
        draft = draft.copy(project = chosen.project.id, fields = next)
    }

    fun create() {
        if (draft.title.isBlank()) return actions.refuse("Give the task a name first")
        val call = Call.CreateTask(
            project = chosen.project.id,
            title = draft.title.trim(),
            description = draft.details.trim(),
            state = fields.state,
            priority = fields.priority.takeIf { it != Priority.None },
            assignee = who,
            labels = fields.labels.toList(),
            due = fields.due.takeIf { options.canPlan },
            dueMinute = fields.dueMinute.takeIf { options.canPlan },
        )
        sending.send(call, "Task added") {
            haptics.confirm()
            draft = TaskDraft(project = chosen.project.id)
            close()
        }
    }

    Form({
        MainButton("Add task", ::create, enabled = !sending.busy)
    }) {
        Plain(draft.title, { draft = draft.copy(title = it) }, "What needs doing?", type(22f, Medium, -0.02f), Modifier.padding(vertical = 4.dp), onDone = ::create)
        Group("Project") {
            offer.projects.forEach { (project) ->
                ChipButton(project.name, project.id == chosen.project.id, { draft = draft.copy(project = chosen.project.id).into(project.id) }, color = LoomisTheme.colors.chosen(project.color))
            }
        }
        if (options.canPlan) Group("Due") {
            val days = likelyDays(today).filter { it.second != today + 14 }
            days.forEach { (name, day) -> ChipButton(name, fields.due == day, { set(fields.copy(due = day)) }) }
            val other = fields.due?.takeIf { day -> days.none { it.second == day } }
            ChipButton(other?.let { shortDay(it, today) } ?: "Another date", other != null, { field = Field.Due })
            ChipButton("No date", fields.due == null, { set(fields.copy(due = null, dueMinute = null)) })
            val minute = fields.dueMinute
            ChipButton(minute?.let { clockTime(it, LocalHere.current.fullDay) } ?: "Add a time", minute != null, { field = Field.Due })
        }
        Group("Who") {
            val me = session.me.id
            options.people.sortedByDescending { it.id == me }.forEach { person ->
                ChipButton(if (person.id == me) "Me" else person.among(options.people), who == person.id, { set(fields.copy(assignee = person.id)) })
            }
            ChipButton("Nobody", who == null, { set(fields.copy(assignee = null)) })
        }
        if (more) {
            Group("How urgent") {
                Priority.entries.forEach { ChipButton(if (it == Priority.None) "Not said" else it.label, fields.priority == it, { set(fields.copy(priority = it)) }) }
            }
            Group("Status and labels") {
                val state = options.states.find { it.id == fields.state }
                ChipButton(state?.name ?: "Status", state != null, { field = Field.Status })
                val labels = options.labels.filter { it.id in fields.labels }
                if (options.labels.isNotEmpty()) ChipButton(labels.joinToString { it.name }.ifEmpty { "Labels" }, labels.isNotEmpty(), { field = Field.Labels })
            }
            Plain(
                draft.details,
                { draft = draft.copy(details = it) },
                "Add details",
                type(16f),
                Modifier.soft(),
            )
        } else {
            TextAction("Add urgency, labels or details", { more = true }, Modifier.offset(x = (-12).dp))
        }
    }
    if (making) return NewLabelSheet(chosen.project.id, options.labels.size, { set(fields.copy(labels = fields.labels + it)) }) { making = false }
    field?.let { FieldPicker(it, options, today, fields, ::set, { making = true }) { field = null } }
}

@Composable
private fun ColumnScope.LogTime(kept: MutableState<TimeDraft>, close: () -> Unit) {
    Watch(Screen.Tasks)
    var draft by kept
    val here = LocalHere.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val data by actions.loomis.tasks.collectAsStateWithLifecycle()
    val opened by actions.loomis.openTasks.collectAsStateWithLifecycle()
    var dating by rememberSaveable { mutableStateOf(false) }
    // The one it was opened from stands first, also when it is someone else's.
    val first = remember { draft.task }
    first?.let { Watch(Screen.Task(it)) }
    val mine = data?.groups.orEmpty().flatMap { it.tasks }.filter { it.canTrack }
    val from = opened[first]?.task ?: mine.find { it.id == first }
    val tasks = listOfNotNull(from) + mine.filter { it.id != from?.id }
    // While the task it was opened from is on its way nothing is chosen: the time must not land on another.
    val task = if (draft.task == null) tasks.firstOrNull() else tasks.find { it.id == draft.task }
    val day = draft.day ?: here.today

    Form({
        MainButton("Log ${hm(draft.minutes)}", {
            if (task != null) {
                sending.send(Call.LogMinutes(task.id, draft.minutes, day, draft.note.trim()), "${hm(draft.minutes)} logged on ${task.key}") {
                    haptics.confirm()
                    draft = TimeDraft()
                    close()
                }
            }
        }, enabled = task != null && !sending.busy)
    }) {
        Stepper(draft.minutes) { draft = draft.copy(minutes = it) }
        if (tasks.isEmpty()) {
            if (data == null || first != null) Loading() else Quiet("You have no open task to log time on. Open a task and log it from there.", size = 15f)
        } else {
            Group("Task") {
                tasks.forEach { ChipButton(it.title, it.id == task?.id, { draft = draft.copy(task = it.id) }, Modifier.widthIn(max = 280.dp), LoomisTheme.colors.chosen(it.project.color)) }
            }
        }
        Group("Quick amounts") {
            listOf(30, 60, 120, 240).forEach { ChipButton(hm(it), draft.minutes == it, { draft = draft.copy(minutes = it) }) }
        }
        Group("Day") {
            ChipButton("Today", day == here.today, { draft = draft.copy(day = here.today) })
            ChipButton("Yesterday", day == here.today - 1, { draft = draft.copy(day = here.today - 1) })
            val other = day.takeIf { it < here.today - 1 }
            ChipButton(other?.let { shortDay(it, here.today) } ?: "Another day", other != null, { dating = true })
        }
        Plain(
            draft.note,
            { draft = draft.copy(note = it) },
            "Add a note",
            type(16f),
            Modifier.soft(),
        )
    }
    if (dating) DaySheet("Which day?", day, here.today, { draft = draft.copy(day = it) }, { dating = false }, past = true)
}
