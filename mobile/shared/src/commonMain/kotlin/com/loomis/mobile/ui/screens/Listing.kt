package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.TaskChange
import com.loomis.mobile.ui.model.CountBy
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.Every
import com.loomis.mobile.ui.model.GroupBy
import com.loomis.mobile.ui.model.Layout
import com.loomis.mobile.ui.model.ListData
import com.loomis.mobile.ui.model.ListGroup
import com.loomis.mobile.ui.model.Order
import com.loomis.mobile.ui.model.Period
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.SavedView
import com.loomis.mobile.ui.model.Showing
import com.loomis.mobile.ui.model.SprintRef
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TaskKind
import com.loomis.mobile.ui.model.TasksTo
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalBottomSpace
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.PriorityBars
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.StatusMark
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.before
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.days
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.floats
import com.loomis.mobile.ui.parts.jsonSaver
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.near
import com.loomis.mobile.ui.parts.next
import com.loomis.mobile.ui.parts.peopleOptions
import com.loomis.mobile.ui.parts.periodOf
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.builtins.serializer

/** How many choices narrow what shows. */
internal val Showing.on: Int
    get() = listOf(states, assignees, priorities, due, labels, milestones, releases, sprints, types).sumOf { it.size } + if (archived) 1 else 0

private val DueGroup.title: String
    get() = when (this) {
        DueGroup.Week -> "Next 7 days"
        DueGroup.Undated -> "No date"
        else -> name
    }

private val GroupBy.title: String get() = if (this == GroupBy.None) "No groups" else name

private fun <T> List<T>.toggled(value: T): List<T> = if (value in this) this - value else this + value

/** What is open over a list or a board of tasks. */
internal sealed interface ListOver {
    data object Filter : ListOver
    data object Dates : ListOver
    data object Group : ListOver
    data object Sort : ListOver
    data object Views : ListOver
    data object SaveView : ListOver
    data class DropView(val view: SavedView) : ListOver

    /** What to do with the chosen tasks. */
    data object Several : ListOver
    data object Status : ListOver
    data object Assignee : ListOver
    data object Priority : ListOver
    data object Due : ListOver
    data object Milestone : ListOver
    data object Sprint : ListOver
    data object Archive : ListOver
}

/** Every task of a project in groups. A long press starts choosing several. */
@Composable
internal fun ListingView(project: String, place: Place) {
    Watch(Screen.List(project))
    val go = LocalGo.current
    val open by LocalActions.current.loomis.openLists.collectAsStateWithLifecycle()
    val data = open[project]
    val sheets = remember { Sheets<ListOver>() }
    var picked by rememberSaveable(project) { mutableStateOf(emptyList<String>()) }
    // What was finished elsewhere meanwhile, or is filtered away, is not changed unseen.
    val chosen = data?.groups.orEmpty().flatMap { it.tasks }.filter { it.id in picked }
    val choosing = chosen.isNotEmpty()
    val haptics = LocalHaptics.current
    fun pick(task: Task) {
        haptics.tick()
        picked = chosen.map { it.id }.toggled(task.id)
    }
    NavigationBackHandler(rememberNavigationEventState(NavigationEventInfo.None), isBackEnabled = choosing) { picked = emptyList() }
    val now by rememberUpdatedState(chosen)
    DisposableEffect(choosing) {
        if (choosing) place.instead = { ChosenBar(now, sheets) { picked = emptyList() } }
        onDispose { place.instead = null }
    }
    Folds { ShowBar(project, data?.showing, sheets, place) }
    if (data == null) Skeleton() else Entering {
        LazyColumn(Modifier.fillMaxHeight().widthIn(max = READS).fillMaxWidth(), contentPadding = PaddingValues(bottom = LocalBottomSpace.current)) {
            if (data.groups.isEmpty()) item("nothing") { Nothing(data) }
            data.groups.forEach { group ->
                item("group ${group.key}") { GroupHead(group, data.showing.group, moves().arrives()) }
                itemsIndexed(group.tasks, key = { _, it -> it.id }) { at, task ->
                    PanelRow(at, group.tasks.size, moves().arrives().padding(horizontal = 16.dp)) {
                        TaskRow(
                            task,
                            data.today,
                            { if (choosing) pick(task) else go.task(task.id) },
                            { pick(task) },
                            about = listOfNotNull(task.key, task.assignee?.first).joinToString(", "),
                            chosen = if (choosing) task in chosen else null,
                            holdLabel = "Choose several",
                        )
                    }
                }
                item("end ${group.key}") { Spacer(Modifier.height(20.dp)) }
            }
        }
    }
    ListSheets(project, sheets, place)
    if (data != null) SeveralSheets(chosen, data, sheets) { picked = emptyList() }
}

private fun SprintRef.option(today: Int) = Option<String?>(id, name, "${shortDay(starts, today)} to ${shortDay(ends, today)}" + if (now) ", now" else "") {}

/** The sprint a task is in. */
@Composable
internal fun SprintPicker(task: Task, onClosed: () -> Unit) {
    Watch(Screen.Task(task.id))
    val actions = LocalActions.current
    val today = LocalHere.current.today
    val open by actions.loomis.openTasks.collectAsStateWithLifecycle()
    val data = open[task.id] ?: return
    // One that is completed is offered no more, but the task can still be in it.
    val all = listOfNotNull(data.sprint).filter { one -> data.options.sprints.none { it.id == one.id } } + data.options.sprints
    Picker(
        "Which sprint?",
        all.map { it.option(today) } + Option(null, "None") {},
        setOf(data.sprint?.id),
        { id ->
            val to = all.find { it.id == id }
            if (id != data.sprint?.id) actions.send(Call.EditTask(task.id, TaskChange.Sprint(id)), if (to != null) "${task.key} is in ${to.name}" else "${task.key} is in no sprint now", task.id)
        },
        onClosed,
        foot = { if (all.isEmpty()) Quiet("This project has no sprints yet.", Modifier.padding(12.dp), 15f) },
    )
}

@Composable
private fun GroupHead(group: ListGroup, by: GroupBy, modifier: Modifier) {
    if (by == GroupBy.None) return
    Row(modifier.padding(start = 20.dp, end = 16.dp, bottom = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        group.state?.let { StatusMark(it, size = 20.dp) }
        group.person?.let { Avatar(it, size = 26.dp) }
        group.priority?.let { PriorityBars(it) }
        Heading(group.priority?.label ?: group.name, count = group.tasks.size)
    }
}

@Composable
private fun Nothing(data: ListData) {
    val go = LocalGo.current
    val actions = LocalActions.current
    if (data.showing.on > 0 || data.showing.period != null) {
        Message(Icons.Search, "No tasks match", "Take something out of the filter to see more.", action = "Clear the filter") { actions.show(data.project.id, data.showing.cleared()) }
    } else if (data.canCreateTask) {
        Message(Icons.Tasks, "No tasks yet", "What has to be done in ${data.project.name} shows up here.", action = "New task") { go.open(Over.Make(time = false)) }
    } else {
        Message(Icons.Tasks, "No tasks yet", "What has to be done in ${data.project.name} shows up here.")
    }
}

private fun Showing.cleared() = Showing(group = group, order = order)

private fun Actions.show(project: String, showing: Showing) = send(Call.ShowAs(project, showing))

/** Board or list. */
@Composable
internal fun LayoutSwitch(view: TaskView, modifier: Modifier = Modifier, onChoose: (TaskView) -> Unit) =
    Segments(listOf(TaskView.List, TaskView.Board).map { it to it.title }, view, onChoose, modifier.width(132.dp * LocalDensity.current.fontScale.coerceIn(1f, 1.4f)))

/** What the tasks of a project are narrowed to, how they are sorted, and on a list how they are grouped. */
@Composable
internal fun ShowBar(project: String, showing: Showing?, sheets: Sheets<ListOver>, place: Place) {
    val actions = LocalActions.current
    val me = listOf(LocalSession.current.me.id)
    val today = LocalHere.current.today
    LazyRow(Modifier.fillMaxWidth().heightIn(min = 44.dp).padding(bottom = 8.dp), contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (showing == null) return@LazyRow
        item { ChipButton("Filter", showing.on > 0, { sheets.show(ListOver.Filter) }, icon = Icons.Filter, count = showing.on.takeIf { it > 0 }) }
        item {
            val mine = showing.assignees == me
            ChipButton("Mine", mine, { actions.show(project, showing.copy(assignees = if (mine) emptyList() else me)) }, icon = Icons.Person)
        }
        item {
            val period = showing.period
            ChipButton(period?.let { it.near(today) ?: it.days(today) } ?: "All dates", period != null, { sheets.show(ListOver.Dates) }, icon = Icons.Calendar)
        }
        if (place.view == TaskView.List) {
            item { ChipButton(if (showing.group == GroupBy.None) "No groups" else "By ${showing.group.title.lowercase()}", showing.group != GroupBy.Status, { sheets.show(ListOver.Group) }, icon = Icons.Group) }
        }
        item { ChipButton(if (showing.order == Order.Manual) "Order" else showing.order.title, showing.order != Order.Manual, { sheets.show(ListOver.Sort) }, icon = Icons.Order) }
        item { ChipButton("Saved views", showing.saved != null, { sheets.show(ListOver.Views) }, icon = Icons.Keep) }
    }
}

private val Order.title: String
    get() = when (this) {
        Order.Manual -> "As on the board"
        Order.Priority -> "Urgent first"
        Order.Newest -> "Newest first"
    }

/** The sheets that say how the tasks of [project] are shown. A saved view can also change to its own [place]. */
@Composable
internal fun ListSheets(project: String, sheets: Sheets<ListOver>, place: Place) {
    val sheet = sheets.open ?: return
    Watch(Screen.List(project))
    val actions = LocalActions.current
    val open by actions.loomis.openLists.collectAsStateWithLifecycle()
    val data = open[project] ?: return
    val showing = data.showing
    when (sheet) {
        ListOver.Filter -> FilterSheet(data, sheets::closed)
        ListOver.Dates -> DatesSheet(data, sheets::closed)
        ListOver.Group -> Picker("Group by", GroupBy.entries.map { Option(it, it.title) {} }, setOf(showing.group), { actions.show(project, showing.copy(group = it)) }, sheets::closed)
        ListOver.Sort -> Picker("Sort", Order.entries.map { Option(it, it.title) {} }, setOf(showing.order), { actions.show(project, showing.copy(order = it)) }, sheets::closed)
        ListOver.Views -> ViewsSheet(data, sheets) { view ->
            actions.show(project, view.showing)
            place.view = if (view.layout == Layout.Board) TaskView.Board else TaskView.List
        }
        ListOver.SaveView -> SaveViewSheet(data, if (place.view == TaskView.Board) Layout.Board else Layout.List, sheets::closed)
        is ListOver.DropView -> Confirm(
            "Delete this view?",
            "“${sheet.view.name}” goes. The tasks in it stay.",
            "Delete view",
            { actions.send(Call.RemoveView(sheet.view.id), "View deleted") { if (showing.saved == sheet.view.id) actions.show(project, showing.copy(saved = null)) } },
            sheets::closed,
        )
        else -> {}
    }
}

private val CountBy.title: String
    get() = when (this) {
        CountBy.Due -> "Due date"
        CountBy.Plan -> "Start to due date"
        CountBy.Made -> "Date created"
    }

/** One week or month at a time, so a long project stays easy to look through. */
@Composable
private fun DatesSheet(data: ListData, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    var showing by rememberSaveable(stateSaver = jsonSaver(Showing.serializer())) { mutableStateOf(data.showing) }
    var every by rememberSaveable { mutableStateOf(data.showing.period?.every ?: Every.Week) }
    fun set(period: Period?, by: CountBy = showing.countBy) {
        showing = showing.copy(period = period, countBy = by)
        actions.show(data.project.id, showing)
    }
    val now = periodOf(every, data.today)
    val period = showing.period
    Sheet("Which dates?", onClosed) { close ->
        val found = data.groups.sumOf { it.tasks.size }
        Form({
            Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                if (period != null) TextAction("Show all dates", { set(null) })
                MainButton(if (found == 0) "No tasks then" else "Show ${count(found, "task")}", close)
            }
        }) {
            Segments(listOf(Every.Week to "Week", Every.Month to "Month"), every, {
                every = it
                if (period != null) set(periodOf(it, if (period == periodOf(period.every, data.today)) data.today else period.first))
            })
            val shown = period ?: now
            fun turn(to: Period) {
                haptics.tick()
                set(to)
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                IconAction(Icons.Before, "The ${every.name.lowercase()} before", { turn(shown.before()) })
                Column(Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(if (period == null) "All dates" else shown.near(data.today) ?: shown.days(data.today), style = type(20f, Strong, -0.02f))
                    Quiet(if (period == null) "Choose a ${every.name.lowercase()} below" else if (shown.near(data.today) == null) "" else shown.days(data.today))
                }
                IconAction(Icons.Next, "The ${every.name.lowercase()} after", { turn(shown.next()) })
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally)) {
                listOf(now.before(), now, now.next()).forEach { ChipButton(it.near(data.today).orEmpty(), it == period, { set(it) }) }
            }
            if (period != null) {
                Panel("A task counts by its") {
                    CountBy.entries.forEach { by ->
                        SheetRow(by.title, chosen = by == showing.countBy) {
                            haptics.tick()
                            set(period, by)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun FilterSheet(data: ListData, onClosed: () -> Unit) {
    val actions = LocalActions.current
    // A quick second choice builds on the first and not on what has arrived.
    var showing by rememberSaveable(stateSaver = jsonSaver(Showing.serializer())) { mutableStateOf(data.showing) }
    fun set(next: Showing) {
        showing = next
        actions.show(data.project.id, next)
    }
    Sheet("Filter", onClosed) { close ->
        val found = data.groups.sumOf { it.tasks.size }
        Form({
            Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                if (showing.on > 0) TextAction("Clear the filter", { set(showing.cleared()) })
                MainButton(if (found == 0) "No tasks match" else "Show ${count(found, "task")}", close)
            }
        }) { Facets(data, showing, ::set) }
    }
}

@Composable
private fun Facets(data: ListData, showing: Showing, set: (Showing) -> Unit) {
    val options = data.options
    Facet("Status", options.states) { ChipButton(it.name, it.id in showing.states, { set(showing.copy(states = showing.states.toggled(it.id))) }) }
    Facet("Assignee", options.people + null) { person ->
        ChipButton(person?.name ?: "Nobody", person?.id in showing.assignees, { set(showing.copy(assignees = showing.assignees.toggled(person?.id))) })
    }
    Facet("Priority", Priority.entries - Priority.None + Priority.None) { ChipButton(it.label, it in showing.priorities, { set(showing.copy(priorities = showing.priorities.toggled(it))) }) }
    Facet("Due", DueGroup.entries) { ChipButton(it.title, it in showing.due, { set(showing.copy(due = showing.due.toggled(it))) }) }
    if (options.labels.isNotEmpty()) {
        Facet("Label", options.labels) {
            ChipButton(it.name, it.id in showing.labels, { set(showing.copy(labels = showing.labels.toggled(it.id))) }, color = LoomisTheme.colors.chosen(it.color))
        }
    }
    if (options.milestones.isNotEmpty()) {
        Facet("Milestone", options.milestones + null) { ChipButton(it?.name ?: "None", it?.id in showing.milestones, { set(showing.copy(milestones = showing.milestones.toggled(it?.id))) }) }
    }
    if (options.releases.isNotEmpty()) {
        Facet("Release", options.releases + null) { ChipButton(it?.name ?: "None", it?.id in showing.releases, { set(showing.copy(releases = showing.releases.toggled(it?.id))) }) }
    }
    if (options.sprints.isNotEmpty()) {
        Facet("Sprint", options.sprints + null) { ChipButton(it?.name ?: "None", it?.id in showing.sprints, { set(showing.copy(sprints = showing.sprints.toggled(it?.id))) }) }
    }
    Facet("Type", TaskKind.entries) { ChipButton(it.name, it in showing.types, { set(showing.copy(types = showing.types.toggled(it))) }) }
    Facet("Archive", listOf(true)) { ChipButton("Archived tasks too", showing.archived, { set(showing.copy(archived = !showing.archived)) }) }
}

@Composable
private fun <T> Facet(title: String, options: List<T>, chip: @Composable (T) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(9.dp)) {
    Text(title, color = LoomisTheme.colors.quiet, style = type(14f, Medium))
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { options.forEach { chip(it) } }
}

@Composable
private fun ViewsSheet(data: ListData, sheets: Sheets<ListOver>, onOpen: (SavedView) -> Unit) {
    val actions = LocalActions.current
    Sheet("Saved views", sheets::closed) { close ->
        SheetRows {
            val now = data.views.find { it.id == data.showing.saved }
            data.views.forEach { view ->
                val detail = listOf(if (view.layout == Layout.Board) "Board" else "List", if (view.showing.on == 0) "no filter" else count(view.showing.on, "filter")).joinToString()
                SheetRow(view.name, detail, chosen = view == now) { onOpen(view); close() }
            }
            if (now != null) {
                SheetRow("Show everything again") { actions.show(data.project.id, Showing()); close() }
                if (data.showing != now.showing) SheetRow("Save changes to “${now.name}”", mark = { Icon(Icons.Check, null, Modifier.size(20.dp)) }) {
                    actions.send(Call.SaveView(data.project.id, now.id, now.name, data.showing, now.layout), "View saved")
                    close()
                }
                SheetRow("Delete “${now.name}”", color = LoomisTheme.colors.bad.text) { sheets.show(ListOver.DropView(now)); close() }
            }
            SheetRow("Save this as a new view", mark = { Icon(Icons.Plus, null, Modifier.size(20.dp)) }) { sheets.show(ListOver.SaveView); close() }
        }
    }
}

/** What a view does not keep, in words, or nothing. */
internal fun Showing.unsaved(): String? {
    val lost = listOfNotNull(
        "labels".takeIf { labels.isNotEmpty() },
        "due dates".takeIf { due.isNotEmpty() },
        "sprints".takeIf { sprints.isNotEmpty() },
        "the archive".takeIf { archived },
        "grouping by ${group.name.lowercase()}".takeIf { group == GroupBy.Milestone || group == GroupBy.Release },
    )
    return if (lost.isEmpty()) null else "Not kept in a view: ${lost.joinToString()}."
}

@Composable
private fun SaveViewSheet(data: ListData, layout: Layout, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var name by rememberSaveable { mutableStateOf("") }
    Sheet("Save this view", onClosed) { close ->
        fun save() = sending.send(Call.SaveView(data.project.id, null, name.trim(), data.showing, layout), "View saved") { reply ->
            haptics.confirm()
            reply.read(String.serializer())?.let { actions.show(data.project.id, data.showing.copy(saved = it)) }
            close()
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
        Form({ MainButton("Save view", ::save, enabled = !sending.busy) }) {
            Plain(name, { name = it }, "Mine this week", type(22f, Medium, -0.02f), Modifier.fillMaxWidth().padding(vertical = 4.dp).focusRequester(focus), onDone = ::save)
            Text(data.showing.unsaved() ?: "It keeps the filter, the groups and the order.", color = LoomisTheme.colors.quiet, style = type(14.5f))
        }
    }
}

/** What can be done to the chosen tasks. */
@Composable
private fun ChosenBar(chosen: List<Task>, sheets: Sheets<ListOver>, onDone: () -> Unit) {
    val colors = LoomisTheme.colors
    val several = rememberSeveral(chosen, onDone)
    Row(
        Modifier.padding(start = 14.dp, end = 14.dp, bottom = 10.dp).fillMaxWidth().floats(Corners.Card).background(colors.main, Corners.Card).heightIn(min = 60.dp).padding(horizontal = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconAction(Icons.Close, "Stop choosing", onDone, tint = colors.onMain)
        Text("${chosen.size} chosen", Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, colors.onMain, style = type(15f, Strong, figures = true))
        Box(Modifier.press({ several.move(TasksTo.Done, "done") }, Corners.Control).heightIn(min = 48.dp).padding(horizontal = 12.dp), Alignment.Center) {
            Text("Mark done", color = colors.onMain, style = type(15f, Strong))
        }
        IconAction(Icons.More, "More for the chosen tasks", { sheets.show(ListOver.Several) }, tint = colors.onMain)
    }
}

/** Changes the chosen tasks in one step, and ends the choosing once that went through. */
private class Several(tasks: List<Task>, private val actions: Actions, private val onDone: () -> Unit) {
    private val ids = tasks.map { it.id }

    fun change(change: TaskChange, said: String) = send(Call.EditTasks(ids, change), said)

    fun move(to: TasksTo, said: String) = send(Call.MoveTasks(ids, to), said)

    /** Says how many changed: some may be like that already, or not this person's to change. */
    private fun send(call: Call, said: String) = actions.send(call) { reply ->
        actions.say("${count(reply.read(Int.serializer()) ?: ids.size, "task")} $said", reply.undo)
        onDone()
    }
}

@Composable
private fun rememberSeveral(tasks: List<Task>, onDone: () -> Unit): Several = Several(tasks, LocalActions.current, onDone)

@Composable
private fun SeveralSheets(chosen: List<Task>, data: ListData, sheets: Sheets<ListOver>, onDone: () -> Unit) {
    val sheet = sheets.open ?: return
    val options = data.options
    val several = rememberSeveral(chosen, onDone)
    val today = LocalHere.current.today
    fun <T> shared(of: (Task) -> T): Set<T> = chosen.map(of).toSet().takeIf { it.size == 1 }.orEmpty()
    when (sheet) {
        ListOver.Several -> SeveralSheet(chosen.size, data, several, sheets)
        ListOver.Status -> Picker("Status", options.states.map { Option(it.id, it.name) { StatusMark(it) } }, shared { it.state.id }, { id ->
            several.move(TasksTo.State(id), "moved to ${options.states.find { it.id == id }?.name}")
        }, sheets::closed)
        ListOver.Assignee -> Picker("Who is doing these?", peopleOptions(options.people), shared { it.assignee?.id }, { id ->
            several.change(TaskChange.Assignee(id), options.people.find { it.id == id }?.let { "assigned to ${it.first}" } ?: "without anybody now")
        }, sheets::closed)
        ListOver.Priority -> Picker("How urgent are they?", Priority.entries.map { Option(it, it.label) { PriorityBars(it) } }, shared { it.priority }, {
            several.change(TaskChange.SetPriority(it), "changed")
        }, sheets::closed)
        ListOver.Due -> DaySheet("When are they due?", shared { it.due }.singleOrNull(), today, { several.change(TaskChange.Due(it), if (it == null) "without a date now" else "moved") }, sheets::closed)
        ListOver.Milestone -> Picker("Milestone", options.milestones.map { Option<String?>(it.id, it.name) {} } + Option(null, "None") {}, emptySet(), { several.change(TaskChange.Milestone(it), "changed") }, sheets::closed)
        ListOver.Sprint -> Picker("Sprint", options.sprints.map { it.option(today) } + Option(null, "None") {}, emptySet(), { several.change(TaskChange.Sprint(it), if (it == null) "taken out of the sprint" else "planned") }, sheets::closed)
        ListOver.Archive -> Confirm(
            "Archive ${count(chosen.size, "task")}?",
            "They leave the lists and boards for everybody. Each can be restored from its page.",
            "Archive",
            { several.change(TaskChange.Archived(true), "archived") },
            sheets::closed,
        )
        else -> {}
    }
}

@Composable
private fun SeveralSheet(size: Int, data: ListData, several: Several, sheets: Sheets<ListOver>) = Sheet("$size chosen", sheets::closed) { close ->
    val then = { next: ListOver -> { sheets.show(next); close() } }
    SheetRows {
        SheetRow("Move to In review") { several.move(TasksTo.Review, "moved to In review"); close() }
        SheetRow("Status", onClick = then(ListOver.Status))
        SheetRow("Assignee", onClick = then(ListOver.Assignee))
        SheetRow("Priority", onClick = then(ListOver.Priority))
        if (data.options.canPlan) SheetRow("Due", onClick = then(ListOver.Due))
        if (data.options.milestones.isNotEmpty()) SheetRow("Milestone", onClick = then(ListOver.Milestone))
        if (data.options.sprints.isNotEmpty()) SheetRow("Sprint", onClick = then(ListOver.Sprint))
        SheetRow("Archive", color = LoomisTheme.colors.bad.text, onClick = then(ListOver.Archive))
    }
}
