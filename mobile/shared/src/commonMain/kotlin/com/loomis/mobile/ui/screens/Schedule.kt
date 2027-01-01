package com.loomis.mobile.ui.screens

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Reply
import com.loomis.mobile.core.ScheduleCall
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Dates
import com.loomis.mobile.ui.model.LinkRule
import com.loomis.mobile.ui.model.PlanLine
import com.loomis.mobile.ui.model.PlanLink
import com.loomis.mobile.ui.model.ScheduleData
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Notice
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.StatusMark
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Trouble
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.serializer

internal fun ScheduleData.line(id: String): PlanLine? = items.find { it.id == id }

internal fun Dates.words(today: Int): String = if (start == end) shortDay(end, today) else "${shortDay(start, today)} to ${shortDay(end, today)}"

/** How long the later one waits, in working days. */
internal fun gapWords(gap: Int): String = when {
    gap > 0 -> "${count(gap, "working day")} of wait"
    gap < 0 -> "overlaps by ${count(-gap, "working day")}"
    else -> "straight away"
}

/** "3 working days later than first planned". */
internal fun PlanLine.lateWords(): String? = when {
    first == null || late == 0 -> null
    late > 0 -> "${count(late, "working day")} later than first planned"
    else -> "${count(-late, "working day")} sooner than first planned"
}

/** Why the dates break a [link]; null while they keep it. */
internal fun ScheduleData.conflict(link: PlanLink): String? {
    if (link.fix == null) return null
    val (before, after) = (line(link.before) ?: return null) to (line(link.after) ?: return null)
    val (was, now) = (before.dates ?: return null) to (after.dates ?: return null)
    val held = when {
        after.key == null -> "${after.name} is ${shortDay(now.end, today)}"
        link.rule.toStart -> "${after.name} starts ${shortDay(now.start, today)}"
        else -> "${after.name} finishes ${shortDay(now.end, today)}"
    }
    val waits = if (link.rule.fromFinish) "${before.name} finishes ${shortDay(was.end, today)}" else "${before.name} starts ${shortDay(was.start, today)}"
    return "$held, but $waits."
}

/** Sends a change of the plan and says how many others moved with it. */
private fun Actions.plan(call: ScheduleCall, said: String) = send(call) { moved(it, said) }

private fun Actions.moved(reply: Reply, said: String) {
    val others = reply.read(Int.serializer()) ?: 0
    say(if (others == 0) said else "$said, ${if (others == 1) "1 other moved too" else "$others others moved too"}", reply.undo)
}

private fun Actions.moveTo(line: PlanLine, dates: Dates, today: Int) = plan(ScheduleCall.MovePlan(line.id, dates.start, dates.end), "${line.name} moved to ${dates.words(today)}")

/** The links that the dates break, each with the move that puts it right. The first one stands there; the others would push the plan itself away. */
@Composable
internal fun Conflicts(data: ScheduleData) {
    val actions = LocalActions.current
    val colors = LoomisTheme.colors
    var all by rememberSaveable { mutableStateOf(false) }
    val broken = data.links.filter { data.conflict(it) != null && it.fix != null && data.line(it.after) != null }
    Column(Modifier.padding(horizontal = 16.dp).animateContentSize(moving.defaultSpatialSpec())) {
        broken.take(if (all) broken.size else 1).forEach { link ->
            val why = data.conflict(link) ?: return@forEach
            val (after, fix) = (data.line(link.after) ?: return@forEach) to (link.fix ?: return@forEach)
            Notice(Icons.Link, "The dates break a link", why, colors.bad, Modifier.padding(bottom = 12.dp).arrives(), if (!data.canPlan) null else ({
                SmallButton("Move ${after.name} to ${shortDay(fix.start, data.today)}", { actions.moveTo(after, fix, data.today) })
            }))
        }
        if (broken.size > 1) {
            TextAction(if (all) "Show one" else "${broken.size - 1} more like this", { all = !all }, Modifier.align(Alignment.CenterHorizontally).padding(bottom = 8.dp))
        }
    }
}

private enum class DatesStep { Waits, Holds }

/** The dates of a task or milestone in the plan: whether they are locked, what it waits for and what it holds up. */
@Composable
internal fun DatesSheet(project: String, id: String, onClosed: () -> Unit) {
    Watch(Screen.Schedule(project))
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val scope = rememberCoroutineScope()
    val open by actions.loomis.openSchedules.collectAsStateWithLifecycle()
    val data = open[project]
    var refusal by remember { mutableStateOf<String?>(null) }
    var step by rememberSaveable { mutableStateOf<DatesStep?>(null) }
    // The two ends of the link that is open.
    var link by rememberSaveable { mutableStateOf<Pair<String, String>?>(null) }
    val line = data?.line(id)
    val opened = data?.links?.find { it.before == link?.first && it.after == link?.second }
    when {
        data == null -> Sheet("Dates and links", onClosed) { Quiet("Loading…", Modifier.padding(start = 22.dp, bottom = 28.dp), 15f) }
        step != null -> OtherPlan(data, id, step == DatesStep.Waits, { call ->
            refusal = null
            // The list is gone when the answer comes, so this sheet says it.
            scope.launch {
                val reply = actions.loomis.call(call)
                refusal = reply.error
                if (reply.error == null) actions.moved(reply, "Linked") else haptics.reject()
            }
        }) { step = null }
        opened != null -> LinkSheet(data, opened) { link = null }
        else -> DatesOf(data, id, line, refusal, { step = it }, { link = it.before to it.after }, onClosed)
    }
    LaunchedEffect(opened == null) { if (opened == null) link = null }
}

@Composable
private fun DatesOf(data: ScheduleData, id: String, line: PlanLine?, refusal: String?, onStep: (DatesStep) -> Unit, onLink: (PlanLink) -> Unit, onClosed: () -> Unit) {
    val actions = LocalActions.current
    Sheet(line?.name ?: "Dates and links", onClosed) {
        if (refusal != null) Trouble(refusal, Modifier.padding(horizontal = 16.dp).padding(bottom = 12.dp))
        SheetRows {
            val dates = line?.dates
            Column(Modifier.padding(start = 12.dp, end = 12.dp, bottom = 12.dp), Arrangement.spacedBy(2.dp)) {
                Text(dates?.words(data.today) ?: "No dates yet", style = type(16f, Medium, figures = true))
                line?.lateWords()?.let { late -> Quiet("$late, ${line.first?.words(data.today)}") }
            }
            if (data.canPlan && line != null) {
                SheetRow("Lock dates", "Linked changes never move them", turned = line.locked) {
                    actions.send(ScheduleCall.LockPlan(id, !line.locked), if (line.locked) "${line.name} can move again" else "${line.name} is locked")
                }
            } else if (line?.locked == true) {
                SheetRow("Dates are locked", "Linked changes never move them", onClick = null)
            }
            if (data.canPlan && line != null && dates != null) {
                val long = dates.end - dates.start
                val shift = { start: Int -> { actions.moveTo(line, Dates(start, start + long), data.today) } }
                if (line.key != null && dates.start != data.today) SheetRow("Start today", onClick = shift(data.today))
                SheetRow("Move one week later", onClick = shift(dates.start + 7))
            }
            Links("Waits for", data, data.links.filter { it.after == id }, { it.before }, onLink)
            if (data.canPlan) SheetRow("Add what it waits for", mark = { PlanMark(Icons.Plus) }) { onStep(DatesStep.Waits) }
            Links("Holds up", data, data.links.filter { it.before == id }, { it.after }, onLink)
            if (data.canPlan) SheetRow("Add what it holds up", mark = { PlanMark(Icons.Plus) }) { onStep(DatesStep.Holds) }
        }
    }
}

@Composable
private fun Links(title: String, data: ScheduleData, links: List<PlanLink>, other: (PlanLink) -> String, onLink: (PlanLink) -> Unit) {
    Heading(title, Modifier.padding(start = 12.dp, end = 12.dp, top = 14.dp, bottom = 4.dp))
    if (links.isEmpty()) return Quiet("Nothing yet", Modifier.padding(horizontal = 12.dp, vertical = 6.dp), 15f)
    links.forEach { link ->
        val line = data.line(other(link)) ?: return@forEach
        val broken = data.conflict(link)
        SheetRow(
            line.name,
            broken ?: "${link.rule.title}, ${gapWords(link.gap)}",
            color = if (broken != null) LoomisTheme.colors.bad.text else LoomisTheme.colors.text,
            mark = { PlanMark(if (line.key == null) Icons.Milestone else Icons.Link) },
        ) { onLink(link) }
    }
}

@Composable
private fun PlanMark(icon: ImageVector) = Icon(icon, null, Modifier.size(22.dp), tint = LoomisTheme.colors.text2)

/** How one waits for the other; every choice counts at once. */
@Composable
private fun LinkSheet(data: ScheduleData, link: PlanLink, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val (before, after) = data.line(link.before)?.name.orEmpty() to data.line(link.after)?.name.orEmpty()
    fun change(rule: LinkRule, gap: Int) {
        haptics.tick()
        actions.plan(ScheduleCall.LinkPlan(link.before, link.after, rule, gap), "Link changed")
    }
    Sheet("$after waits for $before", onClosed) { close ->
        SheetRows {
            data.conflict(link)?.let { why ->
                Text(why, Modifier.padding(start = 12.dp, end = 12.dp, bottom = 6.dp), LoomisTheme.colors.bad.text, style = type(15f))
                val (line, fix) = data.line(link.after) to link.fix
                if (data.canPlan && line != null && fix != null) SheetRow("Move it to ${shortDay(fix.start, data.today)}", "The first day that keeps the link") { actions.moveTo(line, fix, data.today) }
            }
            LinkRule.entries.forEach { rule ->
                if (data.canPlan || rule == link.rule) SheetRow(rule.title, chosen = rule == link.rule, onClick = { change(rule, link.gap) }.takeIf { data.canPlan && rule != link.rule })
            }
            Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                if (data.canPlan && link.gap > -data.overlapMax) IconAction(Icons.Minus, "One day less", { change(link.rule, link.gap - 1) })
                val words = gapWords(link.gap).replaceFirstChar { it.uppercase() }
                Text(words, Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, style = type(16f, Medium, figures = true), textAlign = TextAlign.Center)
                if (data.canPlan && link.gap < data.gapMax) IconAction(Icons.Plus, "One day more", { change(link.rule, link.gap + 1) })
            }
            if (data.canPlan) {
                SheetRow("Remove link", color = LoomisTheme.colors.bad.text) {
                    actions.send(ScheduleCall.UnlinkPlan(link.before, link.after), "Link removed")
                    close()
                }
            }
        }
    }
}

/** The task or milestone to wait for, or to hold up. */
@Composable
private fun OtherPlan(data: ScheduleData, id: String, waits: Boolean, onLink: (ScheduleCall) -> Unit, onClosed: () -> Unit) {
    Watch(Screen.Project(data.project.id))
    Watch(Screen.Plans(data.project.id))
    val actions = LocalActions.current
    val projects by actions.loomis.openProjects.collectAsStateWithLifecycle()
    val plans by actions.loomis.openPlans.collectAsStateWithLifecycle()
    val milestones = plans[data.project.id]?.milestones.orEmpty()
    val had = data.links.mapNotNull { if (waits && it.after == id) it.before else if (!waits && it.before == id) it.after else null } + id
    val tasks = projects[data.project.id]?.columns.orEmpty().flatMap { it.tasks }.filter { it.id !in had }
        .map { Option(it.id, it.title, "${it.key}, ${it.state.name.lowercase()}") { StatusMark(it.state, size = 22.dp) } }
    // A milestone waits for tasks, never for another milestone.
    val goals = if (milestones.any { it.id == id }) emptyList() else milestones.filter { it.id !in had }.map { Option(it.id, it.name, "Milestone") { PlanMark(Icons.Milestone) } }
    Picker(if (waits) "Waits for…" else "Holds up…", tasks + goals, emptySet(), { other ->
        val (before, after) = if (waits) other to id else id to other
        onLink(ScheduleCall.LinkPlan(before, after, LinkRule.FinishStart, 0))
    }, onClosed)
}
