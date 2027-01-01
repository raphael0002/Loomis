package com.loomis.mobile.ui.screens

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.ProjectCard
import com.loomis.mobile.ui.model.ProjectsData
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TasksData
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.held
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.review
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** Your tasks, as a list or a board, and the projects with theirs. */
@Composable
internal fun TasksScreen(place: Place) {
    val loomis = LocalActions.current.loomis
    val session = LocalSession.current
    val go = LocalGo.current
    Watch(Screen.Projects)
    Watch(Screen.Tasks)
    val projects by loomis.projects.collectAsStateWithLifecycle()
    val data by loomis.tasks.collectAsStateWithLifecycle()
    val tasks = held(data)
    var only by rememberSaveable { mutableStateOf<Only?>(null) }
    val parts: @Composable () -> Unit = {
        val open = tasks?.groups.orEmpty().sumOf { it.tasks.size }
        Segments(listOf(true to numbered("My tasks", open), false to numbered("Projects", projects?.projects.orEmpty().size)), place.mine, { place.mine = it }, Modifier.padding(start = 16.dp, end = 16.dp, bottom = 12.dp))
    }
    if (!place.mine) {
        val end: (@Composable () -> Unit)? = if (projects?.canCreate == true) ({ SmallButton("New project", { go.open(Over.NewProject) }, main = false) }) else null
        return TabPage("Tasks", loaded = projects != null && session.loaded, fresh = false, end = end) {
            item("parts") { parts() }
            projects(projects ?: return@TabPage, place, go)
        }
    }
    // With no tasks there are no columns either.
    val board = place.own == TaskView.Board && tasks?.stages?.isNotEmpty() == true
    val look: @Composable () -> Unit = { LayoutSwitch(place.own) { place.own = it } }
    if (board) {
        return TabFrame("Tasks", end = look) {
            Folds { parts() }
            MineBoard(tasks, Modifier.weight(1f))
        }
    }
    TabPage("Tasks", loaded = tasks != null && session.loaded, fresh = true, end = look) {
        item("parts") { parts() }
        mine(tasks ?: return@TabPage, only, go) { only = it }
    }
}

/** The part of one's own tasks that shows. */
private enum class Only(val title: String, val none: String) {
    Late("Late", "Nothing is late."),
    Today("Today", "Nothing is due today."),
    Important("High priority", "Nothing has a high priority."),
    Review("In review", "Nothing is in review."),
}

private fun TasksData.those(only: Only): List<Task> {
    val all = groups.flatMap { it.tasks }
    return when (only) {
        Only.Late -> all.filter { it.dueGroup == DueGroup.Overdue }
        Only.Today -> all.filter { it.dueGroup == DueGroup.Today }
        Only.Important -> all.filter { it.priority == Priority.Urgent || it.priority == Priority.High }
        Only.Review -> all.filter { it.state.review }
    }
}

private fun LazyListScope.mine(tasks: TasksData, only: Only?, go: Go, onOnly: (Only?) -> Unit) {
    fun group(name: String, from: List<Task>, color: @Composable () -> Color = { LoomisTheme.colors.text }) {
        if (from.isEmpty()) return
        item(name) { Heading(name, moves().arrives().padding(start = 20.dp, end = 16.dp, bottom = 8.dp), from.size, color()) }
        itemsIndexed(from, key = { _, it -> it.id }) { at, task ->
            PanelRow(at, from.size, moves().arrives().padding(horizontal = 16.dp)) { TaskRow(task, tasks.today, { go.task(task.id) }, { go.open(Over.Menu(task)) }) }
        }
        item("$name end") { Spacer(Modifier.height(20.dp)) }
    }
    fun due(group: DueGroup) = tasks.groups.filter { it.group == group }.flatMap { it.tasks }
    if (tasks.groups.all { it.tasks.isEmpty() }) {
        item("clear") { Message(Icons.Approve, "You are all caught up", "Tasks assigned to you show up here.", tone = LoomisTheme.colors.ok, action = "New task") { go.open(Over.Make(time = false)) } }
    } else {
        item("counts") { Counts(tasks, only, onOnly) }
    }
    if (only != null) {
        val those = tasks.those(only)
        group(only.title, those)
        if (those.isEmpty()) item("none") { Quiet(only.none, Modifier.padding(horizontal = 20.dp), 15f) }
        return
    }
    group("Late", due(DueGroup.Overdue)) { LoomisTheme.colors.bad.text }
    group("Today", due(DueGroup.Today)) { LoomisTheme.colors.warn.text }
    group("Next 7 days", due(DueGroup.Week))
    group("Later", due(DueGroup.Later))
    group("No date", due(DueGroup.Undated))
    group("Done", tasks.done) { LoomisTheme.colors.quiet }
    if (tasks.groups.any { it.tasks.isNotEmpty() }) item("hint") { Box(Modifier.offset(y = (-18).dp)) { SwipeHint() } }
}

/** What to leave in the list, with how much of it there is. */
@Composable
private fun Counts(tasks: TasksData, only: Only?, onOnly: (Only?) -> Unit) {
    val haptics = LocalHaptics.current
    val pick = { one: Only? ->
        haptics.tick()
        onOnly(one)
    }
    LazyRow(Modifier.arrives().padding(bottom = 16.dp), contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        item { ChipButton("All", only == null, { pick(null) }) }
        items(Only.entries) { one -> ChipButton(one.title, one == only, { pick(one.takeIf { it != only }) }, count = tasks.those(one).size.takeIf { it > 0 }) }
    }
}

/** Each project on a card: how far it is, who is on it, and when it is to be done. */
private fun LazyListScope.projects(data: ProjectsData, place: Place, go: Go) {
    if (data.projects.isEmpty()) {
        item("none") { Message(Icons.Projects, "No projects yet", "Work is planned in projects. Those you are in show up here.") }
        return
    }
    items(data.projects, key = { it.project.id }) { card -> ProjectTile(card, moves().arrives().padding(start = 16.dp, end = 16.dp, bottom = 10.dp)) { go.project(card.project.id, place.view) } }
}

@Composable
private fun ProjectTile(card: ProjectCard, modifier: Modifier, onOpen: () -> Unit) {
    val colors = LoomisTheme.colors
    val today = LocalHere.current.today
    Column(modifier.press(onOpen, Corners.Card, label = "Open ${card.project.name}").fillMaxWidth().card().padding(14.dp), Arrangement.spacedBy(10.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            ProjectMark(card.project)
            Text(card.project.name, Modifier.weight(1f), style = type(16f, Strong, -0.012f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            card.health?.let { Text(it.label, color = colors.health(it).text, style = type(13f, Medium)) }
        }
        Meter(card.progress.percent / 100f, colors.chosen(card.project.color), Modifier.fillMaxWidth())
        Row(Modifier.heightIn(min = 26.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            val done = if (card.progress.total == 0) "No tasks yet" else "${card.progress.done} of ${count(card.progress.total, "task")} done"
            Quiet(listOfNotNull(done, card.target?.let { "due ${shortDay(it, today)}" }).joinToString(", "), Modifier.weight(1f), 13f)
            Row(Modifier.clearAndSetSemantics { contentDescription = count(card.people, "person", "people") }, Arrangement.spacedBy((-6).dp)) {
                card.team.take(4).forEach { Avatar(it, Modifier.border(2.dp, colors.card, CircleShape), 26.dp, signed = false) }
            }
        }
    }
}
