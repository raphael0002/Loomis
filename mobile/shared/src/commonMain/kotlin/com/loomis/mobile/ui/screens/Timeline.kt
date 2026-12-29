package com.loomis.mobile.ui.screens

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Bar
import com.loomis.mobile.ui.model.PlanLine
import com.loomis.mobile.ui.model.ScheduleData
import com.loomis.mobile.ui.model.TimelineData
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.fills
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.parts.weekday
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

private val DayWidth = 16.dp

/** The days a timeline draws: two weeks back and five ahead, or as far as its tasks go. */
internal fun span(data: TimelineData): IntRange {
    val first = min(data.today - 14, (data.bars.minOfOrNull { it.start } ?: data.today) - 2).coerceAtLeast(data.today - 90)
    val ends = data.bars.map { it.end } + data.milestones.map { it.day }
    return first..max(data.today + 33, (ends.maxOrNull() ?: data.today) + 10).coerceAtMost(data.today + 400)
}

/** How many of the days from [start] to [end] the timeline draws, at least one: a mistyped year is wider than a screen can hold. */
internal fun shown(start: Int, end: Int, days: IntRange): Int = (min(end, days.last) - max(start, days.first) + 1).coerceAtLeast(1)

/** A line down the timeline: today, or a milestone with its name. */
private class Mark(val at: () -> Float, val color: Color, val name: String?)

@Composable
internal fun TimelinePage(project: String) {
    Watch(Screen.Timeline(project))
    Watch(Screen.Schedule(project))
    val open by LocalActions.current.loomis.openTimelines.collectAsStateWithLifecycle()
    val data = open[project]
    val schedules by LocalActions.current.loomis.openSchedules.collectAsStateWithLifecycle()
    val plan = schedules[project]
    var first by rememberSaveable { mutableStateOf(false) }
    val density = LocalDensity.current
    val wide = with(density) { DayWidth.toPx() }
    val days = data?.let(::span)
    val scroll = rememberSaveable(days?.first, saver = ScrollState.Saver) {
        // Today starts a little in from the left, with what is under way before it.
        ScrollState(if (days == null) 0 else ((data.today - days.first + 0.5f) * wide - with(density) { 62.dp.toPx() }).toInt().coerceAtLeast(0))
    }
    val colors = LoomisTheme.colors
    val marks = if (days == null) emptyList() else {
        val today = Mark({ (data.today - days.first + 0.5f) * wide }, colors.accent, null)
        data.milestones.map { milestone ->
            key(milestone.id) {
                val at = animateFloatAsState((milestone.day - days.first + 1) * wide, moving.slowSpatialSpec())
                val late = data.risk?.milestone?.id == milestone.id
                Mark({ at.value }, if (late) colors.bad.text else colors.ok.text, milestone.name)
            }
        } + today
    }
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(colors.ground)) {
        PageHead {
            if (data == null) return@PageHead
            Row(Modifier.weight(1f).padding(start = 4.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                ProjectMark(data.project)
                Text(data.project.name, color = colors.text2, style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        OfflineBanner()
        if (data == null || days == null) return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 4.dp, bottom = under + 28.dp)) {
                item("title") { Text("Timeline", Modifier.semantics { heading() }.padding(start = 20.dp, end = 20.dp, bottom = 16.dp), style = type(27f, Strong, -0.03f, 1.16f)) }
                item("risk") { RiskCard(data) }
                if (plan != null) item("conflicts") { Conflicts(plan) }
                if (plan?.items.orEmpty().any { it.first != null }) {
                    item("first") { ChipButton("First plan", first, { first = !first }, Modifier.padding(start = 20.dp, end = 20.dp, top = 6.dp, bottom = 10.dp)) }
                }
                bars(data, days, scroll, marks, plan, first)
            }
        }
    }
}

private fun LazyListScope.bars(data: TimelineData, days: IntRange, scroll: ScrollState, marks: List<Mark>, plan: ScheduleData?, first: Boolean) {
    val lines = plan?.items.orEmpty().associateBy { it.id }
    if (data.bars.isEmpty()) {
        item("none") { Message(Icons.Calendar, "No dates yet", "Give a task a due date and it shows up here.") }
        return
    }
    item("weeks") { Weeks(data, days, scroll, marks) }
    items(data.bars, key = { it.task.id }) { bar -> BarRow(bar, data.today, days, scroll, marks, moves(), lines[bar.task.id], first) }
    item("hint") {
        Quiet("Tap a task to open it. Hold it for its dates and links.", Modifier.padding(start = 20.dp, end = 20.dp, top = 14.dp), 13f)
    }
}

/** Whether everything ends before the next milestone, and the quickest way out when it does not. */
@Composable
private fun RiskCard(data: TimelineData) {
    val actions = LocalActions.current
    val colors = LoomisTheme.colors
    val risk = data.risk
    val next = risk?.milestone ?: data.milestones.filter { it.day >= data.today }.minByOrNull { it.day } ?: return
    val day = shortDay(next.day, data.today)
    Row(
        Modifier.arrives().fillMaxWidth().padding(start = 20.dp, end = 20.dp, bottom = 14.dp).background(if (risk != null) colors.bad.fill else colors.ok.fill, Corners.Card)
            .padding(start = 16.dp, top = 14.dp, end = 14.dp, bottom = 14.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(if (risk != null) "${next.name} is at risk" else "Everything fits before ${next.name}", style = type(15f, Strong))
            Text(
                if (risk == null) "${next.name} is $day." else "${risk.title} ends ${shortDay(risk.ends, data.today)}, ${next.name} is $day.",
                color = colors.text2,
                style = type(13.5f),
            )
        }
        if (risk != null && data.canPlan) {
            SmallButton("Move it", { actions.send(Call.MoveMilestone(next.id, risk.ends), "${next.name} moved to ${shortDay(risk.ends, data.today)}") })
        }
    }
}

private fun DrawScope.lines(marks: List<Mark>, from: Float) = marks.forEach {
    val x = it.at()
    val dash = if (it.name == null) null else PathEffect.dashPathEffect(floatArrayOf(size.height / 16f, size.height / 16f))
    drawLine(it.color, Offset(x, from), Offset(x, size.height), 2.dp.toPx(), pathEffect = dash)
}

@Composable
private fun Weeks(data: TimelineData, days: IntRange, scroll: ScrollState, marks: List<Mark>) {
    val colors = LoomisTheme.colors
    Box(Modifier.arrives().fillMaxWidth().horizontalScroll(scroll)) {
        Box(Modifier.width(DayWidth * days.count()).height(52.dp).drawBehind { lines(marks, 30.dp.toPx()) }) {
            val monday = days.first + (7 - weekday(days.first)).mod(7)
            (monday..days.last step 7).forEach { day ->
                Text(shortDay(day, data.today), Modifier.offset(x = DayWidth * (day - days.first), y = 4.dp), colors.quiet, style = type(12.5f), maxLines = 1, softWrap = false)
            }
            marks.forEach { mark ->
                if (mark.name != null) {
                    Text(
                        mark.name,
                        Modifier.offset { IntOffset(mark.at().roundToInt() + 6.dp.roundToPx(), 30.dp.roundToPx()) }.background(colors.ground),
                        mark.color,
                        style = type(12.5f, Strong),
                        maxLines = 1,
                        softWrap = false,
                    )
                }
            }
        }
    }
}

/** A task as a bar from its first day to its last, its name always in view. */
@Composable
private fun BarRow(bar: Bar, today: Int, days: IntRange, scroll: ScrollState, marks: List<Mark>, modifier: Modifier, line: PlanLine?, first: Boolean) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val tone = bar.task.state.tone()
    val start = max(bar.start, days.first)
    val end = shortDay(bar.end, today)
    val locked = if (line?.locked == true) ", dates locked" else ""
    val was = line?.first.takeIf { first }
    val late = if (first) line?.lateWords()?.let { ", $it" }.orEmpty() else ""
    val lateShort = if (late.isEmpty() || line == null) "" else if (line.late > 0) ", ${count(line.late, "day")} late" else ", ${count(-line.late, "day")} early"
    Box(modifier.arrives().fillMaxWidth().horizontalScroll(scroll)) {
        Column(
            Modifier.width(DayWidth * days.count()).drawBehind { lines(marks, 0f) }
                .tap({ go.task(bar.task.id) }, label = "Open", holdLabel = "Dates and links", onHold = { go.open(Over.Dates(bar.task.project.id, bar.task.id)) })
                .semantics(mergeDescendants = true) { contentDescription = "${bar.task.title}, ${shortDay(bar.start, today)} to $end$late$locked" }
                .heightIn(min = 62.dp).padding(bottom = 6.dp),
        ) {
            Text(
                buildAnnotatedString {
                    append(bar.task.title)
                    withStyle(SpanStyle(colors.quiet, fontWeight = FontWeight.Normal)) { append(" $end$lateShort$locked") }
                },
                Modifier.offset { IntOffset(scroll.value + 20.dp.roundToPx(), 0) }.background(colors.ground).padding(top = 1.dp, end = 8.dp, bottom = 1.dp),
                style = type(14f, Medium),
                maxLines = 1,
                softWrap = false,
            )
            Box(
                Modifier.padding(top = 4.dp).offset(x = DayWidth * (start - days.first)).width(DayWidth * shown(bar.start, bar.end, days))
                    .height(18.dp).fills().clip(round(7)).background(colors.ground).background(tone.fill),
            ) { Box(Modifier.fillMaxHeight().fillMaxWidth(bar.percent / 100f).background(tone.mark)) }
            // Where it was first planned, as a thin bar under it.
            if (was != null && was.end >= days.first) {
                val from = max(was.start, days.first)
                Box(Modifier.padding(top = 3.dp).offset(x = DayWidth * (from - days.first)).width(DayWidth * shown(was.start, was.end, days)).height(4.dp).background(colors.quiet, round(2)))
            }
        }
    }
}
