package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Plan
import com.loomis.mobile.ui.model.PlansData
import com.loomis.mobile.ui.model.Reach
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Ring
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.doneWords
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.whenWords
import com.loomis.mobile.ui.theme.DoneGreen
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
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

/** What a project works towards: its goals, and the versions it ships. */
@Composable
internal fun PlansPage(project: String) {
    Watch(Screen.Plans(project))
    val open by LocalActions.current.loomis.openPlans.collectAsStateWithLifecycle()
    val data = open[project]
    var kind by rememberSaveable { mutableStateOf(PlanKind.Milestone) }
    val go = LocalGo.current
    val new = New("New ${kind.one}") { go.open(Over.NewPlan(project, kind)) }
    ProjectBody(project, ProjectPage.Plans, data != null, new.takeIf { data?.canPlan == true }) {
        if (data == null) return@ProjectBody
        item("head") { Segments(PlanKind.entries.map { it to "${it.many} ${data.of(it).size}" }, kind, { kind = it }, Modifier.padding(bottom = 18.dp)) }
        plans(data, kind)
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
        item(reach.name) { Heading(reach.title(kind), moves().arrives().padding(start = 4.dp, bottom = 8.dp), some.size) }
        itemsIndexed(some, key = { _, one -> one.id }) { at, plan -> PanelRow(at, some.size, moves().arrives()) { PlanRow(plan, kind, data) } }
        item("${reach.name} end") { Spacer(Modifier.height(22.dp)) }
    }
    item("about") { Quiet(kind.about, Modifier.padding(horizontal = 4.dp), 13f) }
}

@Composable
private fun NoPlans(data: PlansData, kind: PlanKind) {
    val go = LocalGo.current
    val title = "No ${kind.many.lowercase()} yet"
    val margin = Modifier.layoutOut(16.dp)
    if (data.canPlan) {
        Message(kind.icon, title, "Make one, then add tasks to it here or on any task’s page.", margin, action = "New ${kind.one}") { go.open(Over.NewPlan(data.project.id, kind)) }
    } else {
        Message(kind.icon, title, "The project’s lead and the workspace’s admins make ${kind.many.lowercase()}.", margin)
    }
}

/** A plan with its day and how far it has come. */
@Composable
private fun PlanRow(plan: Plan, kind: PlanKind, data: PlansData) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val tone = when (plan.reach) {
        Reach.Late -> colors.bad
        Reach.Reached -> colors.ok
        Reach.Upcoming, Reach.Undated -> colors.info
    }
    Row(
        Modifier.fillMaxWidth().tap({ go.open(Over.Plan(data.project.id, plan.id)) }, label = "Open").parted().padding(horizontal = 14.dp, vertical = 13.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Tile(if (plan.reach == Reach.Reached) Icons.Approve else kind.icon, tone)
        Column(Modifier.weight(1f)) {
            Text(plan.name, style = type(15.5f, Medium, -0.005f, 1.3f), maxLines = 2, overflow = TextOverflow.Ellipsis)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(plan.whenWords(data.today), color = plan.ink(), style = type(13f, Medium, figures = true))
                Quiet(plan.doneWords(), size = 13f)
            }
            if (plan.about.isNotEmpty()) Text(plan.about, Modifier.padding(top = 2.dp), colors.text2, style = type(13f), maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (plan.total > 0) Meter(plan.part, if (plan.reach == Reach.Reached) DoneGreen else tone.mark, Modifier.padding(top = 9.dp).fillMaxWidth())
        }
        Icon(Icons.Next, null, Modifier.size(15.dp), tint = colors.faint)
    }
}

/** How much of it is done, from 0 to 1. */
private val Plan.part: Float get() = if (total == 0) 0f else done.toFloat() / total

@Composable
internal fun PlanRing(plan: Plan) = Ring(plan.part, plan.reach == Reach.Reached)

/** When it is, and how far it has come. */
@Composable
internal fun PlanLines(plan: Plan, today: Int) {
    Text(plan.whenWords(today), Modifier.padding(top = 1.dp), plan.ink(), style = type(14f, Medium, figures = true))
    Quiet(plan.doneWords(), size = 13.5f)
}
