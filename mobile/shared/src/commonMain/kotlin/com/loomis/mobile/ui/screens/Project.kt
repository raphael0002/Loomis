package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Lasts
import com.loomis.mobile.ui.model.ProjectData
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.parts.Donut
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Figure
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalBottomSpace
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Number
import com.loomis.mobile.ui.parts.NumberGrid
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SliceRows
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.Wedge
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.LoomisTheme

/** A project as its board, its list, or at a glance. */
@Composable
internal fun ProjectScreen(id: String, place: Place) {
    val page = when (place.view) {
        TaskView.Board -> ProjectPage.Board
        TaskView.List -> ProjectPage.List
        TaskView.Overview -> ProjectPage.Overview
    }
    Floating(place.instead, adding(Tab.Tasks)) {
        Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground), horizontalAlignment = Alignment.CenterHorizontally) {
            ProjectHead(id, page)
            when (place.view) {
                TaskView.Board -> BoardView(id, place)
                TaskView.List -> ListingView(id, place)
                TaskView.Overview -> Overview(id)
            }
        }
    }
}

@Composable
private fun BoardView(project: String, place: Place) {
    Watch(Screen.Project(project))
    val open by LocalActions.current.loomis.openProjects.collectAsStateWithLifecycle()
    val data = open[project]
    val sheets = remember { Sheets<ListOver>() }
    ListSheets(project, sheets, place)
    Folds { ShowBar(project, data?.showing, sheets, place) }
    when {
        data == null -> Skeleton()
        data.columns.isEmpty() -> Message(Icons.Cards, "No columns", "This project has no statuses yet.")
        else -> Entering { ProjectBoard(data) }
    }
}

/** How a project stands: its numbers, where its tasks are, what is being worked on, and the ways into it. */
@Composable
private fun Overview(project: String) {
    Watch(Screen.Project(project))
    val open by LocalActions.current.loomis.openProjects.collectAsStateWithLifecycle()
    val data = open[project] ?: return Skeleton()
    val go = LocalGo.current
    Entering {
        LazyColumn(Modifier.fillMaxHeight().widthIn(max = READS).fillMaxWidth(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = LocalBottomSpace.current)) {
            item("numbers") { NumberGrid(standing(data), Modifier.arrives().padding(bottom = 24.dp)) }
            // A filter leaves only a part of the tasks on the board, which would be told as all of them here.
            val whole = data.showing.on == 0 && data.showing.period == null
            if (whole && data.columns.any { it.tasks.isNotEmpty() }) item("states") { States(data, Modifier.arrives().padding(bottom = 24.dp)) }
            working(data, go)
            item("pages") { Box(Modifier.arrives()) { PageGrid(project, ProjectPage.Overview, data.card.budget) {} } }
        }
    }
}

@Composable
private fun standing(data: ProjectData): List<Number> {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val standing = data.standing
    val progress = standing.progress
    val color = colors.chosen(standing.project.color)
    val id = standing.project.id
    val lasts = when (val lasts = standing.lasts) {
        null -> null
        Lasts.UsedUp -> "Used up"
        Lasts.Open -> "No end in sight"
        is Lasts.Until -> "Lasts until ${shortDay(lasts.day, data.today)}"
    }
    return listOfNotNull(
        Number("Progress", "${progress.percent}%", if (progress.total == 0) "No tasks yet" else "${progress.done} of ${count(progress.total, "task")}", part = progress.percent / 100f, bar = color),
        standing.used?.let { used ->
            val tone = if (used > 100) colors.bad else if (used >= 80) colors.warn else colors.ok
            Number("Budget used", "$used%", lasts ?: standing.budget.orEmpty(), if (used > 100) colors.bad.text else null, used / 100f, tone.mark, if (data.card.budget) ({ go.budget(id) }) else null)
        },
        standing.health?.let { Number("Health", it.label, standing.target?.let { day -> "Target ${shortDay(day, data.today)}" } ?: "No target date", colors.health(it).text) },
        Number("Next milestone", standing.next?.let { shortDay(it.day, data.today) } ?: "None", standing.next?.name ?: "Nothing has a date", act = { go.plans(id) }),
    )
}

/** How many tasks are in each status, as a ring. */
@Composable
private fun States(data: ProjectData, modifier: Modifier) {
    val full = data.columns.filter { it.tasks.isNotEmpty() }
    val wedges = full.map { Wedge(it.state.name, it.state.tone().mark, it.tasks.size.toLong(), "${it.tasks.size}") }
    Column(modifier.card().padding(14.dp), Arrangement.spacedBy(12.dp)) {
        Heading("Tasks by status")
        Row(horizontalArrangement = Arrangement.spacedBy(18.dp), verticalAlignment = Alignment.CenterVertically) {
            Donut(wedges) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Figure("${wedges.sumOf { it.value }}")
                    Quiet("tasks", size = 12.5f)
                }
            }
            SliceRows(wedges, Modifier.weight(1f))
        }
    }
}

private fun LazyListScope.working(data: ProjectData, go: Go) {
    val doing = data.columns.filter { it.state.category == StatusCategory.InProgress }.flatMap { it.tasks }.sortedBy { it.priority.rank }
    val shown = doing.take(5)
    if (shown.isEmpty()) return
    item("doing") {
        Row(Modifier.arrives().padding(start = 4.dp, bottom = 2.dp), verticalAlignment = Alignment.CenterVertically) {
            Heading("In progress", Modifier.weight(1f), doing.size)
            TextAction("Open the board", { go.project(data.card.project.id, TaskView.Board) })
        }
    }
    itemsIndexed(shown, key = { _, it -> it.id }) { at, task ->
        PanelRow(at, shown.size, moves().arrives()) { TaskRow(task, data.today, { go.task(task.id) }, { go.open(Over.Menu(task)) }, about = listOfNotNull(task.key, task.assignee?.name).joinToString(", ")) }
    }
    item("doing end") { Box(Modifier.padding(bottom = 24.dp)) }
}
