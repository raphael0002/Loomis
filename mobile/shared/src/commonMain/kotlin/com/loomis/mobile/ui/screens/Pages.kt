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
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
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
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.ProjectCard
import com.loomis.mobile.ui.model.Reach
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Dot
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.GridSign
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalBottomSpace
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.SignGrid
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** Every page of a project, as the desktop has them: first those with its tasks, then what else [about] it there is. */
internal enum class ProjectPage(val title: String, val icon: ImageVector, val about: Boolean = false) {
    Overview("Overview", Icons.Overview),
    Board("Board", Icons.Cards),
    List("List", Icons.Rows),
    Timeline("Timeline", Icons.Timeline),
    Backlog("Backlog", Icons.Backlog),
    Sprints("Sprints", Icons.Sprint),
    Plans("Milestones & releases", Icons.Milestone),
    Triage("Triage", Icons.Inbox),
    Documents("Documents", Icons.Folder, about = true),
    Insights("Insights", Icons.Insights, about = true),
    Budget("Budget", Icons.Coins, about = true),
    Subscriptions("Subscriptions", Icons.Refresh, about = true),
    GitHub("GitHub", Icons.GitHub, about = true),
    Templates("Templates", Icons.Templates, about = true),
    Settings("Settings", Icons.Settings, about = true),
}

/** Those of a project that open for this person: what is about money only for who may see it. */
internal fun pagesOf(card: ProjectCard?) = ProjectPage.entries.filter {
    when (it) {
        ProjectPage.Budget -> card?.budget == true
        ProjectPage.Subscriptions -> card?.subscriptions == true
        else -> true
    }
}

internal fun Go.page(page: ProjectPage, project: String) = when (page) {
    ProjectPage.Overview -> project(project, TaskView.Overview)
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
    ProjectPage.Subscriptions -> subscriptions(project)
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

/**
 * The head of every page of a project: its name, which changes to another project, and the other
 * pages in a strip, with all of them behind the button at its end.
 */
@Composable
internal fun ProjectHead(id: String, page: ProjectPage, onBack: () -> Unit = LocalGo.current::back, end: @Composable () -> Unit = {}) {
    val go = LocalGo.current
    Watch(Screen.Projects)
    val data by LocalActions.current.loomis.projects.collectAsStateWithLifecycle()
    val projects = data?.projects.orEmpty()
    val card = projects.find { it.project.id == id }
    var changing by rememberSaveable { mutableStateOf(false) }
    FoldingHead {
        PageHead(onBack = onBack, end = {
            end()
            HeadAction(Icons.Search, "Search", go::search)
        }) {
            Column(
                Modifier.weight(1f).then(if (projects.size > 1) Modifier.press({ changing = true }, Corners.Small, label = "Change project") else Modifier).padding(start = 2.dp, top = 3.dp, bottom = 3.dp),
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(card?.project?.name.orEmpty(), Modifier.weight(1f, fill = false).semantics { heading() }, style = type(16f, Strong, -0.015f, 1.25f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (projects.size > 1) Icon(Icons.UpDown, null, Modifier.size(14.dp), tint = LoomisTheme.colors.quiet)
                }
                Quiet(page.title, size = 12.5f)
            }
        }
        OfflineBanner()
        PageStrip(id, page, card)
    }
    if (changing) {
        Picker("Which project?", projects.map { Option(it.project.id, it.project.name) { Box(Modifier.width(28.dp), Alignment.Center) { ProjectMark(it.project) } } }, setOf(id), { if (it != id) go.turn(page, it) }, { changing = false })
    }
}

/** A page of a project under its head, once it is [ready]. [side] is what stays free beside it, and [width] how wide it gets. */
@Composable
internal fun ProjectBody(
    project: String,
    page: ProjectPage,
    ready: Boolean,
    new: New? = null,
    side: Dp = 16.dp,
    width: Dp = READS,
    end: @Composable () -> Unit = {},
    content: LazyListScope.() -> Unit,
) = Floating(null, new) {
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        ProjectHead(project, page, end = end)
        if (!ready) return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxHeight().widthIn(max = width).fillMaxWidth(), contentPadding = PaddingValues(side, 8.dp, side, LocalBottomSpace.current), content = content)
        }
    }
}

/** The pages of a project side by side. The one that is open is in view, and the button at the end has them all. */
@Composable
private fun PageStrip(project: String, page: ProjectPage, card: ProjectCard?) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val pages = remember(card?.budget, card?.subscriptions) { pagesOf(card) }
    val late = late(project)
    val list = rememberLazyListState((pages.indexOf(page) - 1).coerceAtLeast(0))
    LaunchedEffect(page) { list.animateScrollToItem((pages.indexOf(page) - 1).coerceAtLeast(0)) }
    var all by rememberSaveable { mutableStateOf(false) }
    Box(Modifier.fillMaxWidth().padding(bottom = 4.dp)) {
        LazyRow(Modifier.fillMaxWidth(), list, PaddingValues(start = 16.dp, end = 72.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            items(pages, key = { it.name }) { one -> ChipButton(one.title, one == page, { if (one != page) go.turn(one, project) }, icon = one.icon) }
        }
        Box(
            Modifier.align(Alignment.CenterEnd).background(Brush.horizontalGradient(0f to colors.ground.copy(alpha = 0f), 0.4f to colors.ground)).padding(start = 22.dp, end = 12.dp)
                .press({ all = true }, Corners.Small).semantics { contentDescription = if (late) "All pages. A milestone is late" else "All pages" }.size(44.dp),
            Alignment.Center,
        ) {
            Box(Modifier.size(36.dp).card(Corners.Small), Alignment.Center) { Icon(Icons.Everything, null, Modifier.size(18.dp), tint = colors.text2) }
            if (late) Dot(colors.bad.mark, Modifier.align(Alignment.TopEnd).padding(3.dp), 9.dp)
        }
    }
    if (all) Sheet("All pages", { all = false }) { close -> SheetRows { Box(Modifier.padding(horizontal = 6.dp)) { PageGrid(project, page, card, close) } } }
}

/** The pages of a project as signs with their names, which go when one is chosen. */
@Composable
internal fun PageGrid(project: String, at: ProjectPage?, card: ProjectCard?, close: () -> Unit) {
    val go = LocalGo.current
    val late = late(project)
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        pagesOf(card).groupBy { it.about }.forEach { (about, pages) ->
            Heading(if (about) "The project" else "Its tasks", Modifier.padding(start = 4.dp))
            SignGrid(pages.map { page ->
                GridSign(page.icon, page.title, lit = page == at, warns = late && page == ProjectPage.Plans) {
                    close()
                    if (at == null) go.page(page, project) else if (at != page) go.turn(page, project)
                }
            })
        }
    }
}
