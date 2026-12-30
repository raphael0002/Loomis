package com.loomis.mobile.ui.screens

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.ProjectCard
import com.loomis.mobile.ui.model.ProjectsData
import com.loomis.mobile.ui.model.Reach
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TasksData
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.OneLine
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.held
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** Your tasks, and those of a project as a board and as a list. */
@Composable
internal fun TasksScreen(place: Place) {
    val loomis = LocalActions.current.loomis
    val session = LocalSession.current
    val list = rememberLazyListState()
    Watch(Screen.Projects)
    val projects by loomis.projects.collectAsStateWithLifecycle()
    val all = projects?.projects
    val mine = place.mine || all?.isEmpty() == true
    val card = if (mine) null else all?.let { some -> some.find { it.project.id == place.project } ?: some.first() }
    val chosen = card?.project
    val head: LazyListScope.() -> Unit = {
        projects?.takeIf { it.canCreate || it.projects.isNotEmpty() }?.let { data ->
            item("switch") {
                Switcher(data, card) {
                    if (it != null) place.project = it
                    place.mine = it == null
                }
            }
        }
        if (card != null) item("pages") { ProjectPages(card.project.id, card.budget) }
    }
    if (mine) {
        Watch(Screen.Tasks)
        val data by loomis.tasks.collectAsStateWithLifecycle()
        val tasks = held(data)
        val go = LocalGo.current
        var only by rememberSaveable { mutableStateOf<Only?>(null) }
        return TabPage("Tasks", loaded = tasks != null && projects != null && session.loaded, list, true) {
            head()
            if (tasks != null) mine(tasks, only, go) { only = if (only == it) null else it }
        }
    }
    val fresh = place.view to chosen?.id
    when (place.view) {
        TaskView.Board -> BoardView(chosen, list, fresh, place, head)
        TaskView.List -> ListingView(chosen, list, fresh, place, head)
    }
}

/** The part of one's own tasks that shows. */
private enum class Only(val title: String, val none: String) {
    Late("Overdue", "Nothing is overdue."),
    Today("Today", "Nothing is due today."),
    Week("Next 7 days", "Nothing is due in the next 7 days."),
    Important("Important", "Nothing has a high priority."),
}

private fun TasksData.those(only: Only): List<Task> {
    fun due(group: DueGroup) = groups.filter { it.group == group }.flatMap { it.tasks }
    return when (only) {
        Only.Late -> due(DueGroup.Overdue)
        Only.Today -> due(DueGroup.Today)
        Only.Week -> due(DueGroup.Week)
        Only.Important -> groups.flatMap { it.tasks }.filter { it.priority == Priority.Urgent || it.priority == Priority.High }
    }
}

private fun LazyListScope.mine(tasks: TasksData, only: Only?, go: Go, onOnly: (Only) -> Unit) {
    fun group(name: String, from: List<Task>) {
        if (from.isEmpty()) return
        item(name) { Heading(name, Modifier.padding(start = 20.dp, end = 20.dp, bottom = 4.dp).then(moves()), from.size) }
        items(from, key = { it.id }) { task ->
            TaskRow(task, tasks.today, { go.task(task.id) }, { go.open(Over.Menu(task)) }, moves())
        }
        item("$name end") { Spacer(Modifier.height(18.dp)) }
    }
    fun due(vararg groups: DueGroup) = tasks.groups.filter { it.group in groups }.flatMap { it.tasks }
    if (tasks.groups.all { it.tasks.isEmpty() }) {
        item("clear") { Message(Icons.Check, "You are all caught up", "Tasks assigned to you show up here.", tone = LoomisTheme.colors.ok, action = "New task") { go.open(Over.Make(time = false)) } }
    } else {
        item("counts") { Counts(tasks, only, onOnly) }
    }
    if (only != null) {
        val those = tasks.those(only)
        group(only.title, those)
        if (those.isEmpty()) item("none") { Quiet(only.none, Modifier.padding(horizontal = 20.dp), 15f) }
        return
    }
    group("Now", due(DueGroup.Overdue, DueGroup.Today))
    group("Coming up", due(DueGroup.Week))
    group("Later", due(DueGroup.Later, DueGroup.Undated))
    group("Done", tasks.done)
    if (tasks.groups.any { it.tasks.isNotEmpty() }) item("hint") { Box(Modifier.offset(y = (-18).dp)) { SwipeHint() } }
}

/** How much there is to do and by when. A press leaves only those in the list, and a second one brings the others back. */
@Composable
private fun Counts(tasks: TasksData, only: Only?, onOnly: (Only) -> Unit) {
    val colors = LoomisTheme.colors
    val haptics = LocalHaptics.current
    // With large text four do not fit side by side.
    FlowRow(
        Modifier.arrives().padding(start = 20.dp, end = 20.dp, bottom = 20.dp),
        Arrangement.spacedBy(8.dp),
        Arrangement.spacedBy(8.dp),
        maxItemsInEachRow = if (LocalDensity.current.fontScale > 1.15f) 2 else 4,
    ) {
        Only.entries.forEach { one ->
            val count = tasks.those(one).size
            val on = one == only
            val tone = when (one) {
                Only.Late -> colors.bad
                Only.Today -> colors.ok
                Only.Week -> colors.info
                Only.Important -> colors.warn
            }
            val fill by animateColorAsState(if (on) tone.fill else colors.soft, tween(180))
            Column(
                Modifier.weight(1f).press({ haptics.tick(); onOnly(one) }, Corners.Control).semantics { selected = on; contentDescription = "${one.title}: ${count(count, "task")}" }
                    .background(fill, Corners.Control).border(1.5.dp, if (on) tone.mark else fill, Corners.Control).heightIn(min = 72.dp).padding(horizontal = 12.dp, vertical = 10.dp),
                Arrangement.spacedBy(2.dp, Alignment.CenterVertically),
            ) {
                Text("$count", color = if (count > 0) tone.text else colors.quiet, style = type(22f, Strong, -0.03f, figures = true))
                OneLine(one.title, style = type(12.5f, Medium), color = if (on) tone.text else colors.quiet)
            }
        }
    }
}

/** Whose tasks show: your own, or those of one project. A press opens the others. */
@Composable
private fun Switcher(data: ProjectsData, card: ProjectCard?, onChoose: (String?) -> Unit) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val me = LocalSession.current.me
    val sheets = remember { Sheets<Unit>() }
    Row(
        Modifier.arrives().padding(start = 20.dp, end = 20.dp, bottom = 12.dp).fillMaxWidth().press({ sheets.show(Unit) }, Corners.Control, label = "Show other tasks")
            .background(colors.soft, Corners.Control).heightIn(min = 64.dp).padding(start = 12.dp, end = 16.dp, top = 8.dp, bottom = 8.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        if (card == null) Avatar(me, size = 40.dp) else {
            Box(Modifier.size(40.dp).background(colors.chosen(card.project.color).copy(alpha = 0.16f), round(12)), Alignment.Center) { ProjectMark(card.project) }
        }
        Column(Modifier.weight(1f)) {
            Text(card?.project?.name ?: "My tasks", style = type(17f, Strong, -0.015f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            val done = card?.progress?.let { if (it.total == 0) "No tasks yet" else "${it.done} of ${count(it.total, "task")} done" }
            Quiet(done ?: "Everything assigned to you", size = 13.5f)
        }
        Icon(Icons.Down, null, Modifier.size(18.dp), tint = colors.quiet)
    }
    if (sheets.open != null) {
        val mine = Option<String?>(null, "My tasks", "In every project") { Avatar(me, size = 32.dp) }
        Picker("Which tasks?", listOf(mine) + data.projects.map { Option(it.project.id, it.project.name) { Box(Modifier.size(32.dp), Alignment.Center) { ProjectMark(it.project) } } }, setOf(card?.project?.id), onChoose, sheets::closed, foot = { close ->
            if (data.canCreate) {
                SheetRow("New project", mark = { Box(Modifier.size(32.dp), Alignment.Center) { Icon(Icons.Plus, null, Modifier.size(20.dp)) } }) {
                    close()
                    go.open(Over.NewProject)
                }
            }
        })
    }
}

/** The other pages of a project, one tap away. */
@Composable
private fun ProjectPages(project: String, budget: Boolean) {
    Watch(Screen.Plans(project))
    val go = LocalGo.current
    val open by LocalActions.current.loomis.openPlans.collectAsStateWithLifecycle()
    val late = open[project]?.run { milestones + releases }?.any { it.reach == Reach.Late } == true
    LazyRow(Modifier.arrives().fillMaxWidth().padding(bottom = 16.dp), contentPadding = PaddingValues(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        item { PageChip(Icons.Sprint, "Sprints") { go.sprints(project) } }
        item { PageChip(Icons.Milestone, "Milestones", late) { go.plans(project) } }
        item { PageChip(Icons.Timeline, "Timeline") { go.timeline(project) } }
        item { PageChip(Icons.Folder, "Documents") { go.documents(project) } }
        if (budget) item { PageChip(Icons.Coins, "Budget") { go.budget(project) } }
        item { PageChip(Icons.Tick, "Triage") { go.triage(project) } }
        item { PageChip(Icons.Copy, "Templates") { go.templates(project) } }
        item { PageChip(Icons.GitHub, "GitHub") { go.github(project) } }
        item { PageChip(Icons.Settings, "Settings") { go.settings(project) } }
    }
}

@Composable
private fun PageChip(icon: ImageVector, name: String, late: Boolean = false, onOpen: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.press(onOpen, CircleShape).semantics { if (late) stateDescription = "One is late" }
            .background(if (late) colors.bad.fill else colors.soft, CircleShape).heightIn(min = 48.dp).padding(start = 14.dp, end = 17.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        Icon(icon, null, Modifier.size(18.dp), tint = if (late) colors.bad.text else colors.text2)
        OneLine(name, style = type(14.5f, Medium), color = if (late) colors.bad.text else colors.text)
    }
}
