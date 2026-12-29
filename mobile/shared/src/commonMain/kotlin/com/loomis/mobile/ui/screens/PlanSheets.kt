package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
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
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Reply
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.TaskChange
import com.loomis.mobile.ui.model.Plan
import com.loomis.mobile.ui.model.PlanRef
import com.loomis.mobile.ui.model.PlansData
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.DayTile
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.StatusMark
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.planDay
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.soft
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.builtins.serializer

private val Task.open: Boolean get() = state.category != StatusCategory.Done && state.category != StatusCategory.Canceled

private fun PlanKind.change(id: String?): TaskChange = if (this == PlanKind.Release) TaskChange.Release(id) else TaskChange.Milestone(id)

private enum class PlanStep { Edit, Add, Ship, Remove }

/** One milestone or release: how it stands, its tasks, and what can be done with it. */
@Composable
internal fun PlanSheet(project: String, id: String, onClosed: () -> Unit) {
    Watch(Screen.Plans(project))
    val open by LocalActions.current.loomis.openPlans.collectAsStateWithLifecycle()
    val data = open[project]
    val plan = data?.run { milestones + releases }?.find { it.id == id }
    var step by rememberSaveable { mutableStateOf<PlanStep?>(null) }
    if (data == null || plan == null) return LaunchedEffect(Unit) { onClosed() }
    val kind = if (plan in data.releases) PlanKind.Release else PlanKind.Milestone
    val back = { step = null }
    when (step) {
        null -> PlanFacts(data, plan, kind, { step = it }, onClosed)
        PlanStep.Edit -> EditPlanSheet(plan, kind, back)
        PlanStep.Add -> AddTasksSheet(data, plan, kind, back)
        PlanStep.Ship -> ShipSheet(data, plan, back)
        PlanStep.Remove -> RemovePlan(plan, kind, back, onClosed)
    }
}

@Composable
private fun PlanFacts(data: PlansData, plan: Plan, kind: PlanKind, onStep: (PlanStep) -> Unit, onClosed: () -> Unit) {
    val go = LocalGo.current
    Sheet(plan.name, onClosed) { close ->
        Row(Modifier.padding(start = 22.dp, end = 10.dp, bottom = 14.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            PlanRing(plan)
            Column(Modifier.weight(1f)) { PlanLines(plan, data.today) }
            if (data.canPlan) {
                Row {
                    IconAction(Icons.Pencil, "Edit ${kind.one}", { onStep(PlanStep.Edit) }, size = 21.dp)
                    IconAction(Icons.Bin, "Remove ${kind.one}", { onStep(PlanStep.Remove) }, size = 21.dp)
                }
            }
        }
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(start = 10.dp, end = 10.dp, bottom = 22.dp)) {
            if (plan.about.isNotEmpty()) item { Text(plan.about, Modifier.padding(start = 12.dp, end = 12.dp, bottom = 14.dp), LoomisTheme.colors.text2, style = type(15.5f, line = 1.5f)) }
            if (data.canPlan) item { PlanActs(plan, kind, onStep) }
            if (kind == PlanKind.Milestone) item { SheetRow("Dates and links", "What it waits for, and whether it may move", mark = { Icon(Icons.Calendar, null, Modifier.size(22.dp)) }) { go.open(Over.Dates(data.project.id, plan.id)); close() } }
            items(plan.tasks, key = { it.id }) { task ->
                SheetRow(task.title, listOfNotNull(task.key, task.state.name.lowercase(), task.assignee?.name).joinToString(), mark = { StatusMark(task.state, size = 22.dp) }) {
                    close()
                    go.task(task.id)
                }
            }
            if (plan.tasks.isEmpty() && plan.released == null) item { Quiet("Nothing is in this ${kind.one} yet. Any task can be put in it from its own page too.", Modifier.padding(horizontal = 12.dp, vertical = 6.dp), 15f) }
        }
    }
}

/** What moves it on: more tasks, and for a release its day out. */
@Composable
private fun PlanActs(plan: Plan, kind: PlanKind, onStep: (PlanStep) -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    fun ship() {
        if (plan.tasks.any { it.open }) return onStep(PlanStep.Ship)
        haptics.confirm()
        actions.send(Call.Ship(plan.id, plan.id), "${plan.name} is released")
    }
    // With large text the two do not fit side by side.
    FlowRow(
        Modifier.padding(start = 10.dp, end = 10.dp, bottom = 12.dp),
        Arrangement.spacedBy(8.dp),
        Arrangement.spacedBy(8.dp),
        maxItemsInEachRow = if (LocalDensity.current.fontScale > 1.15f) 1 else 2,
    ) {
        if (plan.released != null) {
            WideButton("Not released after all", { actions.send(Call.Unship(plan.id), "${plan.name} is planned again") })
            return@FlowRow
        }
        WideButton("Add tasks", { onStep(PlanStep.Add) }, Modifier.weight(1f), icon = Icons.Plus)
        if (kind == PlanKind.Release) WideButton("Mark as released", ::ship, Modifier.weight(1f))
    }
}

@Composable
private fun RemovePlan(plan: Plan, kind: PlanKind, onKept: () -> Unit, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    var sure by remember { mutableStateOf(false) }
    val tasks = when (plan.tasks.size) {
        0 -> "It has no tasks."
        1 -> "Its task stays in the project, without it."
        else -> "Its ${plan.tasks.size} tasks stay in the project, without it."
    }
    Confirm("Remove ${plan.name}?", "The ${kind.one} goes away for everyone. $tasks", "Remove", {
        sure = true
        haptics.reject()
        actions.send(Call.RemovePlan(plan.id), "${plan.name} removed")
    }, { if (sure) onClosed() else onKept() })
}

/** The open tasks of the project to tick. Each is put in, or taken out, as it is pressed. */
@Composable
private fun AddTasksSheet(data: PlansData, plan: Plan, kind: PlanKind, onClosed: () -> Unit) {
    Watch(Screen.Project(data.project.id))
    val actions = LocalActions.current
    val open by actions.loomis.openProjects.collectAsStateWithLifecycle()
    val inside = plan.tasks.mapTo(HashSet()) { it.id }
    val others = data.of(kind).filter { it.id != plan.id }.flatMap { other -> other.tasks.map { it.id to other.name } }.toMap()
    val tasks = open[data.project.id]?.columns.orEmpty().flatMap { it.tasks }.filter { it.open && it.canEdit }
    Picker(
        "Tasks in ${plan.name}",
        tasks.map { task -> Option(task.id, task.title, listOfNotNull(task.key, others[task.id]?.let { "in $it" }).joinToString()) { StatusMark(task.state, size = 22.dp) } },
        inside,
        { id -> actions.send(Call.EditTask(id, kind.change(plan.id.takeIf { id !in inside })), task = id) },
        onClosed,
        several = true,
    )
}

/** Where the unfinished tasks of a release go as it is marked as released: it keeps them, another takes them, or none has them. */
@Composable
private fun ShipSheet(data: PlansData, plan: Plan, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val left = plan.tasks.count { it.open }
    val them = if (left == 1) "it" else "them"
    val next = data.releases.filter { it.id != plan.id && it.released == null }
    val ways = next.map { it.id to "Move $them to ${it.name}" } + (plan.id to "Leave $them in ${plan.name}") + (null to "Take $them out of the release")
    var rest by rememberSaveable { mutableStateOf(ways.first().first) }
    Sheet(if (left == 1) "1 task is not done. Where does it go?" else "$left tasks are not done. Where do they go?", onClosed) { close ->
        Form({
            MainButton("Mark as released", {
                haptics.confirm()
                actions.send(Call.Ship(plan.id, rest), "${plan.name} is released")
                close()
            })
        }) {
            Column {
                ways.forEach { (to, text) ->
                    SheetRow(text, chosen = to == rest) {
                        haptics.tick()
                        rest = to
                    }
                }
            }
        }
    }
}

/** What is written about a milestone or a release. */
private class PlanWords(val name: String, val about: String, val day: Int?)

/** A new milestone or release, for the task [into] when that asked for it. */
@Composable
internal fun NewPlanSheet(project: String, kind: PlanKind, into: Task?, onClosed: () -> Unit) {
    val actions = LocalActions.current
    PlanForm("New ${kind.one}", "Create ${kind.one}", kind, null, { Call.MakePlan(project, kind == PlanKind.Release, it.name, it.about, it.day) }, onClosed) { words, reply ->
        val id = reply.read(String.serializer())
        if (into == null || id == null) actions.say("${words.name} added", reply.undo)
        else actions.send(Call.EditTask(into.id, kind.change(id)), "${into.key} is in ${words.name}", into.id)
    }
}

@Composable
private fun EditPlanSheet(plan: Plan, kind: PlanKind, onClosed: () -> Unit) {
    val actions = LocalActions.current
    PlanForm("Edit ${kind.one}", "Save", kind, plan, { Call.EditPlan(plan.id, it.name, it.about, it.day) }, onClosed) { _, reply -> actions.say("Saved", reply.undo) }
}

@Composable
private fun PlanForm(title: String, verb: String, kind: PlanKind, plan: Plan?, call: (PlanWords) -> Call, onClosed: () -> Unit, onSaved: (PlanWords, Reply) -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var name by rememberSaveable { mutableStateOf(plan?.name.orEmpty()) }
    var about by rememberSaveable { mutableStateOf(plan?.about.orEmpty()) }
    var day by rememberSaveable { mutableStateOf(plan?.day) }
    var saved by remember { mutableStateOf(false) }
    var dating by rememberSaveable { mutableStateOf(false) }
    // Written against what it was when the sheet opened: someone else may change it meanwhile.
    val was = remember { Triple(name, about, day) }
    Written({ !saved && Triple(name, about, day) != was }, onClosed) { closed ->
        Sheet(title, closed) { close ->
            fun save() {
                if (name.isBlank()) return actions.refuse("Give the ${kind.one} a name first")
                val words = PlanWords(name.trim(), about.trim(), day)
                sending.send(call(words)) {
                    haptics.confirm()
                    saved = true
                    close()
                    onSaved(words, it)
                }
            }
            if (plan == null) LaunchedEffect(Unit) { focus.requestFocus() }
            Form({ MainButton(verb, ::save, enabled = !sending.busy) }) {
                Plain(name, { name = it }, kind.example, type(22f, Medium, -0.02f), Modifier.padding(vertical = 4.dp).focusRequester(focus), onDone = ::save)
                Plain(about, { about = it }, "Description (optional)", type(16f), Modifier.soft())
                DayTile(if (kind == PlanKind.Release) "Release date" else "Target date", day?.let { planDay(it, LocalHere.current.today) } ?: "No date") { dating = true }
            }
        }
        if (dating) DaySheet(if (kind == PlanKind.Release) "When does it go out?" else "When should it be reached?", day, LocalHere.current.today, { day = it }, { dating = false })
    }
}

/** Which milestone or release a task is in: another, none, or a new one from whoever may make it. */
@Composable
internal fun PlanPicker(task: Task, kind: PlanKind, onClosed: () -> Unit) {
    Watch(Screen.Task(task.id))
    Watch(Screen.Plans(task.project.id))
    val go = LocalGo.current
    val actions = LocalActions.current
    val today = LocalHere.current.today
    val open by actions.loomis.openTasks.collectAsStateWithLifecycle()
    val plans by actions.loomis.openPlans.collectAsStateWithLifecycle()
    val data = open[task.id] ?: return
    val release = kind == PlanKind.Release
    val now = if (release) data.release else data.milestone
    val offered = if (release) data.options.releases else data.options.milestones
    // One that is out already is offered no more, but the task can still be in it.
    val all = listOfNotNull(now).filter { one -> offered.none { it.id == one.id } } + offered
    Picker(
        "Which ${kind.one}?",
        all.map { Option<String?>(it.id, it.name, it.day?.let { day -> planDay(day, today) }) { PlanMark(kind) } } + Option(null, "None") { PlanMark(null) },
        setOf(now?.id),
        { id -> if (id != now?.id) actions.send(Call.EditTask(task.id, kind.change(id)), said(task, all.find { it.id == id }, now), task.id) },
        onClosed,
        foot = { close ->
            if (plans[task.project.id]?.canPlan == true) {
                SheetRow("New ${kind.one}", mark = { Icon(Icons.Plus, null, Modifier.size(20.dp)) }) {
                    close()
                    go.open(Over.NewPlan(task.project.id, kind, task))
                }
            } else if (all.isEmpty()) {
                Quiet("This project has no ${kind.many.lowercase()} yet.", Modifier.padding(12.dp), 15f)
            }
        },
    )
}

private fun said(task: Task, to: PlanRef?, from: PlanRef?): String = if (to != null) "${task.key} is in ${to.name}" else "${task.key} is no longer in ${from?.name}"

@Composable
private fun PlanMark(kind: PlanKind?) = Icon(kind?.icon ?: Icons.Close, null, Modifier.size(20.dp), tint = LoomisTheme.colors.quiet)
