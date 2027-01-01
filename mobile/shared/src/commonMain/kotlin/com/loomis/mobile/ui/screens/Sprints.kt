package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.TaskChange
import com.loomis.mobile.ui.model.Burn
import com.loomis.mobile.ui.model.Load
import com.loomis.mobile.ui.model.PastSprint
import com.loomis.mobile.ui.model.Sprint
import com.loomis.mobile.ui.model.SprintsData
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TaskKind
import com.loomis.mobile.ui.model.WaitingOrder
import com.loomis.mobile.ui.model.WaitingTask
import com.loomis.mobile.ui.model.Work
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChartCard
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.ColumnChart
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Layer
import com.loomis.mobile.ui.parts.Line
import com.loomis.mobile.ui.parts.LineChart
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.Number
import com.loomis.mobile.ui.parts.NumberGrid
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.civil
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.marksOf
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.parts.rememberWeek
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.urgency
import com.loomis.mobile.ui.theme.DoneGreen
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlin.math.abs
import kotlin.math.roundToLong

/** So many tasks of the running sprint stand on its page at first. */
private const val FEW = 8

/** Which kinds of work the backlog shows. */
private enum class WorkKind(val title: String, val kinds: Set<TaskKind>) {
    All("All", TaskKind.entries.toSet()),
    Features("Features", setOf(TaskKind.Feature, TaskKind.Improvement)),
    Bugs("Bugs", setOf(TaskKind.Bug)),
    Chores("Chores", setOf(TaskKind.Task)),
}

internal val WaitingOrder.title: String
    get() = when (this) {
        WaitingOrder.Yours -> "Your order"
        WaitingOrder.Priority -> "Priority"
        WaitingOrder.Smallest -> "Smallest first"
        WaitingOrder.Newest -> "Newest"
    }

/** "Dec 7 – 20", or "Dec 21 – Jan 3" across months. */
internal fun sprintDays(starts: Int, ends: Int): String {
    val (year, month) = civil(starts)
    val (lastYear, lastMonth, last) = civil(ends)
    return "${shortDay(starts, starts)} – ${if (year == lastYear && month == lastMonth) last.toString() else shortDay(ends, ends)}"
}

internal fun daysLeft(ends: Int, today: Int): String = when (val left = ends - today) {
    0 -> "Last day"
    else -> if (left > 0) "${count(left, "day")} left" else "${count(-left, "day")} over"
}

/** "12 points" or "3 tasks", whichever the work is measured in. */
internal fun Work.amount(n: Int): String = count(n, if (points) "point" else "task")

internal fun tenths(n: Int): String = abs(n).let { if (it % 10 == 0) "${it / 10}" else "${it / 10}.${it % 10}" }

internal fun paceWords(burn: Burn, points: Boolean): String = when {
    burn.behindTenths == 0 -> "On pace"
    else -> "${tenths(burn.behindTenths)} ${if (points) "pts" else "tasks"} ${if (burn.behindTenths > 0) "behind" else "ahead"}"
}

internal fun scopeWords(burn: Burn): String = when (val more = burn.now - burn.first) {
    0 -> "No change"
    else -> "${if (more > 0) "+" else "−"}${abs(more)} since start"
}

/** The sprints of a project, the running one in full, or its [backlog]: what waits for one. */
@Composable
internal fun SprintsPage(project: String, backlog: Boolean) {
    var order by rememberSaveable { mutableStateOf(WaitingOrder.Yours) }
    var kind by rememberSaveable { mutableStateOf(WorkKind.All) }
    // The running one is on its own page already.
    var folded by rememberSaveable { mutableStateOf(true) }
    var whole by rememberSaveable { mutableStateOf(false) }
    Watch(Screen.Sprints(project, order))
    val open by LocalActions.current.loomis.openSprints.collectAsStateWithLifecycle()
    val data = open[project]
    val sheets = remember { Sheets<SprintOver>() }
    val go = LocalGo.current
    val actions = LocalActions.current
    val new = adding(Tab.Tasks)
    ProjectBody(project, if (backlog) ProjectPage.Backlog else ProjectPage.Sprints, data != null, new) {
        if (data == null) return@ProjectBody
        val act = SprintActs(data, sheets, go, actions)
        if (backlog) {
            planned(act, folded) { folded = !folded }
            waiting(act, kind, { kind = it }, order)
        } else {
            active(act, whole) { whole = true }
            upcoming(act)
            past(data)
        }
    }
    if (data != null) SprintSheets(data, sheets, order, { order = it }) { if (!backlog) go.turn(ProjectPage.Backlog, project) }
}

/** What the rows and buttons of the page do. */
private class SprintActs(val data: SprintsData, val sheets: Sheets<SprintOver>, val go: Go, val actions: Actions) {
    fun create() = actions.send(Call.MakeSprint(data.project.id), "New sprint from ${shortDay(data.starts, data.today)} to ${shortDay(data.ends, data.today)}")

    fun plan(task: Task, into: Sprint) = actions.send(Call.EditTask(task.id, TaskChange.Sprint(into.id)), "${task.key} planned in ${into.name}", task.id)

    fun putBack(task: Task) = actions.send(Call.EditTask(task.id, TaskChange.Sprint(null)), "${task.key} moved back to the backlog", task.id)
}

/** The running sprint. Of its tasks the first few stand there until the [whole] list is asked for, so that what follows is found. */
private fun LazyListScope.active(act: SprintActs, whole: Boolean, onWhole: () -> Unit) {
    val data = act.data
    val sprint = data.open.find { it.running } ?: return item("none") { NoSprint(act) }
    item("sprint") { SprintHead(sprint, act) }
    item("figures") { Figures(sprint, data.today) }
    sprint.burn?.takeIf { it.days.size > 1 }?.let { burn -> item("burn") { Burndown(sprint, burn) } }
    item("tasks") { Heading("Tasks", Modifier.arrives().padding(start = 4.dp, top = 24.dp, bottom = 8.dp), sprint.tasks.size) }
    val some = if (whole || sprint.tasks.size <= FEW + 2) sprint.tasks else sprint.tasks.take(FEW)
    itemsIndexed(some, key = { _, one -> one.id }) { at, task -> PanelRow(at, some.size, moves().arrives()) { TaskLine(task, act) } }
    if (some.size < sprint.tasks.size) item("whole") { WideButton("Show all ${sprint.tasks.size}", onWhole, moves().padding(top = 10.dp)) }
    if (sprint.tasks.isEmpty()) item("no tasks") { Quiet("Nothing is planned in it yet. Put tasks in it from the backlog.", Modifier.padding(horizontal = 4.dp), 14.5f) }
    if (sprint.load.isEmpty()) return
    item("team") { Heading("Team", Modifier.arrives().padding(start = 4.dp, top = 24.dp, bottom = 8.dp)) }
    itemsIndexed(sprint.load, key = { _, one -> "load ${one.person.id}" }) { at, load -> PanelRow(at, sprint.load.size, Modifier.arrives()) { LoadRow(load) } }
}

/** The sprints that are planned for later. */
private fun LazyListScope.upcoming(act: SprintActs) {
    val data = act.data
    val later = data.open.filter { !it.running }
    if (later.isNotEmpty()) item("upcoming") { Heading("Upcoming", Modifier.arrives().padding(start = 4.dp, top = 24.dp, bottom = 8.dp), later.size) }
    itemsIndexed(later, key = { _, one -> one.id }) { at, sprint ->
        PanelRow(at, later.size, moves().arrives()) {
            LinkRow(sprint.name, "${sprintDays(sprint.starts, sprint.ends)}, ${sprint.work.amount(sprint.work.all)}", {
                if (data.canManage) act.sheets.show(SprintOver.Menu(sprint.id)) else act.go.turn(ProjectPage.Backlog, data.project.id)
            }) { Tile(Icons.Sprint) }
        }
    }
    // Without any sprint the page asks for one already.
    if (data.canManage && data.open.isNotEmpty()) item("create") { WideButton("Create sprint", { act.create() }, Modifier.arrives().padding(top = if (later.isEmpty()) 24.dp else 12.dp), icon = Icons.Plus) }
}

/** What to do while no sprint runs. */
@Composable
private fun NoSprint(act: SprintActs) {
    val data = act.data
    val next = data.open.firstOrNull()
    when {
        next != null && data.canManage -> Message(Icons.Sprint, "No sprint is running", "${next.name} is planned for ${sprintDays(next.starts, next.ends)}.", action = "Start sprint") { act.sheets.show(SprintOver.Start(next.id)) }
        next != null -> Message(Icons.Sprint, "No sprint is running", "${next.name} is planned for ${sprintDays(next.starts, next.ends)}.")
        data.canManage -> Message(Icons.Sprint, "No sprint is running", "A sprint is two weeks of work picked from the backlog. Create one to begin.", action = "Create sprint") { act.create() }
        else -> Message(Icons.Sprint, "No sprint is running", "Project leads create them.")
    }
}

@Composable
private fun SprintHead(sprint: Sprint, act: SprintActs) = Column(Modifier.arrives().padding(bottom = 16.dp), Arrangement.spacedBy(12.dp)) {
    Row(Modifier.padding(start = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(sprint.name, Modifier.semantics { heading() }, style = type(20f, Strong, -0.02f, 1.25f))
            Quiet("${sprintDays(sprint.starts, sprint.ends)}, ${daysLeft(sprint.ends, act.data.today).replaceFirstChar { it.lowercase() }}")
        }
        if (act.data.canManage) IconAction(Icons.More, "Change ${sprint.name}", { act.sheets.show(SprintOver.Menu(sprint.id)) })
    }
    if (sprint.goal.isNotEmpty()) Text("Goal: ${sprint.goal}", Modifier.padding(horizontal = 4.dp), color = LoomisTheme.colors.text2, style = type(15.5f, line = 1.45f))
    if (act.data.canManage) WideButton("Complete sprint", { act.sheets.show(SprintOver.Complete(sprint.id)) }, icon = Icons.Check)
}

/** How far a sprint has come, how much of its time is gone, how fast it goes, and what was added to it. */
@Composable
private fun Figures(sprint: Sprint, today: Int) {
    val colors = LoomisTheme.colors
    val work = sprint.work
    val burn = sprint.burn
    val unknown = "Not known yet"
    val behind = burn != null && burn.behindTenths > 0
    NumberGrid(
        listOf(
            Number("Finished", "${work.percent}%", "${work.done} of ${work.amount(work.all)}", part = work.percent / 100f, bar = DoneGreen),
            Number("Time", "Day ${sprint.day} of ${sprint.length}", daysLeft(sprint.ends, today), part = sprint.day.toFloat() / sprint.length.coerceAtLeast(1), bar = colors.accent),
            Number("Pace", if (burn == null) "–" else paceWords(burn, work.points), if (burn == null) unknown else "Ideal is ${tenths(burn.idealTenths)} left", if (behind) colors.warn.text else null),
            Number("Scope", work.amount(burn?.now ?: work.all), if (burn == null) unknown else scopeWords(burn)),
        ),
        Modifier.arrives(),
    )
}

/** What was left on each day, beside the straight line down to nothing on the last one. */
@Composable
private fun Burndown(sprint: Sprint, burn: Burn) {
    val colors = LoomisTheme.colors
    val days = (sprint.starts..maxOf(sprint.ends, sprint.starts + 1)).toList()
    val left = burn.days.associate { it.day to it.left }
    val names = days.map { shortDay(it, sprint.starts) }
    val ideal = days.indices.map { (burn.first * 10.0 * (days.lastIndex - it) / days.lastIndex).roundToLong() }
    val read = rememberWeek(days, days.indexOf(burn.days.last().day).coerceAtLeast(0))
    val lines = listOf(
        Line("Left", colors.accent, days.map { left[it]?.times(10L) }, days.map { day -> left[day]?.let(sprint.work::amount) ?: "–" }),
        Line("Ideal", colors.quiet, ideal, ideal.map { tenths(it.toInt()) }, plan = true),
    )
    // Five days are named, however long the sprint is.
    val every = (days.lastIndex / 4).coerceAtLeast(1)
    ChartCard("Work left", names[read.at], names, lines.map { Triple(it.name, it.color, it.shown) }, read, Modifier.arrives().padding(top = 24.dp)) {
        LineChart(lines, names, names.mapIndexed { i, name -> if (i % every == 0) name else "" }, read)
    }
}

@Composable
private fun LoadRow(load: Load) = Row(
    Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.parted(60.dp).heightIn(min = 58.dp).padding(horizontal = 14.dp, vertical = 10.dp),
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
) {
    Avatar(load.person, size = 32.dp)
    Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(load.person.name, Modifier.weight(1f), style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Quiet("${load.work.done} of ${load.work.amount(load.work.all)}", size = 13.5f)
        }
        Meter(load.work.percent / 100f, if (load.work.percent == 100) DoneGreen else LoomisTheme.colors.accent, Modifier.fillMaxWidth())
    }
}

/** A task with its key and size, and at its end what plans it or puts it back. */
@Composable
private fun TaskLine(task: Task, act: SprintActs, end: (@Composable () -> Unit)? = null) = Row(Modifier.urgency(task, act.actions.finishing[task.id] ?: (task.state.category == StatusCategory.Done)), verticalAlignment = Alignment.CenterVertically) {
    Box(Modifier.weight(1f)) {
        TaskRow(task, act.data.today, { act.go.task(task.id) }, { act.go.open(Over.Menu(task)) }, about = listOfNotNull(task.key, task.estimate?.let { count(it, "point") }, task.assignee?.name).joinToString())
    }
    end?.invoke()
}

/** The sprints a task can be planned in, each with what is in it. */
private fun LazyListScope.planned(act: SprintActs, folded: Boolean, onFold: () -> Unit) {
    act.data.open.forEach { sprint ->
        item("sprint ${sprint.id}") { GroupTop(sprint, act, moves()) }
        val fold = sprint.running && sprint.tasks.isNotEmpty()
        if (fold) item("fold") { TextAction(if (folded) "Show its tasks" else "Hide its tasks", onFold, moves()) }
        if (!fold || !folded) {
            itemsIndexed(sprint.tasks, key = { _, one -> one.id }) { at, task ->
                PanelRow(at, sprint.tasks.size, moves().arrives()) {
                    TaskLine(task, act) {
                        if (task.canEdit && task.state.category != StatusCategory.Done) IconAction(Icons.Minus, "Move ${task.key} back to the backlog", { act.putBack(task) }, size = 20.dp, tint = LoomisTheme.colors.quiet)
                    }
                }
            }
        }
        item("end ${sprint.id}") {
            if (sprint.tasks.isEmpty()) Quiet("Nothing is planned in it yet.", Modifier.padding(horizontal = 4.dp), 14.5f)
            Spacer(Modifier.height(24.dp))
        }
    }
    if (act.data.canManage) item("create") { WideButton("Create sprint", { act.create() }, Modifier.padding(bottom = 24.dp), icon = Icons.Plus) }
}

private fun LazyListScope.waiting(act: SprintActs, kind: WorkKind, onKind: (WorkKind) -> Unit, order: WaitingOrder) {
    val data = act.data
    val target = data.open.find { it.id == data.target }
    val shown = data.backlog.filter { it.kind in kind.kinds }
    item("backlog") { BacklogTop(shown, act, kind, onKind, order) }
    itemsIndexed(shown, key = { _, one -> one.task.id }) { at, waiting ->
        PanelRow(at, shown.size, moves().arrives()) {
            TaskLine(waiting.task, act) {
                if (target != null && waiting.task.canEdit) IconAction(Icons.Plus, "Plan ${waiting.task.key} in ${target.name}", { act.plan(waiting.task, target) }, size = 20.dp, tint = LoomisTheme.colors.link)
            }
        }
    }
    if (shown.isEmpty()) item("nothing") { Quiet(if (kind == WorkKind.All) "Nothing waits. Ideas and tasks for later go here." else "No ${kind.title.lowercase()} wait.", Modifier.padding(horizontal = 4.dp), 14.5f) }
}

/** A sprint above its tasks on the backlog: when it is, how full it is, and what can be done with it. */
@Composable
private fun GroupTop(sprint: Sprint, act: SprintActs, modifier: Modifier) = Column(modifier.padding(start = 4.dp, bottom = 8.dp)) {
    val data = act.data
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Heading(sprint.name, count = sprint.tasks.size.takeIf { it > 0 })
            Quiet((if (sprint.running) "Active, " else "Upcoming, ") + sprintDays(sprint.starts, sprint.ends), size = 13.5f)
        }
        if (data.canManage) IconAction(Icons.More, "Change ${sprint.name}", { act.sheets.show(SprintOver.Menu(sprint.id)) })
    }
    val work = sprint.work
    if (work.all == 0) return@Column
    val filled = if (sprint.running) "${work.done} of ${work.amount(work.all)} done" else listOfNotNull(work.amount(work.all), data.usual?.takeIf { work.points && sprint.over == null }?.let { "of the $it the team usually finishes" }).joinToString(" ")
    Quiet(filled, size = 13.5f)
    if (sprint.over != null) Quiet("${sprint.over} more than the ${count(data.usual ?: 0, "point")} the team usually finishes", size = 13.5f, color = LoomisTheme.colors.warn.text)
}

@Composable
private fun BacklogTop(shown: List<WaitingTask>, act: SprintActs, kind: WorkKind, onKind: (WorkKind) -> Unit, order: WaitingOrder) = Column(Modifier.arrives().padding(bottom = 12.dp), Arrangement.spacedBy(6.dp)) {
    Row(Modifier.padding(start = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Heading("Backlog", Modifier.weight(1f), shown.size)
        TextAction(order.title, { act.sheets.show(SprintOver.Order) })
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        WorkKind.entries.forEach { ChipButton(it.title, it == kind, { onKind(it) }) }
    }
}

/** How the ended ones went. */
private fun LazyListScope.past(data: SprintsData) {
    if (data.past.isEmpty()) return
    velocity(data.past).takeIf { it.size > 1 }?.let { some -> item("velocity") { Velocity(some, data) } }
    item("completed") { Heading("Completed", Modifier.arrives().padding(start = 4.dp, top = 24.dp, bottom = 8.dp), data.past.size) }
    itemsIndexed(data.past, key = { _, one -> one.id }) { at, sprint -> PanelRow(at, data.past.size, Modifier.arrives()) { PastRow(sprint) } }
}

/** The ended sprints that can stand beside each other, oldest first: those measured as the last one was. */
internal fun velocity(past: List<PastSprint>): List<PastSprint> = past.filter { it.work.points == past.first().work.points }.take(8).reversed()

/** What each of [some] sprints finished, beside what the team usually does. */
@Composable
private fun Velocity(some: List<PastSprint>, data: SprintsData) {
    val colors = LoomisTheme.colors
    val at = rememberWeek(some.map { it.starts })
    val names = some.map { it.name }
    val done = Layer("Finished", colors.accent, some.map { it.work.done.toLong() }, some.map { it.work.amount(it.work.done) })
    val usual = data.usual?.takeIf { some.first().work.points }
    ChartCard("Velocity", usual?.let { "${count(it, "point")} in a usual sprint" } ?: names[at.at], names, listOf(Triple(done.name, done.color, done.shown)), at, Modifier.arrives().padding(top = 24.dp)) {
        ColumnChart(listOf(done), names, marksOf(some.map { it.starts }, data.today), at, goal = usual?.toLong())
    }
}

@Composable
private fun PastRow(sprint: PastSprint) {
    val work = sprint.work
    val colors = LoomisTheme.colors
    val whole = work.done == work.all
    Row(
        Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.parted().padding(horizontal = 14.dp, vertical = 12.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Tile(Icons.Sprint, if (whole) colors.ok else colors.info)
        Column(Modifier.weight(1f)) {
            Text(sprint.name, style = type(15f, Medium), maxLines = 2, overflow = TextOverflow.Ellipsis)
            Quiet("${sprintDays(sprint.starts, sprint.ends)}, ${work.done} of ${work.amount(work.all)}", size = 13f)
            Meter(work.percent / 100f, if (whole) DoneGreen else colors.accent, Modifier.padding(top = 9.dp).fillMaxWidth())
        }
        Text("${work.percent}%", color = colors.text2, style = type(14f, Medium, figures = true))
    }
}
