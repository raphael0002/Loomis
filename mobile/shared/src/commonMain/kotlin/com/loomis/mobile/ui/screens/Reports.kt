package com.loomis.mobile.ui.screens

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableIntState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Lasts
import com.loomis.mobile.ui.model.Measure
import com.loomis.mobile.ui.model.MeasureKind
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.ReportsData
import com.loomis.mobile.ui.model.SentWeek
import com.loomis.mobile.ui.model.Standing
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Clear
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.FactRow
import com.loomis.mobile.ui.parts.FactSign
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Harsh
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.OneLine
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Shelf
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.Square
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.entrance
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.hm
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.points
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.soft
import com.loomis.mobile.ui.parts.spokenDuration
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.target
import com.loomis.mobile.ui.parts.weekSpan
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.Haptics
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type

/** The weeks that wait for a yes, how the company does, and where each project stands. */
@Composable
internal fun ReportsScreen() {
    Watch(Screen.Reports)
    val go = LocalGo.current
    val data by LocalActions.current.loomis.reports.collectAsStateWithLifecycle()
    var back by remember { mutableStateOf<SentWeek?>(null) }
    var sharing by rememberSaveable { mutableStateOf(false) }
    val reports = data
    TabPage("Reports", loaded = reports != null && LocalSession.current.loaded) {
        if (reports == null) return@TabPage
        if (reports.canApprove) {
            item("approvals") {
                Column(Modifier.arrives()) {
                    Heading("Approvals", Modifier.padding(start = 20.dp, end = 20.dp, bottom = 10.dp), reports.approvals.size.takeIf { it > 0 })
                    if (reports.approvals.isEmpty()) {
                        Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 26.dp).fillMaxWidth().background(LoomisTheme.colors.ok.fill, Corners.Card).padding(horizontal = 18.dp, vertical = 22.dp)) {
                            Text("All timesheets are handled", style = type(17f, Strong))
                            Text("New ones show up here when people send their week.", Modifier.padding(top = 3.dp), LoomisTheme.colors.text2, style = type(14f))
                        }
                    } else {
                        Shelf(322.dp, padding = PaddingValues(start = 20.dp, end = 20.dp, bottom = 26.dp)) {
                            reports.approvals.forEach { week -> key(week.user.id, week.monday) { WeekCard(week, reports.today) { back = week } } }
                        }
                    }
                }
            }
        }
        if (reports.measures.isNotEmpty() && reports.weeks.isNotEmpty()) item("measures") { Measures(reports, Modifier.arrives()) }
        item("more") {
            Column(Modifier.arrives().padding(top = 18.dp)) {
                Panel(null, Modifier.padding(horizontal = 20.dp)) {
                    SheetRow("Insights", "What stands out", mark = { Tile(Icons.Reports) }) { go.insights() }
                    SheetRow("Share a report", "As a file for a spreadsheet", mark = { Tile(Icons.Share) }) { sharing = true }
                }
            }
        }
        if (reports.projects.isNotEmpty()) item("projects") { Heading("Projects", Modifier.arrives().padding(start = 20.dp, end = 20.dp, top = 28.dp, bottom = 10.dp)) }
        itemsIndexed(reports.projects, key = { _, one -> one.project.id }) { at, one ->
            PanelRow(at, reports.projects.size, Modifier.arrives().padding(horizontal = 20.dp)) { StandingRow(one) { go.open(Over.Facts(one.project)) } }
        }
    }
    back?.let { SendBackSheet(it) { back = null } }
    if (sharing) ShareSheet(null, null, 8) { sharing = false }
}

@Composable
private fun WeekCard(week: SentWeek, today: Int, onBack: () -> Unit) {
    val colors = LoomisTheme.colors
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    var asking by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.width(312.dp).background(colors.soft, Corners.Card).padding(16.dp), Arrangement.spacedBy(14.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Avatar(week.user, size = 42.dp)
            Column(Modifier.weight(1f)) {
                Text(week.user.name, style = type(15.5f, Strong), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Quiet(weekSpan(week.monday, today), size = 13f)
            }
            week.minutes?.let { Text(hm(it), Modifier.semantics { contentDescription = spokenDuration(it) }, style = type(17f, Strong, figures = true)) }
        }
        if (week.note.isNotEmpty()) Text(week.note, color = colors.text2, style = type(14f), maxLines = 3, overflow = TextOverflow.Ellipsis)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            HalfButton("Send back", Clear, colors.text, Modifier.weight(1f).border(1.5.dp, colors.edge, CircleShape), onBack)
            HalfButton("Approve", colors.main, colors.onMain, Modifier.weight(1f)) { asking = true }
        }
    }
    if (!asking) return
    Confirm(
        "Approve ${week.user.first}’s week?",
        "${weekSpan(week.monday, today)} is closed then: its time can’t be changed any more.",
        "Approve",
        {
            haptics.confirm()
            sending.send(Call.DecideWeek(week.user.id, week.monday, approve = true), "${week.user.first}’s week is approved") { }
        },
        { asking = false },
        needs = true,
    )
}

@Composable
private fun HalfButton(text: String, fill: Color, ink: Color, modifier: Modifier, onClick: () -> Unit) = Box(
    modifier.press(onClick, CircleShape).background(fill, CircleShape).heightIn(min = 48.dp).padding(horizontal = 10.dp),
    Alignment.Center,
) { OneLine(text, style = type(14.5f, Medium), color = ink) }

/** Says what should change before the week goes back. */
@Composable
private fun SendBackSheet(week: SentWeek, onClosed: () -> Unit) {
    val note = rememberTextFieldState()
    val sending = rememberOnce()
    Sheet("Send the week back to ${week.user.first}?", onClosed) { close ->
        Form({
            Harsh("Send back", {
                sending.send(Call.DecideWeek(week.user.id, week.monday, approve = false, note.text.trim().toString()), "Sent back to ${week.user.first}") { close() }
            }, close, enabled = !sending.busy)
        }) {
            Text("They are told, and can change its time and send it again.", color = LoomisTheme.colors.text2, style = type(15.5f, line = 1.5f))
            SoftField(note, "What should change?", Modifier.fillMaxWidth())
        }
    }
}

private val Measure.name: String
    get() = when (kind) {
        MeasureKind.Finished -> "Finished"
        MeasureKind.Hours -> "Hours"
        MeasureKind.Spent -> "Spent"
    }

@Composable
private fun Measure.color(): Color = LoomisTheme.colors.chosen(
    when (kind) {
        MeasureKind.Finished -> "#6366F1"
        MeasureKind.Hours -> "#EA580C"
        MeasureKind.Spent -> "#0D9488"
    },
)

/** The week a chart is read at. */
@Stable
internal class Week(chosen: MutableIntState, private val haptics: Haptics) {
    var at by chosen
        private set

    fun pick(week: Int) {
        if (week == at) return
        haptics.tick()
        at = week
    }

    fun name(weeks: List<Int>, today: Int): String = if (at == weeks.lastIndex) "This week" else "Week of ${shortDay(weeks[at], today)}"
}

@Composable
internal fun rememberWeek(weeks: List<Int>): Week {
    val haptics = LocalHaptics.current
    val chosen = rememberSaveable(weeks) { mutableIntStateOf(weeks.lastIndex) }
    return remember(chosen, haptics) { Week(chosen, haptics) }
}

internal class NumberTab<T>(val value: T, val name: String, val number: String, val enabled: Boolean = true)

/** A few numbers of which one is shown in full below. */
@Composable
internal fun <T> NumberTabs(tabs: List<NumberTab<T>>, chosen: T, onChoose: (T) -> Unit) {
    val colors = LoomisTheme.colors
    val haptics = LocalHaptics.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp).selectableGroup(), Arrangement.spacedBy(8.dp)) {
        tabs.forEach { tab ->
            val on = tab.value == chosen
            val fill by animateColorAsState(if (on) colors.info.fill else colors.soft, tween(180))
            Column(
                Modifier.weight(1f).press(
                    {
                        haptics.tick()
                        onChoose(tab.value)
                    },
                    Corners.Control,
                    enabled = tab.enabled,
                    role = Role.Tab,
                ).semantics { selected = on }.background(fill, Corners.Control).border(1.5.dp, if (on) colors.info.mark else fill, Corners.Control).padding(horizontal = 12.dp, vertical = 11.dp),
            ) {
                OneLine(tab.name, style = type(13f), color = colors.quiet)
                OneLine(tab.number, style = type(20f, Strong, -0.025f, figures = true))
            }
        }
    }
}

/** The last weeks in one number at a time. Press a week, or draw a finger along, to read it. */
@Composable
private fun Measures(reports: ReportsData, modifier: Modifier) {
    var kind by rememberSaveable { mutableStateOf(MeasureKind.Finished) }
    val at = rememberWeek(reports.weeks)
    val measure = reports.measures.find { it.kind == kind && it.values.isNotEmpty() } ?: reports.measures.first()
    Column(modifier) {
        Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Heading("Whole company", Modifier.weight(1f))
            Quiet(at.name(reports.weeks, reports.today), size = 13.5f)
        }
        NumberTabs(reports.measures.map { NumberTab(it.kind, it.name, it.shown.getOrElse(at.at) { "…" }, it.values.isNotEmpty()) }, measure.kind) { kind = it }
        Chart(measure.color(), measure.values, measure.shown, reports.weeks, reports.today, at)
    }
}

/** How steep the line is at each point, so that it never swings past the values it joins. */
internal fun slopes(points: List<Offset>): List<Float> {
    val between = points.zipWithNext { a, b -> (b.y - a.y) / (b.x - a.x) }
    return points.indices.map { i ->
        val before = between.getOrNull(i - 1) ?: return@map between.firstOrNull() ?: 0f
        val after = between.getOrNull(i) ?: return@map before
        if (before * after <= 0f) 0f else 2f / (1f / before + 1f / after)
    }
}

private fun line(points: List<Offset>) = Path().apply {
    val steep = slopes(points)
    moveTo(points[0].x, points[0].y)
    points.zipWithNext().forEachIndexed { i, (a, b) ->
        val third = (b.x - a.x) / 3
        cubicTo(a.x + third, a.y + steep[i] * third, b.x - third, b.y - steep[i + 1] * third, b.x, b.y)
    }
}

/** Which weeks have their name below: every second one is what fits, or each of a few. */
internal fun named(i: Int, weeks: Int): Boolean = weeks <= 4 || i % 2 == 1

/** A line through the [values] of the [weeks]; one that has none is left out. The [plan] is dashed. */
@Composable
internal fun Chart(color: Color, values: List<Long?>, shown: List<String>, weeks: List<Int>, today: Int, week: Week, plan: List<Long> = emptyList()) {
    val colors = LoomisTheme.colors
    val at = week.at
    val most = (values.filterNotNull() + plan).maxOrNull().let { it ?: 0L }.coerceAtLeast(1L) * 1.12f
    val part = { i: Int -> (i + 0.5f) / weeks.size }
    val up = { value: Long? -> (146f - ((value ?: 0L).coerceAtLeast(0L) / most) * 140f) / 150f }
    val x by animateFloatAsState(part(at), moving.defaultEffectsSpec())
    val y by animateFloatAsState(up(values.getOrNull(at)), moving.defaultEffectsSpec())
    Entering {
        val along = entrance(900, CubicBezierEasing(0.4f, 0.1f, 0.2f, 1f))
        Box(
            Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, top = 16.dp).height(176.dp).pointerInput(weeks) {
                detectHorizontalDragGestures { change, _ -> week.pick((change.position.x / size.width * weeks.size).toInt().coerceIn(weeks.indices)) }
            },
        ) {
            Canvas(Modifier.fillMaxWidth().height(150.dp)) {
                fun through(values: List<Long?>): Path? {
                    val points = weeks.indices.mapNotNull { i -> values.getOrNull(i)?.let { Offset(part(i) * size.width, up(it) * size.height) } }
                    if (points.isEmpty()) return null
                    return line(listOf(Offset(0f, points.first().y)) + points + Offset(size.width, points.last().y))
                }
                through(plan)?.let { drawPath(it, colors.quiet, style = Stroke(1.5.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(5.dp.toPx(), 5.dp.toPx())))) }
                val path = through(values) ?: return@Canvas
                clipRect(-9.dp.toPx(), -9.dp.toPx(), size.width * along() + 9.dp.toPx() * along(), size.height + 9.dp.toPx()) {
                    val area = Path().apply {
                        addPath(path)
                        lineTo(size.width, size.height)
                        lineTo(0f, size.height)
                        close()
                    }
                    drawPath(area, color, 0.14f)
                    drawPath(path, color, style = Stroke(3.dp.toPx(), cap = StrokeCap.Round))
                }
                if (values.getOrNull(at) == null) return@Canvas
                val dot = Offset(x * size.width, y * size.height)
                drawCircle(color, 8.dp.toPx(), dot)
                drawCircle(colors.ground, 4.dp.toPx(), dot)
            }
            Row(Modifier.fillMaxSize().selectableGroup()) {
                weeks.forEachIndexed { i, monday ->
                    Box(
                        Modifier.weight(1f).fillMaxHeight().selectable(i == at, remember { MutableInteractionSource() }, null, role = Role.Tab) { week.pick(i) }
                            .semantics { contentDescription = "Week of ${shortDay(monday, today)}, ${shown.getOrElse(i) { "None" }}" },
                        Alignment.BottomCenter,
                    ) {
                        if (named(i, weeks.size)) {
                            Text(
                                shortDay(monday, today),
                                Modifier.clearAndSetSemantics { }.wrapContentWidth(unbounded = true),
                                if (i == at) colors.text else colors.quiet,
                                style = type(12f),
                                maxLines = 1,
                                softWrap = false,
                            )
                        }
                    }
                }
            }
        }
    }
}

/** What to say about a project in a word or two, and in which tone. */
@Composable
internal fun Standing.word(): Pair<String, Color>? {
    val colors = LoomisTheme.colors
    if ((used ?: 0) > 100) return "Over budget" to colors.bad.text
    val health = health ?: return null
    return health.label to colors.health(health).text
}

@Composable
private fun StandingRow(standing: Standing, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    val color = colors.chosen(standing.project.color)
    val percent = standing.used ?: standing.progress.percent
    Column(
        Modifier.fillMaxWidth().tap(onClick, Corners.Control).heightIn(min = 70.dp).padding(horizontal = 12.dp, vertical = 10.dp),
        Arrangement.spacedBy(9.dp, Alignment.CenterVertically),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
            Square(color, size = 10.dp)
            Text(standing.project.name, Modifier.weight(1f), style = type(16f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            standing.word()?.let { (text, tint) -> Text(text, color = tint, style = type(13.5f, Medium)) }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Meter(percent / 100f, color, Modifier.weight(1f))
            Text(
                "$percent%",
                Modifier.widthIn(min = 42.dp).semantics { contentDescription = if (standing.used != null) "$percent% of the budget used" else "$percent% done" },
                colors.quiet,
                textAlign = TextAlign.End,
                style = type(13.5f, figures = true),
            )
        }
    }
}

/** A project in a few facts, and the ways into it. */
@Composable
internal fun ProjectFacts(project: ProjectRef, onClosed: () -> Unit) {
    Watch(Screen.Project(project.id, facts = true))
    val go = LocalGo.current
    val here = LocalHere.current
    val open by LocalActions.current.loomis.openProjects.collectAsStateWithLifecycle()
    val standing = open[project.id]?.standing
    Sheet(project.name, onClosed) { close ->
        SheetRows {
            if (standing == null) {
                Loading()
            } else {
                Panel(null, Modifier.padding(horizontal = 10.dp)) {
                    standing.word()?.let { (text, tint) -> FactRow("Health", text, null, tint) { FactSign(Icons.Check) } }
                    standing.used?.let { FactRow("Budget", listOfNotNull(standing.budget, "$it%").joinToString(" \u00b7 "), null) { FactSign(Icons.Coins) } }
                    val lasts = when (val lasts = standing.lasts) {
                        null -> null
                        Lasts.UsedUp -> "Used up"
                        Lasts.Open -> "No end in sight"
                        is Lasts.Until -> shortDay(lasts.day, here.today)
                    }
                    lasts?.let { FactRow("Budget lasts until", it, null) { FactSign(Icons.Clock) } }
                    FactRow("Tasks finished", "${standing.progress.done} of ${standing.progress.total}", null) { FactSign(Icons.Tasks) }
                    FactRow("Next milestone", standing.next?.let { "${it.name}, ${shortDay(it.day, here.today)}" } ?: "No dates set", null) { FactSign(Icons.Milestone) }
                    standing.target?.let { FactRow("Target date", shortDay(it, here.today), null) { FactSign(Icons.Calendar) } }
                }
            }
            Panel("Open", Modifier.padding(start = 10.dp, end = 10.dp, top = 22.dp)) {
                SheetRow("Board", mark = { Tile(Icons.Cards) }) { close(); go.project(project.id, TaskView.Board) }
                SheetRow("Timeline", mark = { Tile(Icons.Timeline) }) { close(); go.timeline(project.id) }
                SheetRow("Milestones & releases", mark = { Tile(Icons.Milestone) }) { close(); go.plans(project.id) }
                SheetRow("Insights", mark = { Tile(Icons.Reports) }) { close(); go.insights(project.id) }
                if (open[project.id]?.card?.budget == true) SheetRow("Budget", mark = { Tile(Icons.Coins) }) { close(); go.budget(project.id) }
            }
        }
    }
}
