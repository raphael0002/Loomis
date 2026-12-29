package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.FlowRowScope
import androidx.compose.foundation.layout.PaddingValues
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
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.ProjectsData
import com.loomis.mobile.ui.model.Reach
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TasksData
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.OneLine
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.held
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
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
    val chips: LazyListScope.() -> Unit = {
        projects?.takeIf { it.canCreate || it.projects.isNotEmpty() }?.let { data ->
            item("projects") {
                ProjectChips(data, chosen?.id) {
                    if (it != null) place.project = it
                    place.mine = it == null
                }
            }
        }
    }
    if (mine) {
        Watch(Screen.Tasks)
        val data by loomis.tasks.collectAsStateWithLifecycle()
        val tasks = held(data)
        val go = LocalGo.current
        return TabPage("Tasks", loaded = tasks != null && projects != null && session.loaded, list, true) {
            chips()
            if (tasks != null) mine(tasks, go)
        }
    }
    val head: LazyListScope.() -> Unit = {
        chips()
        if (card != null) item("pages") { ProjectPages(card.project.id, card.budget) }
    }
    val fresh = place.view to chosen?.id
    when (place.view) {
        TaskView.Board -> BoardView(chosen, list, fresh, place, head)
        TaskView.List -> ListingView(chosen, list, fresh, place, head)
    }
}

private fun LazyListScope.mine(tasks: TasksData, go: Go) {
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
    }
    group("Now", due(DueGroup.Overdue, DueGroup.Today))
    group("Coming up", due(DueGroup.Week))
    group("Later", due(DueGroup.Later, DueGroup.Undated))
    group("Done", tasks.done)
    if (tasks.groups.any { it.tasks.isNotEmpty() }) item("hint") { Box(Modifier.offset(y = (-18).dp)) { SwipeHint() } }
}

/** Your own tasks, or the project whose tasks are shown. */
@Composable
private fun ProjectChips(data: ProjectsData, chosen: String?, onChoose: (String?) -> Unit) {
    val go = LocalGo.current
    val at = data.projects.indexOfFirst { it.project.id == chosen }
    // The first one leaves your own tasks in view beside it.
    val row = rememberLazyListState(if (at > 0) at + 1 else 0)
    LazyRow(
        Modifier.fillMaxWidth().padding(bottom = 14.dp),
        row,
        PaddingValues(horizontal = 20.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item("mine") { ChipButton("My tasks", chosen == null, { onChoose(null) }, strong = true) }
        items(data.projects, key = { it.project.id }) { card ->
            ChipButton(card.project.name, card.project.id == chosen, { onChoose(card.project.id) }, color = LoomisTheme.colors.chosen(card.project.color), strong = true)
        }
        if (data.canCreate) item("new") { ChipButton("New project", false, { go.open(Over.NewProject) }, strong = true, icon = Icons.Plus) }
    }
}

/** The other pages of a project, one tap away. */
@Composable
private fun ProjectPages(project: String, budget: Boolean) {
    Watch(Screen.Plans(project))
    val go = LocalGo.current
    val open by LocalActions.current.loomis.openPlans.collectAsStateWithLifecycle()
    val late = open[project]?.run { milestones + releases }?.any { it.reach == Reach.Late } == true
    FlowRow(
        Modifier.arrives().padding(start = 20.dp, end = 20.dp, bottom = 16.dp),
        Arrangement.spacedBy(8.dp),
        Arrangement.spacedBy(8.dp),
        maxItemsInEachRow = if (budget || LocalDensity.current.fontScale > 1.15f) 3 else 5,
    ) {
        PageTile(Icons.Sprint, "Sprints") { go.sprints(project) }
        PageTile(Icons.Timeline, "Timeline") { go.timeline(project) }
        PageTile(Icons.Milestone, "Milestones", late) { go.plans(project) }
        PageTile(Icons.Folder, "Documents") { go.documents(project) }
        if (budget) PageTile(Icons.Coins, "Budget") { go.budget(project) }
        PageTile(Icons.Settings, "Settings") { go.settings(project) }
        PageTile(Icons.Tick, "Triage") { go.triage(project) }
        PageTile(Icons.Copy, "Templates") { go.templates(project) }
        PageTile(Icons.GitHub, "GitHub") { go.github(project) }
    }
}

/** As wide as its name asks for: five names of one size fit a narrow phone. */
@Composable
private fun FlowRowScope.PageTile(icon: ImageVector, name: String, late: Boolean = false, onOpen: () -> Unit) {
    val colors = LoomisTheme.colors
    Column(
        Modifier.weight(name.length.toFloat()).press(onOpen, Corners.Control).semantics { if (late) stateDescription = "One is late" }
            .background(colors.soft, Corners.Control).heightIn(min = 60.dp).padding(horizontal = 4.dp, vertical = 9.dp),
        Arrangement.spacedBy(5.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Icon(icon, null, Modifier.size(20.dp), tint = if (late) colors.bad.text else colors.text2)
        OneLine(name, style = type(12.5f, Medium), color = colors.text)
    }
}
