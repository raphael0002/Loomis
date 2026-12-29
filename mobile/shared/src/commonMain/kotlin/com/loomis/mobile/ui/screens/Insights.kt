package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentWidth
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
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.link
import com.loomis.mobile.ui.model.Busy
import com.loomis.mobile.ui.model.Figures
import com.loomis.mobile.ui.model.Finding
import com.loomis.mobile.ui.model.FindingKind
import com.loomis.mobile.ui.model.InsightsData
import com.loomis.mobile.ui.model.Lasts
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.ProjectGain
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.ReportOf
import com.loomis.mobile.ui.model.SharedReport
import com.loomis.mobile.ui.model.Spending
import com.loomis.mobile.ui.model.TimePart
import com.loomis.mobile.ui.model.TrendKind
import com.loomis.mobile.ui.model.WorkStage
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Square
import com.loomis.mobile.ui.parts.Waiting
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.target
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.DoneGreen
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** How work moves through a project, or through all of them: what stands out, how it went week by week, and where time and money go. */
@Composable
internal fun InsightsPage(start: String?) {
    var project by rememberSaveable { mutableStateOf(start) }
    var weeks by rememberSaveable { mutableIntStateOf(8) }
    var sharing by rememberSaveable { mutableStateOf(false) }
    Watch(Screen.Insights(project, weeks))
    val loomis = LocalActions.current.loomis
    val open by loomis.openInsights.collectAsStateWithLifecycle()
    // A project that is gone leaves those of all.
    LaunchedEffect(loomis) { loomis.gone.collect { if (it is Screen.Insights && it.project == project) project = null } }
    val data = open[project]
    // The projects stay above the page while another one arrives.
    val projects = (data ?: open.values.firstOrNull())?.projects
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead(end = { IconAction(Icons.Share, "Share a report", { sharing = true }, size = 22.dp) }) { Spacer(Modifier.weight(1f)) }
        OfflineBanner()
        if (projects == null) return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 4.dp, bottom = under + 28.dp)) {
                item("head") {
                    Text("Insights", Modifier.padding(start = 20.dp, end = 20.dp, bottom = 14.dp).semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f))
                    Scopes(projects, project) { project = it }
                    Segments(listOf(4 to "4 weeks", 8 to "8 weeks"), weeks, { weeks = it }, Modifier.padding(start = 20.dp, end = 20.dp, bottom = 22.dp))
                }
                when (data?.state) {
                    null, Figures.Loading -> item("loading") { Working() }
                    Figures.Hidden -> item("hidden") { Message(Icons.Lock, "Nothing to see here", "Insights are for project members.") }
                    Figures.Ready -> ready(data)
                }
            }
        }
    }
    if (sharing) ShareSheet(project, projects.orEmpty().find { it.id == project }?.name, weeks) { sharing = false }
}

@Composable
private fun Scopes(projects: List<ProjectRef>, chosen: String?, onChoose: (String?) -> Unit) {
    val at = projects.indexOfFirst { it.id == chosen }
    LazyRow(
        Modifier.fillMaxWidth().padding(bottom = 14.dp),
        rememberLazyListState(at + 1),
        PaddingValues(horizontal = 20.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item("all") { ChipButton("All projects", chosen == null, { onChoose(null) }, strong = true) }
        items(projects, key = { it.id }) { ChipButton(it.name, it.id == chosen, { onChoose(it.id) }, color = LoomisTheme.colors.chosen(it.color), strong = true) }
    }
}

/** The server works the figures out, so without it there are none. */
@Composable
private fun Working() {
    if (LocalSession.current.link == Link.Offline) return Message(Icons.Offline, "You are offline", "The figures come back when you are online.")
    Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 28.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
        Waiting()
        Quiet("Working out the figures…", size = 15f)
    }
}

private fun LazyListScope.ready(data: InsightsData) {
    /** A part of the page, with its name above. */
    fun part(name: String, detail: String? = null, content: @Composable ColumnScope.() -> Unit) = item(name) {
        Column(Modifier.arrives().fillMaxWidth().padding(start = 20.dp, end = 20.dp, bottom = 28.dp), Arrangement.spacedBy(10.dp)) {
            Column {
                Heading(name)
                if (detail != null) Quiet(detail, size = 13.5f)
            }
            content()
        }
    }
    part("Worth a look") {
        if (data.findings.isEmpty()) Quiet("Nothing stands out. Findings appear here as the figures change.", size = 15f)
        data.findings.forEach { FindingCard(it) }
    }
    if (data.trends.isNotEmpty() && data.weeks.isNotEmpty()) item("trends") { Trends(data) }
    data.burns.takeIf { it.isNotEmpty() && data.weeks.isNotEmpty() }?.let { item("burns") { Burns(it, data) } }
    if (data.flow.any { week -> week.any { it > 0 } }) part("Tasks by status", "At the end of each week") { Flow(data) }
    part("Where tasks spend time", "Share of the time from start to done") { Stages(data) }
    part("Work in progress", "A limit of ${data.limit} per person keeps work moving") {
        if (data.people.isEmpty()) Quiet("Nobody has work in progress.", size = 15f)
        data.people.forEach { BusyRow(it, data.project != null) }
    }
    part("Where time went", if (data.parts.isNullOrEmpty()) null else "${data.logged} in all") {
        val parts = data.parts
        when {
            parts == null -> Quiet("Who logged the time shows for people who manage the project.", size = 15f)
            parts.isEmpty() -> Quiet("No time logged yet.", size = 15f)
            else -> parts.forEach { PartRow(it) }
        }
    }
    if (data.gains.isNotEmpty()) part("Profit", "Billed time and expenses, less what they cost") { data.gains.forEach { GainRow(it) } }
}

@Composable
private fun FindingCard(finding: Finding) {
    val go = LocalGo.current
    val tone = when (finding.kind) {
        FindingKind.OverBudget -> LoomisTheme.colors.bad
        FindingKind.SlowReviews, FindingKind.FewerFinished -> LoomisTheme.colors.warn
        FindingKind.MoreFinished -> LoomisTheme.colors.ok
    }
    // Only a budget has a page of its own, for those who may see money.
    val project = finding.project?.id?.takeIf { finding.kind == FindingKind.OverBudget && LocalSession.current.seesMoney }
    Row(
        Modifier.fillMaxWidth().then(if (project != null) Modifier.press({ go.budget(project) }, Corners.Card) else Modifier.semantics(mergeDescendants = true) { })
            .background(tone.fill, Corners.Card).heightIn(min = 48.dp).padding(16.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(finding.title, color = tone.text, style = type(15.5f, Strong))
            Text(finding.text, Modifier.padding(top = 2.dp), LoomisTheme.colors.text2, style = type(14f))
        }
        if (project != null) Icon(Icons.Next, null, Modifier.size(18.dp), tint = tone.text)
    }
}

private val TrendKind.title: String
    get() = when (this) {
        TrendKind.Finished -> "Finished"
        TrendKind.TimeToFinish -> "Time to finish"
        TrendKind.InProgress -> "In progress"
    }

private val TrendKind.chart: String
    get() = when (this) {
        TrendKind.Finished -> "Tasks finished each week"
        TrendKind.TimeToFinish -> "Days from start to done"
        TrendKind.InProgress -> "Tasks open at the same time"
    }

@Composable
private fun TrendKind.color(): Color = LoomisTheme.colors.chosen(
    when (this) {
        TrendKind.Finished -> "#6366F1"
        TrendKind.TimeToFinish -> "#EA580C"
        TrendKind.InProgress -> "#0D9488"
    },
)

@Composable
private fun Trends(data: InsightsData) {
    var kind by rememberSaveable { mutableStateOf(TrendKind.Finished) }
    val trend = data.trends.find { it.kind == kind } ?: data.trends.first()
    val at = rememberWeek(data.weeks)
    Column(Modifier.arrives().padding(bottom = 28.dp)) {
        NumberTabs(data.trends.map { NumberTab(it.kind, it.kind.title, it.value) }, trend.kind) { kind = it }
        Column(Modifier.padding(start = 20.dp, end = 20.dp, top = 14.dp)) {
            Text(trend.kind.chart, style = type(15.5f, Medium))
            val change = trend.change
            if (change != null) Quiet(change, size = 13.5f, color = if (trend.good) LoomisTheme.colors.ok.text else LoomisTheme.colors.warn.text)
            Quiet(listOfNotNull(at.name(data.weeks, data.today) + ": ${trend.shown.getOrElse(at.at) { "None" }}", trend.usual).joinToString(". "), size = 13.5f)
        }
        Chart(trend.kind.color(), trend.values, trend.shown, data.weeks, data.today, at)
    }
}

/** What was used so far against the plan for each week. */
@Composable
private fun Burns(burns: List<Spending>, data: InsightsData) {
    val colors = LoomisTheme.colors
    var money by rememberSaveable { mutableStateOf(false) }
    val burn = burns.find { it.money == money } ?: burns.first()
    val at = rememberWeek(data.weeks)
    Column(Modifier.arrives().padding(bottom = 28.dp)) {
        Column(Modifier.padding(horizontal = 20.dp), Arrangement.spacedBy(10.dp)) {
            Heading(if (data.project == null) "Used so far, all projects" else "Used so far")
            if (burns.size > 1) Segments(listOf(false to "Hours", true to "Cost"), burn.money, { money = it })
            Column {
                val used = burn.shown.getOrElse(at.at) { "None" }
                Quiet(if (at.at == data.weeks.lastIndex) "$used by today" else "$used by the end of the week of ${shortDay(data.weeks[at.at], data.today)}", size = 13.5f)
                burn.words(data.today).forEach { Quiet(it, size = 13.5f) }
            }
        }
        Chart(colors.chosen(if (burn.money) "#0D9488" else "#EA580C"), burn.values, burn.shown, data.weeks, data.today, at, burn.plan)
        if (burn.plan.isNotEmpty()) Quiet("The dashed line is the plan.", Modifier.padding(start = 20.dp, end = 20.dp, top = 6.dp), 13f)
    }
}

/** How it stands against the plan, and how long the budget lasts. */
internal fun Spending.words(today: Int): List<String> {
    val used = shown.lastOrNull() ?: return emptyList()
    val plan = if (planned != null && budget != null && target != null) "$used used against a plan of $planned by today; $budget by ${shortDay(target, today)}." else budget?.let { "$used of $it used." }
    val end = when (val lasts = lasts) {
        null -> null
        Lasts.UsedUp -> "The budget is used up."
        Lasts.Open -> "No time in the last four weeks, so the budget is not running down."
        is Lasts.Until -> "At $pace a week it lasts until ${shortDay(lasts.day, today)}."
    }
    return listOfNotNull(plan, end)
}

private val STATUSES = listOf("Done", "In progress", "To do")

/** One column for each week: finished at the bottom, then in progress, then to do. */
@Composable
private fun Flow(data: InsightsData) {
    val colors = LoomisTheme.colors
    val inks = listOf(DoneGreen, colors.accent, colors.faint)
    val most = data.flow.maxOf { it.sum() }.coerceAtLeast(1)
    Row(Modifier.fillMaxWidth().height(148.dp), Arrangement.spacedBy(8.dp)) {
        data.flow.forEachIndexed { i, counts ->
            val monday = data.weeks.getOrNull(i) ?: return@forEachIndexed
            val said = counts.zip(STATUSES).joinToString(", ") { (n, name) -> "$n ${name.lowercase()}" }
            Column(Modifier.weight(1f).fillMaxHeight().clearAndSetSemantics { contentDescription = "Week of ${shortDay(monday, data.today)}: $said" }) {
                Column(Modifier.weight(1f).fillMaxWidth(), Arrangement.spacedBy(2.dp, Alignment.Bottom)) {
                    val rest = most - counts.sum()
                    if (rest > 0) Spacer(Modifier.weight(rest.toFloat()))
                    counts.indices.reversed().filter { counts[it] > 0 }.forEach { Box(Modifier.weight(counts[it].toFloat()).fillMaxWidth().background(inks[it], round(4))) }
                }
                Text(
                    if (named(i, data.weeks.size)) shortDay(monday, data.today) else "",
                    Modifier.padding(top = 6.dp).align(Alignment.CenterHorizontally).wrapContentWidth(unbounded = true),
                    colors.quiet,
                    style = type(12f),
                    maxLines = 1,
                    softWrap = false,
                )
            }
        }
    }
    val last = data.flow.last()
    FlowRow(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        STATUSES.forEachIndexed { i, name ->
            Row(Modifier.semantics(mergeDescendants = true) { }, Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
                Square(inks[i], size = 10.dp)
                Quiet("$name, ${last.getOrElse(i) { 0 }} now", size = 13.5f)
            }
        }
    }
}

private val WorkStage.longest: String
    get() = when (this) {
        WorkStage.Doing -> "Longest in progress"
        WorkStage.Review -> "Longest in review"
        WorkStage.Waiting -> "Longest waiting to start"
    }

@Composable
private fun Stages(data: InsightsData) {
    val colors = LoomisTheme.colors
    val go = LocalGo.current
    val working = data.working
    if (working == null) {
        Quiet("No task has been worked on yet.", size = 15f)
    } else {
        Row(Modifier.fillMaxWidth().height(12.dp).clearAndSetSemantics { }, Arrangement.spacedBy(3.dp)) {
            if (working > 0) Box(Modifier.weight(working.toFloat()).fillMaxHeight().background(colors.accent, round(4)))
            if (working < 100) Box(Modifier.weight(100f - working).fillMaxHeight().background(colors.warn.mark, round(4)))
        }
        Fact("In progress", "$working%", colors.accent)
        Fact("In review", "${100 - working}%", colors.warn.mark)
    }
    data.waiting?.let { Fact("Waiting before work starts", it, null) }
    data.finish?.let { Quiet("Half finish within ${it.half}, 85 of 100 within ${it.most}. From ${count(it.count, "finished task")}.") }
    WorkStage.entries.forEach { stage ->
        val stays = data.stays.filter { it.stage == stage }
        if (stays.isEmpty()) return@forEach
        Column(Modifier.layoutOut(12.dp).padding(top = 6.dp)) {
            Quiet(stage.longest, Modifier.padding(horizontal = 12.dp).semantics { heading() })
            stays.forEach { stay -> SheetRow(stay.title, "${stay.key}, ${stay.time}") { go.task(stay.task) } }
        }
    }
}

@Composable
private fun Fact(name: String, value: String, mark: Color?) = Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }, Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
    if (mark != null) Square(mark, size = 10.dp)
    Text(name, Modifier.weight(1f), style = type(15f))
    Text(value, style = type(15f, Medium, figures = true))
}

@Composable
private fun BusyRow(busy: Busy, one: Boolean) = Row(
    Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.heightIn(min = 44.dp),
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
) {
    Avatar(busy.person, size = 34.dp)
    Column(Modifier.weight(1f)) {
        Text(busy.person.name, style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Quiet(if (one) "${busy.here} here, ${busy.total} in total" else count(busy.total, "task"), size = 13f)
    }
    if (busy.full) Text("At the limit", color = LoomisTheme.colors.warn.text, style = type(13.5f, Medium))
}

@Composable
private fun PartRow(part: TimePart) {
    val colors = LoomisTheme.colors
    Column(Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.padding(vertical = 4.dp), Arrangement.spacedBy(7.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
            part.person?.let { Avatar(it, size = 24.dp) }
            part.project?.let { ProjectMark(it) }
            Text(part.name, Modifier.weight(1f), style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Quiet("${part.shown}, ${part.percent}%", size = 13.5f)
        }
        Meter(part.percent / 100f, part.project?.let { colors.chosen(it.color) } ?: if (part.person == null) colors.quiet else colors.accent, Modifier.fillMaxWidth())
    }
}

@Composable
private fun GainRow(gain: ProjectGain) {
    val go = LocalGo.current
    Row(
        Modifier.layoutOut(12.dp).fillMaxWidth().tap({ go.budget(gain.project.id) }, Corners.Control).heightIn(min = 62.dp).padding(horizontal = 12.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        ProjectMark(gain.project)
        Column(Modifier.weight(1f)) {
            Text(gain.project.name, style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Quiet("${gain.revenue} in, ${gain.cost} out. ${gain.ending} at the end", size = 13f)
        }
        Column(horizontalAlignment = Alignment.End) {
            Text(gain.profit, color = if (gain.loss && gain.margin != null) LoomisTheme.colors.bad.text else LoomisTheme.colors.text, style = type(15.5f, Strong, figures = true))
            Quiet(gain.margin?.let { "$it% margin" } ?: "No revenue yet", size = 13f)
        }
    }
}

/** Which report goes to another app, as a file for a spreadsheet. */
@Composable
internal fun ShareSheet(project: String?, name: String?, weeks: Int, onClosed: () -> Unit) {
    val phone = LocalPhone.current
    val actions = LocalActions.current
    val sending = rememberOnce()
    Sheet("Share a report", onClosed) { close ->
        val share = { of: ReportOf ->
            {
                sending.send(Call.ShareReport(of)) { reply ->
                    val report = reply.read(SharedReport.serializer())
                    if (report == null || !phone.share(report.name, report.text)) actions.refuse("The report could not be written.") else close()
                }
            }
        }
        SheetRows {
            Quiet("As a CSV file, which every spreadsheet opens.", Modifier.padding(start = 12.dp, end = 12.dp, bottom = 8.dp), 14.5f)
            SheetRow("Insights", "${name ?: "All projects"}, week by week for $weeks weeks", onClick = share(ReportOf.Insights(project, weeks)))
            SheetRow("Time", "The hours of every project", onClick = share(ReportOf.Time))
            if (LocalSession.current.seesMoney) SheetRow("Profit", "Cost, revenue and profit of every project", onClick = share(ReportOf.Profit))
        }
    }
}
