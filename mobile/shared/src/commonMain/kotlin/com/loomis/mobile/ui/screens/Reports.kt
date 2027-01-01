package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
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
import com.loomis.mobile.ui.parts.ChartCard
import com.loomis.mobile.ui.parts.Clear
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.FactRow
import com.loomis.mobile.ui.parts.FactSign
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Harsh
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Line
import com.loomis.mobile.ui.parts.LineChart
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.NumberTab
import com.loomis.mobile.ui.parts.NumberTabs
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
import com.loomis.mobile.ui.parts.Week
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.hm
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.marksOf
import com.loomis.mobile.ui.parts.namesOf
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.rememberWeek
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.spokenDuration
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.target
import com.loomis.mobile.ui.parts.weekSpan
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** The weeks that wait for a yes, how the company does, and where each project stands. */
@Composable
internal fun ReportsPage() {
    Watch(Screen.Reports)
    val go = LocalGo.current
    val data by LocalActions.current.loomis.reports.collectAsStateWithLifecycle()
    var back by remember { mutableStateOf<SentWeek?>(null) }
    var sharing by rememberSaveable { mutableStateOf(false) }
    val reports = data
    Floating(null, adds = null) {
        SetupPage("Reports", ready = reports != null && LocalSession.current.loaded, end = { HeadAction(Icons.Share, "Share a report", { sharing = true }) }) {
            if (reports == null) return@SetupPage
            if (reports.canApprove) item("approvals") { Approvals(reports) { back = it } }
            if (reports.measures.isNotEmpty() && reports.weeks.isNotEmpty()) item("measures") { Measures(reports, Modifier.arrives()) }
            item("more") {
                Panel(null, Modifier.arrives().padding(top = 12.dp)) { SheetRow("Insights", "How work moves, and what stands out", mark = { Tile(Icons.Insights) }) { go.insights() } }
            }
            if (reports.projects.isNotEmpty()) item("projects") { Heading("Projects", Modifier.arrives().padding(start = 4.dp, top = 24.dp, bottom = 10.dp), reports.projects.size) }
            itemsIndexed(reports.projects, key = { _, one -> one.project.id }) { at, one ->
                PanelRow(at, reports.projects.size, Modifier.arrives()) { StandingRow(one) { go.project(one.project.id, TaskView.Overview) } }
            }
        }
    }
    back?.let { SendBackSheet(it) { back = null } }
    if (sharing) ShareSheet(null, null, 8) { sharing = false }
}

@Composable
private fun Approvals(reports: ReportsData, onBack: (SentWeek) -> Unit) = Column(Modifier.arrives().padding(bottom = 24.dp)) {
    Heading("Approvals", Modifier.padding(start = 4.dp, bottom = 10.dp), reports.approvals.size.takeIf { it > 0 })
    if (reports.approvals.isEmpty()) {
        Row(Modifier.fillMaxWidth().card().padding(14.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Tile(Icons.Approve, LoomisTheme.colors.ok)
            Column(Modifier.weight(1f)) {
                Text("All timesheets are handled", style = type(15f, Medium))
                Quiet("New ones show up here when people send their week.", size = 13f)
            }
        }
    } else {
        Shelf(322.dp, Modifier.layoutOut(16.dp), padding = PaddingValues(horizontal = 16.dp)) {
            reports.approvals.forEach { week -> key(week.user.id, week.monday) { WeekCard(week, reports.today) { onBack(week) } } }
        }
    }
}

@Composable
private fun WeekCard(week: SentWeek, today: Int, onBack: () -> Unit) {
    val colors = LoomisTheme.colors
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    var asking by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.width(312.dp).card().padding(16.dp), Arrangement.spacedBy(14.dp)) {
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

/** The last weeks in one number at a time. Press a week, or draw a finger along, to read it. */
@Composable
private fun Measures(reports: ReportsData, modifier: Modifier) {
    var kind by rememberSaveable { mutableStateOf(MeasureKind.Finished) }
    val at = rememberWeek(reports.weeks)
    val measure = reports.measures.find { it.kind == kind && it.values.isNotEmpty() } ?: reports.measures.first()
    Column(modifier, Arrangement.spacedBy(10.dp)) {
        Heading("Whole company", Modifier.padding(start = 4.dp))
        NumberTabs(reports.measures.map { NumberTab(it.kind, it.name, it.shown.getOrElse(at.at) { "…" }, it.values.isNotEmpty()) }, measure.kind) { kind = it }
        WeeksChart(measure.name, null, listOf(Line(measure.name, measure.color(), measure.values, measure.shown)), reports.weeks, reports.today, at)
    }
}

/** Lines over the last weeks, on their card. */
@Composable
internal fun WeeksChart(title: String, detail: String?, lines: List<Line>, weeks: List<Int>, today: Int, at: Week, modifier: Modifier = Modifier) =
    ChartCard(title, detail ?: at.name(weeks, today), namesOf(weeks, today), lines.map { Triple(it.name, it.color, it.shown) }, at, modifier) {
        LineChart(lines, namesOf(weeks, today), marksOf(weeks, today), at)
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
            Box(Modifier.padding(horizontal = 10.dp, vertical = 22.dp)) { PageGrid(project.id, null, open[project.id]?.card?.budget == true, close) }
        }
    }
}
