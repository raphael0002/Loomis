package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.ProjectsData
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TasksData
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.held
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.LoomisTheme

/** Your tasks, and those of a project as a list, a board and on a timeline. */
@Composable
internal fun TasksScreen(place: Place) {
    val loomis = LocalActions.current.loomis
    val session = LocalSession.current
    val list = rememberLazyListState()
    val head: LazyListScope.() -> Unit = {
        item("views") {
            Segments(TaskView.entries.map { it to it.title }, place.view, { place.view = it }, Modifier.padding(start = 20.dp, end = 20.dp, bottom = 18.dp))
        }
    }
    if (place.view == TaskView.Mine) {
        Watch(Screen.Tasks)
        val data by loomis.tasks.collectAsStateWithLifecycle()
        val tasks = held(data)
        val go = LocalGo.current
        return TabPage("Tasks", loaded = tasks != null && session.loaded, list, place.view) {
            head()
            if (tasks != null) mine(tasks, go)
        }
    }
    Watch(Screen.Projects)
    val data by loomis.projects.collectAsStateWithLifecycle()
    val projects = data
    val chosen = projects?.projects?.let { all -> all.find { it.project.id == place.project } ?: all.firstOrNull() }?.project
    if (projects != null && chosen == null) {
        return TabPage("Tasks", loaded = session.loaded, list, place.view) {
            head()
            item("none") { NoProjects(projects.canCreate) }
        }
    }
    val chips: LazyListScope.() -> Unit = {
        head()
        if (projects != null && chosen != null) {
            item("projects") { ProjectChips(projects, chosen.id) { place.project = it } }
            item("plans") { PlansEntry(chosen.id) }
            item("documents") { DocumentsEntry(chosen.id) }
        }
    }
    val fresh = place.view to chosen?.id
    when (place.view) {
        TaskView.List -> ListingView(chosen, list, fresh, place, chips)
        TaskView.Board -> BoardView(chosen, list, fresh, place, chips)
        else -> TimelineView(chosen, list, fresh, chips)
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

@Composable
private fun NoProjects(canCreate: Boolean) {
    val go = LocalGo.current
    if (canCreate) {
        Message(Icons.Projects, "No projects yet", "A project holds tasks, their dates and their hours.", action = "New project") { go.open(Over.NewProject) }
    } else {
        Message(Icons.Projects, "No projects yet", "Projects you are added to show up here.")
    }
}

/** Which project the board or the timeline shows. */
@Composable
private fun ProjectChips(data: ProjectsData, chosen: String, onChoose: (String) -> Unit) {
    val go = LocalGo.current
    val row = rememberLazyListState(data.projects.indexOfFirst { it.project.id == chosen }.coerceAtLeast(0))
    LazyRow(
        Modifier.fillMaxWidth().padding(bottom = 16.dp),
        row,
        PaddingValues(horizontal = 20.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        items(data.projects, key = { it.project.id }) { card ->
            ChipButton(card.project.name, card.project.id == chosen, { onChoose(card.project.id) }, color = LoomisTheme.colors.chosen(card.project.color), strong = true)
        }
        if (data.canCreate) item("new") { ChipButton("New project", false, { go.open(Over.NewProject) }, strong = true, icon = Icons.Plus) }
    }
}
