package com.loomis.mobile.ui.screens

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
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
import com.loomis.mobile.ui.model.Reach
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
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.civil
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.whenWords
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.DoneGreen
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlin.math.abs

private enum class SprintTab { Active, Backlog, Past }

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
    1 -> "1 day left"
    else -> "$left days left"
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

/** The ways to the sprints and to the milestones of a project, each with what is next there. */
@Composable
internal fun ProjectWays(project: String) {
    Watch(Screen.Sprints(project))
    Watch(Screen.Plans(project))
    val go = LocalGo.current
    val loomis = LocalActions.current.loomis
    val sprints by loomis.openSprints.collectAsStateWithLifecycle()
    val plans by loomis.openPlans.collectAsStateWithLifecycle()
    val data = sprints[project]
    val now = data?.open?.find { it.running }
    val next = data?.open?.firstOrNull()
    val sprint = when {
        now != null -> "${daysLeft(now.ends, data.today)}, ${now.work.percent}%"
        next != null -> "Next is ${sprintDays(next.starts, next.ends)}"
        else -> "None is running"
    }
    val plan = plans[project]
    val goal = plan?.run { milestones + releases }?.filter { it.day != null && it.reach != Reach.Reached }?.minByOrNull { it.day ?: 0 }
    val big = LocalDensity.current.fontScale > 1.15f
    FlowRow(
        Modifier.arrives().padding(start = 20.dp, end = 20.dp, bottom = 16.dp),
        Arrangement.spacedBy(8.dp),
        Arrangement.spacedBy(8.dp),
        maxItemsInEachRow = if (big) 1 else 2,
    ) {
        Way(Icons.Sprint, "Sprints", sprint, Modifier.weight(1f)) { go.sprints(project) }
        Way(Icons.Milestone, "Milestones", if (goal != null) goal.whenWords(plan.today) else "And releases", Modifier.weight(1f), if (goal?.reach == Reach.Late) goal.ink() else null) { go.plans(project) }
    }
}

@Composable
private fun Way(icon: ImageVector, name: String, detail: String, modifier: Modifier, ink: Color? = null, onOpen: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        modifier.press(onOpen, Corners.Control).background(colors.soft, Corners.Control).heightIn(min = 62.dp).padding(horizontal = 14.dp, vertical = 9.dp),
        Arrangement.spacedBy(11.dp),
        Alignment.CenterVertically,
    ) {
        Icon(icon, null, Modifier.size(20.dp), tint = colors.text2)
        Column(Modifier.weight(1f)) {
            Text(name, style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(detail, color = ink ?: colors.quiet, style = type(13f, figures = true), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** The running sprint of a project, what waits for one, and the ended ones. */
@Composable
internal fun SprintsPage(project: String) {
    var order by rememberSaveable { mutableStateOf(WaitingOrder.Yours) }
    var tab by rememberSaveable { mutableStateOf(SprintTab.Active) }
    var kind by rememberSaveable { mutableStateOf(WorkKind.All) }
    // The running one is on its own tab already.
    var folded by rememberSaveable { mutableStateOf(true) }
    Watch(Screen.Sprints(project, order))
    val open by LocalActions.current.loomis.openSprints.collectAsStateWithLifecycle()
    val data = open[project]
    val sheets = remember { Sheets<SprintOver>() }
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead {
            if (data == null) return@PageHead
            Row(Modifier.weight(1f).padding(start = 4.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                ProjectMark(data.project)
                Text(data.project.name, color = LoomisTheme.colors.text2, style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        OfflineBanner()
        if (data == null) return@Column Skeleton()
        val act = SprintActs(data, sheets, LocalGo.current, LocalActions.current)
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 4.dp, bottom = under + 28.dp)) {
                item("head") {
                    Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 20.dp), Arrangement.spacedBy(14.dp)) {
                        Text("Sprints", Modifier.semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f))
                        Segments(listOf(SprintTab.Active to "Active", SprintTab.Backlog to "Backlog", SprintTab.Past to "Past"), tab, { tab = it })
                    }
                }
                when (tab) {
                    SprintTab.Active -> active(act)
                    SprintTab.Backlog -> {
                        planned(act, folded) { folded = !folded }
                        waiting(act, kind, { kind = it }, order)
                    }
                    SprintTab.Past -> past(data)
                }
            }
        }
    }
    if (data != null) SprintSheets(data, sheets, order, { order = it }) { tab = SprintTab.Backlog }
}

/** What the rows and buttons of the page do. */
private class SprintActs(val data: SprintsData, val sheets: Sheets<SprintOver>, val go: Go, val actions: Actions) {
    fun create() = actions.send(Call.MakeSprint(data.project.id), "New sprint from ${shortDay(data.starts, data.today)} to ${shortDay(data.ends, data.today)}")

    fun plan(task: Task, into: Sprint) = actions.send(Call.EditTask(task.id, TaskChange.Sprint(into.id)), "${task.key} planned in ${into.name}", task.id)

    fun putBack(task: Task) = actions.send(Call.EditTask(task.id, TaskChange.Sprint(null)), "${task.key} moved back to the backlog", task.id)
}

private fun LazyListScope.active(act: SprintActs) {
    val data = act.data
    val sprint = data.open.find { it.running } ?: return item("none") { NoSprint(act) }
    item("sprint") { SprintHead(sprint, act) }
    item("figures") { Figures(sprint, data.today) }
    sprint.burn?.takeIf { it.days.size > 1 }?.let { burn -> item("burn") { Burndown(sprint, burn) } }
    if (sprint.load.isNotEmpty()) {
        item("team") { Heading("Team", Modifier.padding(start = 20.dp, end = 20.dp, bottom = 6.dp)) }
        items(sprint.load, key = { "load ${it.person.id}" }) { LoadRow(it) }
        item("team end") { Spacer(Modifier.height(20.dp)) }
    }
    item("tasks") { Heading("Tasks", Modifier.padding(start = 20.dp, end = 20.dp, bottom = 4.dp), sprint.tasks.size) }
    items(sprint.tasks, key = { it.id }) { TaskLine(it, act, moves()) }
    if (sprint.tasks.isEmpty()) item("no tasks") { Quiet("Nothing is planned in it yet. Put tasks in it from the backlog.", Modifier.padding(horizontal = 20.dp, vertical = 8.dp), 15f) }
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
private fun SprintHead(sprint: Sprint, act: SprintActs) = Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 16.dp), Arrangement.spacedBy(12.dp)) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(sprint.name, Modifier.semantics { heading() }, style = type(20f, Strong, -0.02f, 1.25f))
            Quiet("${sprintDays(sprint.starts, sprint.ends)}, ${daysLeft(sprint.ends, act.data.today).replaceFirstChar { it.lowercase() }}")
        }
        if (act.data.canManage) IconAction(Icons.More, "Change ${sprint.name}", { act.sheets.show(SprintOver.Menu(sprint.id)) })
    }
    if (sprint.goal.isNotEmpty()) Text("Goal: ${sprint.goal}", color = LoomisTheme.colors.text2, style = type(15.5f, line = 1.45f))
    if (act.data.canManage) WideButton("Complete sprint", { act.sheets.show(SprintOver.Complete(sprint.id)) }, icon = Icons.Check)
}

private class SprintFigure(val name: String, val value: String, val detail: String)

@Composable
private fun Figures(sprint: Sprint, today: Int) {
    val work = sprint.work
    val burn = sprint.burn
    val unknown = "Not known yet"
    val all = listOf(
        SprintFigure("Progress", "${work.percent}%", "${work.done} of ${work.amount(work.all)}"),
        SprintFigure("Time", "Day ${sprint.day} of ${sprint.length}", daysLeft(sprint.ends, today)),
        SprintFigure("Pace", if (burn == null) "–" else paceWords(burn, work.points), if (burn == null) unknown else "Ideal is ${tenths(burn.idealTenths)} left"),
        SprintFigure("Scope", work.amount(burn?.now ?: work.all), if (burn == null) unknown else scopeWords(burn)),
    )
    val colors = LoomisTheme.colors
    val rows = all.chunked(if (LocalDensity.current.fontScale > 1.3f) 1 else 2)
    Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 22.dp), Arrangement.spacedBy(8.dp)) {
        Meter(work.percent / 100f, if (work.percent == 100) DoneGreen else colors.accent, Modifier.fillMaxWidth().padding(bottom = 6.dp))
        rows.forEach { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                row.forEach { figure ->
                    Column(Modifier.weight(1f).semantics(mergeDescendants = true) { }.background(colors.soft, Corners.Control).padding(horizontal = 14.dp, vertical = 12.dp)) {
                        Quiet(figure.name, size = 13f)
                        Text(figure.value, style = type(17.5f, Strong, -0.02f, figures = true), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Quiet(figure.detail, size = 13f)
                    }
                }
            }
        }
    }
}

/** What was left on each day, above the straight line down to nothing on the last one. */
@Composable
private fun Burndown(sprint: Sprint, burn: Burn) {
    val colors = LoomisTheme.colors
    val most = maxOf(burn.first, burn.days.maxOf { it.left }, 1).toFloat()
    val span = (sprint.ends - sprint.starts).coerceAtLeast(1).toFloat()
    val left = burn.days.last().left
    Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 22.dp)) {
        Heading("Work left", Modifier.padding(bottom = 10.dp))
        Canvas(Modifier.fillMaxWidth().height(132.dp).semantics { contentDescription = "${sprint.work.amount(left)} left of ${burn.now}" }) {
            fun at(day: Int, amount: Float) = Offset((day - sprint.starts).coerceIn(0, span.toInt()) / span * size.width, (1 - amount / most) * size.height)
            drawLine(colors.line, Offset(0f, size.height), Offset(size.width, size.height), 1.dp.toPx())
            drawLine(colors.faint, at(sprint.starts, burn.first.toFloat()), at(sprint.ends, 0f), 1.5.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(5.dp.toPx(), 5.dp.toPx())))
            burn.days.zipWithNext { a, b -> drawLine(colors.accent, at(a.day, a.left.toFloat()), at(b.day, b.left.toFloat()), 3.dp.toPx(), StrokeCap.Round) }
            drawCircle(colors.accent, 4.5.dp.toPx(), at(burn.days.last().day, left.toFloat()))
        }
        Row(Modifier.fillMaxWidth().padding(top = 6.dp), Arrangement.SpaceBetween) {
            Quiet(shortDay(sprint.starts, sprint.starts), size = 12.5f)
            Quiet("Dashed: the ideal", size = 12.5f)
            Quiet(shortDay(sprint.ends, sprint.ends), size = 12.5f)
        }
    }
}

@Composable
private fun LoadRow(load: Load) = Row(
    Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.heightIn(min = 52.dp).padding(horizontal = 20.dp, vertical = 6.dp),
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
private fun TaskLine(task: Task, act: SprintActs, modifier: Modifier = Modifier, end: (@Composable () -> Unit)? = null) = Row(modifier, verticalAlignment = Alignment.CenterVertically) {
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
        if (fold) item("fold") { TextAction(if (folded) "Show its tasks" else "Hide its tasks", onFold, moves().padding(start = 8.dp)) }
        if (!fold || !folded) {
            items(sprint.tasks, key = { it.id }) { task ->
                TaskLine(task, act, moves()) {
                    if (task.canEdit && task.state.category != StatusCategory.Done) IconAction(Icons.Minus, "Move ${task.key} back to the backlog", { act.putBack(task) }, size = 20.dp, tint = LoomisTheme.colors.quiet)
                }
            }
        }
        item("end ${sprint.id}") {
            if (sprint.tasks.isEmpty()) Quiet("Nothing is planned in it yet.", Modifier.padding(horizontal = 20.dp, vertical = 8.dp), 15f)
            Spacer(Modifier.height(18.dp))
        }
    }
    if (act.data.canManage) item("create") { WideButton("Create sprint", { act.create() }, Modifier.padding(start = 20.dp, end = 20.dp, bottom = 22.dp), icon = Icons.Plus) }
}

private fun LazyListScope.waiting(act: SprintActs, kind: WorkKind, onKind: (WorkKind) -> Unit, order: WaitingOrder) {
    val data = act.data
    val target = data.open.find { it.id == data.target }
    val shown = data.backlog.filter { it.kind in kind.kinds }
    item("backlog") { BacklogTop(shown, act, kind, onKind, order) }
    items(shown, key = { it.task.id }) { waiting ->
        TaskLine(waiting.task, act, moves()) {
            if (target != null && waiting.task.canEdit) IconAction(Icons.Plus, "Plan ${waiting.task.key} in ${target.name}", { act.plan(waiting.task, target) }, size = 20.dp, tint = LoomisTheme.colors.quiet)
        }
    }
    if (shown.isEmpty()) item("nothing") { Quiet(if (kind == WorkKind.All) "Nothing waits. Ideas and tasks for later go here." else "No ${kind.title.lowercase()} wait.", Modifier.padding(horizontal = 20.dp, vertical = 8.dp), 15f) }
}

/** A sprint above its tasks on the backlog: when it is, how full it is, and what can be done with it. */
@Composable
private fun GroupTop(sprint: Sprint, act: SprintActs, modifier: Modifier) = Column(modifier.padding(start = 20.dp, bottom = 6.dp)) {
    val data = act.data
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Heading(sprint.name, count = sprint.tasks.size.takeIf { it > 0 })
            Quiet((if (sprint.running) "Active, " else "Upcoming, ") + sprintDays(sprint.starts, sprint.ends), size = 13.5f)
        }
        if (data.canManage) IconAction(Icons.More, "Change ${sprint.name}", { act.sheets.show(SprintOver.Menu(sprint.id)) }, Modifier.padding(end = 8.dp))
    }
    val work = sprint.work
    if (work.all == 0) return@Column
    val filled = if (sprint.running) "${work.done} of ${work.amount(work.all)} done" else listOfNotNull(work.amount(work.all), data.usual?.takeIf { work.points && sprint.over == null }?.let { "of the $it the team usually finishes" }).joinToString(" ")
    Quiet(filled, Modifier.padding(end = 20.dp), 13.5f)
    if (sprint.over != null) Quiet("${sprint.over} more than the ${count(data.usual ?: 0, "point")} the team usually finishes", Modifier.padding(end = 20.dp), 13.5f, LoomisTheme.colors.warn.text)
}

@Composable
private fun BacklogTop(shown: List<WaitingTask>, act: SprintActs, kind: WorkKind, onKind: (WorkKind) -> Unit, order: WaitingOrder) = Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 8.dp), Arrangement.spacedBy(10.dp)) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Heading("Backlog", Modifier.weight(1f), shown.size)
        TextAction(order.title, { act.sheets.show(SprintOver.Order) })
    }
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        WorkKind.entries.forEach { ChipButton(it.title, it == kind, { onKind(it) }) }
    }
}

private fun LazyListScope.past(data: SprintsData) {
    if (data.past.isEmpty()) return item("none past") { Message(Icons.Check, "No sprint has ended yet", "How each one went shows here once it is complete.") }
    data.usual?.let { usual -> item("speed") { Quiet("Usual speed: ${count(usual, "point")} a sprint", Modifier.padding(start = 20.dp, end = 20.dp, bottom = 12.dp), 14.5f) } }
    items(data.past, key = { it.id }) { PastRow(it) }
}

@Composable
private fun PastRow(sprint: PastSprint) {
    val work = sprint.work
    val colors = LoomisTheme.colors
    Column(
        Modifier.padding(start = 20.dp, end = 20.dp, bottom = 10.dp).fillMaxWidth().semantics(mergeDescendants = true) { }.background(colors.soft, Corners.Card).padding(16.dp),
        Arrangement.spacedBy(8.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(sprint.name, Modifier.weight(1f), style = type(16f, Strong, -0.01f, 1.3f), maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text("${work.percent}%", color = colors.text2, style = type(15f, Medium, figures = true))
        }
        Meter(work.percent / 100f, if (work.done == work.all) DoneGreen else colors.accent, Modifier.fillMaxWidth())
        Quiet("${sprintDays(sprint.starts, sprint.ends)}, ${work.done} of ${work.amount(work.all)} done", size = 13.5f)
    }
}
