package com.loomis.mobile.ui.screens

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Bar
import com.loomis.mobile.ui.model.PlanLine
import com.loomis.mobile.ui.model.PlanLink
import com.loomis.mobile.ui.model.TimelineData
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MONTHS
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Notice
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.before
import com.loomis.mobile.ui.parts.civil
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.fills
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.parts.underline
import com.loomis.mobile.ui.parts.weekday
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** How wide a day is drawn, by how much time should fit on the screen. */
private enum class Zoom(val day: Dp) { Week(40.dp), Month(16.dp), Quarter(6.dp) }

/** How much of what was before today stays in view. */
private val BEFORE = 62.dp

/** The days a timeline draws: two weeks back and five ahead, or as far as its tasks go. */
internal fun span(data: TimelineData): IntRange {
    val first = min(data.today - 14, (data.bars.minOfOrNull { it.start } ?: data.today) - 2).coerceAtLeast(data.today - 90)
    val ends = data.bars.map { it.end } + data.milestones.map { it.day }
    return first..max(data.today + 33, (ends.maxOrNull() ?: data.today) + 10).coerceAtMost(data.today + 400)
}

/** How many of the days from [start] to [end] the timeline draws, at least one: a mistyped year is wider than a screen can hold. */
internal fun shown(start: Int, end: Int, days: IntRange): Int = (min(end, days.last) - max(start, days.first) + 1).coerceAtLeast(1)

/** The part of a link that is drawn in one row: on its way from the day [from] to the day [to], up or [down] the list. */
internal class Tie(val link: PlanLink, val part: TiePart, val from: Int, val to: Int, val down: Boolean)

internal enum class TiePart { Leaves, Passes, Arrives }

/** What each row, by its number, draws of the [links] between the [bars]. */
internal fun ties(bars: List<Bar>, links: List<PlanLink>): Map<Int, List<Tie>> {
    val rows = bars.withIndex().associate { (at, bar) -> bar.task.id to at }
    return buildMap<Int, MutableList<Tie>> {
        links.forEach { link ->
            val (one, other) = (rows[link.before] ?: return@forEach) to (rows[link.after] ?: return@forEach)
            // A bar ends with its last day, so what leaves there starts a day later.
            val from = bars[one].let { if (link.rule.fromFinish) it.end + 1 else it.start }
            val to = bars[other].let { if (link.rule.toStart) it.start else it.end + 1 }
            (min(one, other)..max(one, other)).forEach { at ->
                val part = if (at == one) TiePart.Leaves else if (at == other) TiePart.Arrives else TiePart.Passes
                getOrPut(at) { mutableListOf() } += Tie(link, part, from, to, other > one)
            }
        }
    }
}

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
    var zoom by rememberSaveable { mutableStateOf(Zoom.Month) }
    val density = LocalDensity.current
    val wide = with(density) { zoom.day.toPx() }
    val before = with(density) { BEFORE.toPx() }
    val days = data?.let(::span)
    // The day at the left edge, which stays there when the days get wider. Today starts a little in from it.
    var left by rememberSaveable(days?.first) { mutableStateOf<Float?>(null) }
    val scroll = rememberSaveable(days?.first, zoom, saver = ScrollState.Saver) {
        ScrollState(if (days == null) 0 else (left?.let { it * wide } ?: ((data.today - days.first + 0.5f) * wide - before)).toInt().coerceAtLeast(0))
    }
    val scope = rememberCoroutineScope()
    val marks = if (data == null || days == null) emptyList() else marks(data, days, wide)
    val come = remember(zoom) { Animatable(0.2f) }
    LaunchedEffect(come) { come.animateTo(1f, tween(260)) }
    ProjectBody(project, ProjectPage.Timeline, data != null, adding(Tab.Tasks), side = 0.dp, width = Dp.Unspecified) {
        if (data == null || days == null) return@ProjectBody
        item("risk") { RiskCard(data) }
        if (plan != null) item("conflicts") { Conflicts(plan) }
        if (data.bars.isEmpty()) return@ProjectBody item("none") { Message(Icons.Calendar, "No dates yet", "Give a task a due date and it shows up here.") }
        item("zoom") {
            Row(Modifier.padding(start = 16.dp, end = 12.dp, bottom = 10.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                Segments(Zoom.entries.map { it to it.name }, zoom, {
                    left = scroll.value / wide
                    zoom = it
                }, Modifier.weight(1f))
                ChipButton("Today", false, { scope.launch { scroll.animateScrollTo(((data.today - days.first + 0.5f) * wide - before).toInt()) } })
                if (plan?.items.orEmpty().any { it.first != null }) {
                    IconAction(Icons.History, "Show the first plan", { first = !first }, Modifier.semantics { selected = first }, 22.dp, if (first) LoomisTheme.colors.link else LoomisTheme.colors.text2)
                }
            }
        }
        val scale = Scale(days, zoom, scroll, marks) { come.value }
        stickyHeader("weeks") { Weeks(data, scale) }
        val lines = plan?.items.orEmpty().associateBy { it.id }
        val ties = ties(data.bars, plan?.links.orEmpty())
        itemsIndexed(data.bars, key = { _, one -> one.task.id }) { at, bar -> BarRow(bar, data.today, scale, moves(), lines[bar.task.id], first, ties[at].orEmpty()) }
        item("hint") { Quiet("Tap a task to open it. Hold it for its dates and links.", Modifier.padding(start = 16.dp, end = 16.dp, top = 14.dp), 13f) }
    }
}

/** Today and the milestones, which glide to their new day when they are moved. */
@Composable
private fun marks(data: TimelineData, days: IntRange, wide: Float): List<Mark> {
    val colors = LoomisTheme.colors
    val goals = data.milestones.map { milestone ->
        key(milestone.id) {
            val at = animateFloatAsState((milestone.day - days.first + 1).toFloat(), moving.slowSpatialSpec())
            Mark({ at.value * wide }, if (data.risk?.milestone?.id == milestone.id) colors.bad.text else colors.ok.text, milestone.name)
        }
    }
    return goals + Mark({ (data.today - days.first + 0.5f) * wide }, colors.accent, null)
}

/** What all rows of the timeline share: the days they draw, how wide each is, and how far they are scrolled. */
private class Scale(val days: IntRange, val zoom: Zoom, val scroll: ScrollState, val marks: List<Mark>, val come: () -> Float) {
    val day get() = zoom.day
    val wide get() = zoom.day * days.count()
    fun x(at: Int): Dp = zoom.day * (at - days.first)
}

/** Whether everything ends before the next milestone, and the quickest way out when it does not. */
@Composable
private fun RiskCard(data: TimelineData) {
    val actions = LocalActions.current
    val colors = LoomisTheme.colors
    val risk = data.risk
    val next = risk?.milestone ?: data.milestones.filter { it.day >= data.today }.minByOrNull { it.day } ?: return
    val day = shortDay(next.day, data.today)
    Notice(
        if (risk != null) Icons.Warning else Icons.Milestone,
        if (risk != null) "${next.name} is at risk" else "Everything fits before ${next.name}",
        if (risk == null) "${next.name} is $day." else "${risk.title} ends ${shortDay(risk.ends, data.today)}, ${next.name} is $day.",
        if (risk != null) colors.bad else colors.ok,
        Modifier.arrives().padding(start = 16.dp, end = 16.dp, bottom = 16.dp),
        if (risk != null && data.canPlan) ({
            SmallButton("Move it", { actions.send(Call.MoveMilestone(next.id, risk.ends), "${next.name} moved to ${shortDay(risk.ends, data.today)}") })
        }) else null,
    )
}

private fun DrawScope.lines(marks: List<Mark>, from: Float) = marks.forEach {
    val x = it.at()
    val dash = if (it.name == null) null else PathEffect.dashPathEffect(floatArrayOf(size.height / 16f, size.height / 16f))
    drawLine(it.color, Offset(x, from), Offset(x, size.height), 2.dp.toPx(), pathEffect = dash)
}

/** The days that nobody works, a shade darker. */
private fun DrawScope.weekends(scale: Scale, shade: Color) {
    if (scale.zoom == Zoom.Quarter) return
    val wide = scale.day.toPx()
    val saturday = (SATURDAY - weekday(scale.days.first)).mod(7)
    (saturday..scale.days.last - scale.days.first step 7).forEach { drawRect(shade, Offset(it * wide, 0f), Size(2 * wide, size.height)) }
}

private const val SATURDAY = 5

/** The months and days over the rows, and what the milestones are called. They stay while the rows go under them. */
@Composable
private fun Weeks(data: TimelineData, scale: Scale) {
    val colors = LoomisTheme.colors
    val line = 20.dp * LocalDensity.current.fontScale.coerceIn(1f, 2f)
    val goals = scale.marks.filter { it.name != null }
    Box(Modifier.fillMaxWidth().background(colors.ground).underline().horizontalScroll(scale.scroll)) {
        Box(Modifier.width(scale.wide).height(line * (if (goals.isEmpty()) 2 else 3) + 6.dp).graphicsLayer { alpha = scale.come() }.drawBehind { lines(scale.marks, (line * 2).toPx()) }) {
            months(scale.days).forEach { (from, to) ->
                val (year, month) = civil(from)
                // Its name stays in view for as long as one of its days is.
                Text(
                    "${MONTHS[month - 1]} $year",
                    Modifier.offset {
                        val (first, last) = scale.x(from).roundToPx() to scale.x(to + 1).roundToPx() - 120.dp.roundToPx()
                        IntOffset(scale.scroll.value.coerceIn(first, max(first, last)) + 16.dp.roundToPx(), 0)
                    },
                    style = type(13f, Strong),
                    maxLines = 1,
                    softWrap = false,
                )
            }
            val monday = scale.days.first + (7 - weekday(scale.days.first)).mod(7)
            (if (scale.zoom == Zoom.Week) scale.days else monday..scale.days.last step 7).forEach { day ->
                val now = day == data.today
                Text(
                    "${civil(day).third}",
                    Modifier.offset(x = scale.x(day), y = line).then(if (scale.zoom == Zoom.Week) Modifier.width(scale.day) else Modifier),
                    if (now) colors.link else colors.quiet,
                    style = type(12f, if (now) Strong else FontWeight.Normal, figures = true),
                    textAlign = if (scale.zoom == Zoom.Week) TextAlign.Center else null,
                    maxLines = 1,
                    softWrap = false,
                )
            }
            goals.forEach { mark ->
                Text(
                    mark.name.orEmpty(),
                    Modifier.offset { IntOffset(mark.at().roundToInt() + 6.dp.roundToPx(), (line * 2).roundToPx()) }.background(colors.ground),
                    mark.color,
                    style = type(12f, Strong),
                    maxLines = 1,
                    softWrap = false,
                )
            }
        }
    }
}

/** The first and last drawn day of each month in [days]. */
internal fun months(days: IntRange): List<Pair<Int, Int>> {
    val firsts = days.filter { it == days.first || civil(it).third == 1 }
    return firsts.mapIndexed { at, day -> day to (firsts.getOrNull(at + 1)?.minus(1) ?: days.last) }
}

/** How far the middle of a bar is above the foot of its row, and how tall it is. */
private val MIDDLE = 19.dp
private val BAR = 22.dp

/** A task as a bar from its first day to its last, its name always in view. */
@Composable
private fun BarRow(bar: Bar, today: Int, scale: Scale, modifier: Modifier, line: PlanLine?, first: Boolean, ties: List<Tie>) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val tone = bar.task.state.tone()
    val days = scale.days
    val end = shortDay(bar.end, today)
    val locked = if (line?.locked == true) ", dates locked" else ""
    val was = line?.first.takeIf { first }
    val late = if (first) line?.lateWords()?.let { ", $it" }.orEmpty() else ""
    val lateShort = if (late.isEmpty() || line == null) "" else if (line.late > 0) ", ${count(line.late, "day")} late" else ", ${count(-line.late, "day")} early"
    val long = scale.day * shown(bar.start, bar.end, days)
    Box(modifier.arrives().fillMaxWidth().underline().horizontalScroll(scale.scroll)) {
        Column(
            Modifier.width(scale.wide).graphicsLayer { alpha = scale.come() }.drawBehind {
                weekends(scale, colors.soft)
                lines(scale.marks, 0f)
                ties.forEach { tie(it, scale, if (it.link.fix != null) colors.bad.mark else colors.faint) }
            }
                .tap({ go.task(bar.task.id) }, label = "Open", holdLabel = "Dates and links", onHold = { go.open(Over.Dates(bar.task.project.id, bar.task.id)) })
                .semantics(mergeDescendants = true) { contentDescription = "${bar.task.title}, ${shortDay(bar.start, today)} to $end$late$locked" }
                .heightIn(min = 64.dp),
            Arrangement.Bottom,
        ) {
            Text(
                buildAnnotatedString {
                    append(bar.task.title)
                    withStyle(SpanStyle(colors.quiet, fontWeight = FontWeight.Normal)) { append("  $end$lateShort$locked") }
                },
                Modifier.padding(top = 7.dp).offset { IntOffset(scale.scroll.value + 12.dp.roundToPx(), 0) }.background(colors.ground.copy(alpha = 0.9f), round(6)).padding(horizontal = 4.dp, vertical = 1.dp),
                style = type(13.5f, Medium),
                maxLines = 1,
                softWrap = false,
            )
            Box(
                Modifier.padding(top = 4.dp).offset(x = scale.x(max(bar.start, days.first))).width(long)
                    .height(BAR).fills().clip(round(7)).background(colors.ground).background(tone.mark.copy(alpha = 0.28f)),
            ) {
                Box(Modifier.fillMaxHeight().fillMaxWidth(bar.percent / 100f).background(tone.mark))
                bar.task.assignee?.takeIf { long >= 44.dp }?.let { Avatar(it, Modifier.align(Alignment.CenterEnd).padding(end = 2.dp), size = 18.dp) }
            }
            // Where it was first planned, as a thin bar under it.
            Box(Modifier.height(MIDDLE - BAR / 2)) {
                if (was != null && was.end >= days.first) {
                    Box(Modifier.padding(top = 2.dp).offset(x = scale.x(max(was.start, days.first))).width(scale.day * shown(was.start, was.end, days)).height(4.dp).background(colors.quiet, round(2)))
                }
            }
        }
    }
}

/** The part of a link in one row: out of a bar, down or up past others, and into the side of the one that waits. */
private fun DrawScope.tie(tie: Tie, scale: Scale, color: Color) {
    val (near, turn) = 7.dp.toPx() to 5.dp.toPx()
    val middle = size.height - MIDDLE.toPx()
    val out = scale.x(tie.from).toPx()
    val x = if (tie.link.rule.fromFinish) out + near else out - near
    val (edge, far) = if (tie.down) 0f to size.height else size.height to 0f
    val path = Path()
    when (tie.part) {
        TiePart.Leaves -> { path.moveTo(out, middle); path.lineTo(x, middle); path.lineTo(x, far) }
        TiePart.Passes -> { path.moveTo(x, 0f); path.lineTo(x, size.height) }
        TiePart.Arrives -> {
            val into = scale.x(tie.to).toPx()
            val side = if (tie.link.rule.toStart) -1f else 1f
            path.moveTo(x, edge)
            // It goes round a bar that starts before it got there.
            if ((into - x) * side > -near) {
                val round = middle - (if (tie.down) 1f else -1f) * 15.dp.toPx()
                path.lineTo(x, round)
                path.lineTo(into + side * (near + turn), round)
                path.lineTo(into + side * (near + turn), middle)
            } else {
                path.lineTo(x, middle)
            }
            path.lineTo(into, middle)
            path.moveTo(into + side * turn, middle - turn * 0.8f)
            path.lineTo(into, middle)
            path.lineTo(into + side * turn, middle + turn * 0.8f)
        }
    }
    drawPath(path, color, style = Stroke(1.5.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
}
