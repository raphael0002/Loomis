package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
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
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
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
import com.loomis.mobile.ui.model.LongStay
import com.loomis.mobile.ui.model.ProjectGain
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.ReportOf
import com.loomis.mobile.ui.model.SharedReport
import com.loomis.mobile.ui.model.Spending
import com.loomis.mobile.ui.model.TrendKind
import com.loomis.mobile.ui.model.WorkStage
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChartCard
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.ColumnChart
import com.loomis.mobile.ui.parts.Counted
import com.loomis.mobile.ui.parts.Donut
import com.loomis.mobile.ui.parts.Dot
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Layer
import com.loomis.mobile.ui.parts.Line
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.Notice
import com.loomis.mobile.ui.parts.Number
import com.loomis.mobile.ui.parts.NumberGrid
import com.loomis.mobile.ui.parts.NumberTab
import com.loomis.mobile.ui.parts.NumberTabs
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.SliceRows
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Waiting
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.Wedge
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.marksOf
import com.loomis.mobile.ui.parts.namesOf
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.rememberWeek
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.target
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.DoneGreen
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** How work moves through a project, or through all of them: what stands out, how it went week by week, and where time and money go. One that was opened [start]s as a page of that project. */
@Composable
internal fun InsightsPage(start: String?) {
    var project by rememberSaveable { mutableStateOf(start) }
    var weeks by rememberSaveable { mutableIntStateOf(8) }
    var sharing by rememberSaveable { mutableStateOf(false) }
    Watch(Screen.Insights(project, weeks))
    val loomis = LocalActions.current.loomis
    val open by loomis.openInsights.collectAsStateWithLifecycle()
    // A project that is gone leaves those of all. The page of one is closed.
    LaunchedEffect(loomis) { loomis.gone.collect { if (start == null && it is Screen.Insights && it.project == project) project = null } }
    val data = open[project]
    // The projects stay above the page while another one arrives.
    val projects = (data ?: open.values.firstOrNull())?.projects
    val share: @Composable () -> Unit = { HeadAction(Icons.Share, "Share a report", { sharing = true }) }
    val page: LazyListScope.() -> Unit = {
        item("head") {
            if (start == null) Scopes(projects.orEmpty(), project) { project = it }
            Segments(listOf(4 to "4 weeks", 8 to "8 weeks"), weeks, { weeks = it }, Modifier.padding(bottom = 22.dp))
        }
        when (data?.state) {
            null, Figures.Loading -> item("loading") { Working() }
            Figures.Hidden -> item("hidden") { Message(Icons.Lock, "Nothing to see here", "Insights are for project members.") }
            Figures.Ready -> ready(data)
        }
    }
    if (start != null) ProjectBody(start, ProjectPage.Insights, projects != null, end = share, content = page)
    else Floating(null, null) { SetupPage("Insights", ready = projects != null, end = share, content = page) }
    if (sharing) ShareSheet(project, projects.orEmpty().find { it.id == project }?.name, weeks) { sharing = false }
}

@Composable
private fun Scopes(projects: List<ProjectRef>, chosen: String?, onChoose: (String?) -> Unit) {
    val at = projects.indexOfFirst { it.id == chosen }
    LazyRow(
        Modifier.layoutOut(16.dp).fillMaxWidth().padding(bottom = 14.dp),
        rememberLazyListState(at + 1),
        PaddingValues(horizontal = 16.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item("all") { ChipButton("All projects", chosen == null, { onChoose(null) }) }
        items(projects, key = { it.id }) { ChipButton(it.name, it.id == chosen, { onChoose(it.id) }, color = LoomisTheme.colors.chosen(it.color)) }
    }
}

/** The server works the figures out, so without it there are none. */
@Composable
private fun Working() {
    if (LocalSession.current.link == Link.Offline) return Message(Icons.Offline, "You are offline", "The figures come back when you are online.")
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 28.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
        Waiting()
        Quiet("Working out the figures…", size = 15f)
    }
}

private fun LazyListScope.ready(data: InsightsData) {
    /** A card under its name. */
    fun part(name: String, detail: String? = null, content: @Composable ColumnScope.() -> Unit) = item(name) {
        Column(Modifier.arrives().padding(bottom = 26.dp)) {
            Heading(name, Modifier.padding(start = 4.dp))
            if (detail != null) Quiet(detail, Modifier.padding(start = 4.dp), 13f)
            Panel(null, Modifier.padding(top = 10.dp), content = content)
        }
    }
    item("look") {
        Column(Modifier.arrives().padding(bottom = 26.dp), Arrangement.spacedBy(8.dp)) {
            Heading("Worth a look", Modifier.padding(start = 4.dp, bottom = 2.dp))
            if (data.findings.isEmpty()) Quiet("Nothing stands out. Findings appear here as the figures change.", Modifier.padding(horizontal = 4.dp), 14.5f)
            data.findings.forEach { FindingCard(it) }
        }
    }
    if (data.trends.isNotEmpty() && data.weeks.isNotEmpty()) item("trends") { Trends(data) }
    data.burns.takeIf { it.isNotEmpty() && data.weeks.isNotEmpty() }?.let { item("burns") { Burns(it, data, Modifier.arrives().padding(bottom = 26.dp)) } }
    if (data.weeks.isNotEmpty() && data.flow.any { week -> week.any { it > 0 } }) item("flow") { Flow(data) }
    item("stages") { Stages(data) }
    WorkStage.entries.forEach { stage ->
        val stays = data.stays.filter { it.stage == stage }
        if (stays.isNotEmpty()) part(stage.longest) { stays.forEach { StayRow(it) } }
    }
    part("Work in progress", "A limit of ${data.limit} per person keeps work moving") {
        if (data.people.isEmpty()) Blank("Nobody has work in progress.")
        data.people.forEach { BusyRow(it, data) }
    }
    item("time") { TimeWent(data) }
    if (data.gains.isNotEmpty()) part("Profit", "Billed time and expenses, less what they cost") { data.gains.forEach { GainRow(it) } }
}

/** What a card says while it has nothing to show. */
@Composable
private fun Blank(text: String) = Quiet(text, Modifier.padding(horizontal = 14.dp, vertical = 18.dp), 14.5f)

@Composable
private fun FindingCard(finding: Finding) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val (icon, tone) = when (finding.kind) {
        FindingKind.OverBudget -> Icons.Coins to colors.bad
        FindingKind.SlowReviews -> Icons.Clock to colors.warn
        FindingKind.FewerFinished -> Icons.Insights to colors.warn
        FindingKind.MoreFinished -> Icons.Insights to colors.ok
    }
    // Only a budget has a page of its own.
    val project = finding.project?.id
    Notice(icon, finding.title, finding.text, tone, acts = if (project == null) null else ({ SmallButton("See the budget", { go.budget(project) }, main = false) }))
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
    Column(Modifier.arrives().padding(bottom = 26.dp), Arrangement.spacedBy(10.dp)) {
        NumberTabs(data.trends.map { NumberTab(it.kind, it.kind.title, it.value) }, trend.kind) { kind = it }
        val detail = listOfNotNull(at.name(data.weeks, data.today), trend.usual).joinToString(". ")
        WeeksChart(trend.kind.chart, detail, listOf(Line(trend.kind.title, trend.kind.color(), trend.values, trend.shown)), data.weeks, data.today, at)
        trend.change?.let { Quiet(it, Modifier.padding(start = 4.dp), 13.5f, if (trend.good) LoomisTheme.colors.ok.text else LoomisTheme.colors.warn.text) }
    }
}

/** What was used so far against the plan for each week. */
@Composable
internal fun Burns(burns: List<Spending>, data: InsightsData, modifier: Modifier) {
    val colors = LoomisTheme.colors
    var money by rememberSaveable { mutableStateOf(false) }
    val burn = burns.find { it.money == money } ?: burns.first()
    val at = rememberWeek(data.weeks)
    Column(modifier, Arrangement.spacedBy(10.dp)) {
        if (burns.size > 1) Segments(listOf(false to "Hours", true to "Cost"), burn.money, { money = it })
        val used = Line("Used", colors.chosen(if (burn.money) "#0D9488" else "#EA580C"), burn.values, burn.shown)
        WeeksChart(if (data.project == null) "Used so far, all projects" else "Used so far", null, listOfNotNull(used, burn.line(colors.quiet)), data.weeks, data.today, at)
        burn.words(data.today).forEach { Quiet(it, Modifier.padding(horizontal = 4.dp), 13.5f) }
    }
}

/** The plan as a line, if there is one. Only what it says for today comes in words. */
private fun Spending.line(color: Color): Line? = if (plan.isEmpty()) null else Line("Plan", color, plan, plan.indices.map { if (it == plan.lastIndex) planned ?: "–" else "–" }, plan = true)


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

private val STATUSES = listOf("Done in these weeks", "In progress", "To do")

/** One column for each week: finished at the bottom, then in progress, then to do. */
@Composable
private fun Flow(data: InsightsData) {
    val colors = LoomisTheme.colors
    val inks = listOf(DoneGreen, colors.accent, colors.faint)
    val weeks = data.weeks.take(data.flow.size)
    val at = rememberWeek(weeks)
    val layers = STATUSES.mapIndexed { i, name -> data.flow.map { it.getOrElse(i) { 0 } }.let { counts -> Layer(name, inks[i], counts.map(Int::toLong), counts.map(Int::toString)) } }
    val names = namesOf(weeks, data.today)
    ChartCard("Tasks by status", "At the end of the week. ${at.name(weeks, data.today)}", names, layers.map { Triple(it.name, it.color, it.shown) }, at, Modifier.arrives().padding(bottom = 26.dp)) {
        ColumnChart(layers, names, marksOf(weeks, data.today), at)
    }
}

private val WorkStage.longest: String
    get() = when (this) {
        WorkStage.Doing -> "Longest in progress"
        WorkStage.Review -> "Longest in review"
        WorkStage.Waiting -> "Longest waiting to start"
    }

/** A ring of what a whole is made of on its card, with the parts beside it, or below it in large letters. */
@Composable
internal fun RingCard(wedges: List<Wedge>, middle: String, about: String, rows: @Composable () -> Unit = { SliceRows(wedges) }) {
    val stands = LocalDensity.current.fontScale > 1.3f
    val ring = @Composable {
        Donut(wedges) {
            Column(Modifier.widthIn(max = 92.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Counted(middle, type(19f, Strong, -0.025f, 1.2f, figures = true))
                Text(about, color = LoomisTheme.colors.quiet, style = type(11.5f, line = 1.25f), textAlign = TextAlign.Center, maxLines = 2)
            }
        }
    }
    val frame = Modifier.fillMaxWidth().card().padding(16.dp)
    Entering {
        if (stands) Column(frame, Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) { ring(); rows() }
        else Row(frame, Arrangement.spacedBy(18.dp), Alignment.CenterVertically) { ring(); Box(Modifier.weight(1f)) { rows() } }
    }
}

@Composable
private fun Stages(data: InsightsData) = Column(Modifier.arrives().padding(bottom = 26.dp), Arrangement.spacedBy(10.dp)) {
    val colors = LoomisTheme.colors
    val working = data.working
    Column(Modifier.padding(start = 4.dp)) {
        Heading("Where tasks spend time")
        Quiet("Share of the time from start to done", size = 13f)
    }
    if (working == null) {
        Panel(null) { Blank("No task has been worked on yet.") }
    } else {
        val wedges = listOf(Wedge("In progress", colors.accent, working.toLong(), "$working%"), Wedge("In review", colors.warn.mark, 100L - working, "${100 - working}%"))
        RingCard(wedges, "$working%", "in progress")
    }
    val finish = data.finish
    if (finish == null && data.waiting == null) return@Column
    NumberGrid(listOfNotNull(
        finish?.let { Number("Half finish within", it.half, "of ${count(it.count, "finished task")}") },
        finish?.let { Number("Nearly all within", it.most, "85 of 100 tasks") },
        data.waiting?.let { Number("Waiting", it, "before work starts") },
    ))
}

/** An open task that is long at its stage. */
@Composable
private fun StayRow(stay: LongStay) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    LinkRow(stay.title, "${stay.key}, ${stay.time}", { go.task(stay.task) }) {
        when (stay.stage) {
            WorkStage.Doing -> Tile(Icons.Timer, colors.warn)
            WorkStage.Review -> Tile(Icons.Approve, colors.info)
            WorkStage.Waiting -> Tile(Icons.Clock)
        }
    }
}

/** Someone's tasks in progress against how many one should have. */
@Composable
private fun BusyRow(busy: Busy, data: InsightsData) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.parted(62.dp).heightIn(min = 62.dp).padding(horizontal = 14.dp, vertical = 10.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Avatar(busy.person, size = 36.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(7.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(busy.person.name, Modifier.weight(1f), style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
                val amount = if (data.project != null) "${busy.here} here, ${busy.total} in total" else count(busy.total, "task")
                Text(if (busy.full) "$amount, at the limit" else amount, color = if (busy.full) colors.warn.text else colors.quiet, style = type(13f, figures = true))
            }
            Meter(busy.total.toFloat() / data.limit.coerceAtLeast(1), if (busy.full) colors.warn.mark else colors.accent, Modifier.fillMaxWidth())
        }
    }
}

/** How much of the time went to each project, or to each person in one. */
@Composable
private fun TimeWent(data: InsightsData) = Column(Modifier.arrives().padding(bottom = 26.dp), Arrangement.spacedBy(10.dp)) {
    Heading("Where time went", Modifier.padding(start = 4.dp))
    val parts = data.parts
    if (parts.isNullOrEmpty()) return@Column Panel(null) { Blank(if (parts == null) "Who logged the time shows for people who manage the project." else "No time logged yet.") }
    val colors = LoomisTheme.colors
    val inks = parts.mapIndexed { at, part -> part.project?.let { colors.chosen(it.color) } ?: colors.chosen(projectColors[at % projectColors.size].first) }
    RingCard(parts.mapIndexed { at, part -> Wedge(part.name, inks[at], part.percent.toLong(), "${part.percent}%") }, data.logged, "in all") {
        Column {
            parts.forEachIndexed { at, part ->
                Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.heightIn(min = 40.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                    Dot(inks[at], size = 9.dp)
                    Column(Modifier.weight(1f)) {
                        Text(part.name, style = type(14f, Medium, line = 1.25f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Quiet(part.shown, size = 12.5f)
                    }
                    Text("${part.percent}%", style = type(14f, Strong, figures = true))
                }
            }
        }
    }
}

@Composable
private fun GainRow(gain: ProjectGain) {
    val go = LocalGo.current
    Row(
        Modifier.fillMaxWidth().tap({ go.budget(gain.project.id) }).parted(36.dp).heightIn(min = 62.dp).padding(horizontal = 14.dp, vertical = 10.dp),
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
