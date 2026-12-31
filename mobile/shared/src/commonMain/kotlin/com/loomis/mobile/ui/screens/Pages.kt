package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.ProjectCard
import com.loomis.mobile.ui.model.Reach
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.OneLine
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type

/** Every page of a project, as the desktop has them: first those with its tasks, then what else [about] it there is. */
internal enum class ProjectPage(val title: String, val icon: ImageVector, val about: Boolean = false) {
    Board("Board", Icons.Cards),
    List("List", Icons.Rows),
    Timeline("Timeline", Icons.Timeline),
    Backlog("Backlog", Icons.Tasks),
    Sprints("Sprints", Icons.Sprint),
    Plans("Milestones & releases", Icons.Milestone),
    Triage("Triage", Icons.Tick),
    Documents("Documents", Icons.Folder, about = true),
    Insights("Insights", Icons.Reports, about = true),
    Budget("Budget", Icons.Coins, about = true),
    GitHub("GitHub", Icons.GitHub, about = true),
    Templates("Templates", Icons.Copy, about = true),
    Settings("Settings", Icons.Settings, about = true),
}

/** Those that open for this person: the [budget] only for who may see it. */
internal fun pagesOf(budget: Boolean) = ProjectPage.entries.filter { budget || it != ProjectPage.Budget }

private fun Go.page(page: ProjectPage, project: String) = when (page) {
    ProjectPage.Board -> project(project, TaskView.Board)
    ProjectPage.List -> project(project, TaskView.List)
    ProjectPage.Timeline -> timeline(project)
    ProjectPage.Backlog -> sprints(project, backlog = true)
    ProjectPage.Sprints -> sprints(project)
    ProjectPage.Plans -> plans(project)
    ProjectPage.Triage -> triage(project)
    ProjectPage.Documents -> documents(project)
    ProjectPage.Insights -> insights(project)
    ProjectPage.Budget -> budget(project)
    ProjectPage.GitHub -> github(project)
    ProjectPage.Templates -> templates(project)
    ProjectPage.Settings -> settings(project)
}

/** Whether a milestone or release of [project] is late. */
@Composable
private fun late(project: String): Boolean {
    Watch(Screen.Plans(project))
    val open by LocalActions.current.loomis.openPlans.collectAsStateWithLifecycle()
    return open[project]?.run { milestones + releases }?.any { it.reach == Reach.Late } == true
}

/** The pages of a project as rows of a sheet, which goes when one is chosen. */
@Composable
internal fun PageRows(project: String, budget: Boolean, modifier: Modifier = Modifier, close: () -> Unit) {
    val go = LocalGo.current
    val bad = LoomisTheme.colors.bad
    val late = late(project)
    Column(modifier, Arrangement.spacedBy(18.dp)) {
        pagesOf(budget).groupBy { it.about }.forEach { (about, pages) ->
            Panel(if (about) "The project" else "Its tasks") {
                pages.forEach { page ->
                    val warns = late && page == ProjectPage.Plans
                    SheetRow(page.title, if (warns) "One is late" else null, mark = { if (warns) Tile(page.icon, bad) else Tile(page.icon) }) {
                        close()
                        go.page(page, project)
                    }
                }
            }
        }
    }
}

/** Opens the pages of the project with the id [at], or of the first one. */
@Composable
internal fun PagesButton(projects: List<ProjectCard>, at: String?) {
    val colors = LoomisTheme.colors
    val sheets = remember { Sheets<Unit>() }
    val first = projects.find { it.project.id == at } ?: projects.first()
    val late = late(first.project.id)
    Column(
        Modifier.fillMaxHeight().press({ sheets.show(Unit) }, Corners.Control, label = "Open the pages of ${first.project.name}")
            .semantics { if (late) stateDescription = "A milestone is late" }
            .background(colors.soft, Corners.Control).widthIn(min = 68.dp).padding(horizontal = 12.dp),
        Arrangement.spacedBy(4.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Box {
            Icon(Icons.Projects, null, Modifier.size(21.dp), tint = colors.text2)
            if (late) Box(Modifier.align(Alignment.TopEnd).offset(4.dp, (-3).dp).size(8.dp).background(colors.bad.mark, CircleShape))
        }
        OneLine("Pages", style = type(12.5f, Medium), color = colors.text2)
    }
    if (sheets.open != null) PagesSheet(projects, first, sheets::closed)
}

@Composable
private fun PagesSheet(projects: List<ProjectCard>, first: ProjectCard, onClosed: () -> Unit) {
    var chosen by rememberSaveable { mutableStateOf(first.project.id) }
    val card = projects.find { it.project.id == chosen } ?: first
    Sheet(card.project.name, onClosed) { close ->
        SheetRows {
            if (projects.size > 1) {
                Row(Modifier.horizontalScroll(rememberScrollState()).padding(start = 10.dp, end = 10.dp, bottom = 16.dp), Arrangement.spacedBy(8.dp)) {
                    // The one it opened on comes first, or it could be out of sight.
                    (listOf(first) + (projects - first)).forEach { one -> ChipButton(one.project.name, one == card, { chosen = one.project.id }) }
                }
            }
            PageRows(card.project.id, card.budget, Modifier.padding(horizontal = 10.dp), close)
        }
    }
}
