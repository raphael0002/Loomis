package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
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
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Plan
import com.loomis.mobile.ui.model.PlansData
import com.loomis.mobile.ui.model.Reach
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Ring
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.doneWords
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.whenWords
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** The two kinds of plan a project has, and what they are called. */
enum class PlanKind(val one: String, val many: String, val icon: ImageVector, val about: String, val example: String) {
    Milestone(
        "milestone",
        "Milestones",
        Icons.Milestone,
        "A milestone is a goal to reach by a date. It is reached once every task in it is done.",
        "Name, for example Beta ready",
    ),
    Release(
        "release",
        "Releases",
        Icons.Release,
        "A release is a version you ship. Put its tasks inside, then mark it as released on the day.",
        "Name, for example 1.2",
    ),
}

internal fun PlansData.of(kind: PlanKind): List<Plan> = if (kind == PlanKind.Release) releases else milestones

/** What a group of them is called. */
private fun Reach.title(kind: PlanKind): String = when (this) {
    Reach.Late -> "Late"
    Reach.Upcoming -> "Upcoming"
    Reach.Undated -> "No date yet"
    Reach.Reached -> if (kind == PlanKind.Release) "Released" else "Reached"
}

@Composable
internal fun Plan.ink(): Color {
    val colors = LoomisTheme.colors
    return when (reach) {
        Reach.Late -> colors.bad.text
        Reach.Reached -> colors.ok.text
        Reach.Upcoming, Reach.Undated -> colors.text2
    }
}

/** The way to the milestones and releases of a project, with the next one named. */
@Composable
internal fun PlansEntry(project: String) {
    Watch(Screen.Plans(project))
    val go = LocalGo.current
    val open by LocalActions.current.loomis.openPlans.collectAsStateWithLifecycle()
    val data = open[project]
    val next = data?.run { milestones + releases }?.filter { it.day != null && it.reach != Reach.Reached }?.minByOrNull { it.day ?: 0 }
    val detail = if (next != null) "${next.name}, ${next.whenWords(data.today)}" else "Goals to reach and versions to ship"
    ProjectEntry(Icons.Milestone, "Milestones & releases", detail, { go.plans(project) }, if (next?.reach == Reach.Late) next.ink() else LoomisTheme.colors.quiet)
}

/** The way from a project's tasks to another of its pages. */
@Composable
internal fun ProjectEntry(icon: ImageVector, title: String, detail: String, onClick: () -> Unit, color: Color = LoomisTheme.colors.quiet) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.arrives().padding(start = 20.dp, end = 20.dp, bottom = 16.dp).fillMaxWidth().press(onClick, Corners.Control)
            .background(colors.soft, Corners.Control).heightIn(min = 62.dp).padding(start = 16.dp, top = 9.dp, end = 14.dp, bottom = 9.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        Icon(icon, null, Modifier.size(21.dp), tint = colors.text2)
        Column(Modifier.weight(1f)) {
            Text(title, style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(detail, color = color, style = type(13f, figures = true), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Icon(Icons.Next, null, Modifier.size(18.dp), tint = colors.quiet)
    }
}

/** What a project works towards: its goals, and the versions it ships. */
@Composable
internal fun PlansPage(project: String) {
    Watch(Screen.Plans(project))
    val open by LocalActions.current.loomis.openPlans.collectAsStateWithLifecycle()
    val data = open[project]
    var kind by rememberSaveable { mutableStateOf(PlanKind.Milestone) }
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
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 4.dp, bottom = under + 28.dp)) {
                item("head") { PlansHead(data, kind) { kind = it } }
                plans(data, kind)
            }
        }
    }
}

@Composable
private fun PlansHead(data: PlansData, kind: PlanKind, onKind: (PlanKind) -> Unit) {
    val go = LocalGo.current
    Column(Modifier.padding(bottom = 20.dp), Arrangement.spacedBy(14.dp)) {
        Text("Milestones & releases", Modifier.semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f))
        Segments(PlanKind.entries.map { it to "${it.many} ${data.of(it).size}" }, kind, onKind)
        Quiet(kind.about, size = 14.5f)
        if (data.canPlan && data.of(kind).isNotEmpty()) WideButton("New ${kind.one}", { go.open(Over.NewPlan(data.project.id, kind)) }, icon = Icons.Plus)
    }
}

private fun LazyListScope.plans(data: PlansData, kind: PlanKind) {
    val all = data.of(kind)
    if (all.isEmpty()) {
        item("no ${kind.many}") { NoPlans(data, kind) }
        return
    }
    Reach.entries.forEach { reach ->
        val some = all.filter { it.reach == reach }
        if (some.isEmpty()) return@forEach
        item(reach.name) { Heading(reach.title(kind), Modifier.padding(top = 4.dp, bottom = 10.dp).then(moves()), some.size) }
        items(some, key = { it.id }) { PlanCard(it, data, moves()) }
        item("${reach.name} end") { Spacer(Modifier.height(10.dp)) }
    }
}

@Composable
private fun NoPlans(data: PlansData, kind: PlanKind) {
    val go = LocalGo.current
    val title = "No ${kind.many.lowercase()} yet"
    val margin = Modifier.layoutOut(20.dp)
    if (data.canPlan) {
        Message(kind.icon, title, "Make one, then add tasks to it here or on any task’s page.", margin, action = "New ${kind.one}") { go.open(Over.NewPlan(data.project.id, kind)) }
    } else {
        Message(kind.icon, title, "The project’s lead and the workspace’s admins make ${kind.many.lowercase()}.", margin)
    }
}

@Composable
private fun PlanCard(plan: Plan, data: PlansData, modifier: Modifier) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    Row(
        modifier.padding(bottom = 10.dp).arrives().fillMaxWidth().press({ go.open(Over.Plan(data.project.id, plan.id)) }, Corners.Card, label = "Open")
            .background(colors.soft, Corners.Card).padding(16.dp),
        Arrangement.spacedBy(15.dp),
    ) {
        PlanRing(plan)
        Column(Modifier.weight(1f)) {
            Text(plan.name, style = type(16.5f, Strong, -0.01f, 1.3f), maxLines = 2, overflow = TextOverflow.Ellipsis)
            PlanLines(plan, data.today)
            if (plan.about.isNotEmpty()) Text(plan.about, Modifier.padding(top = 6.dp), colors.text2, style = type(14f), maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
internal fun PlanRing(plan: Plan) = Ring(if (plan.total == 0) 0f else plan.done.toFloat() / plan.total, plan.reach == Reach.Reached)

/** When it is, and how far it has come. */
@Composable
internal fun PlanLines(plan: Plan, today: Int) {
    Text(plan.whenWords(today), Modifier.padding(top = 1.dp), plan.ink(), style = type(14f, Medium, figures = true))
    Quiet(plan.doneWords(), size = 13.5f)
}
