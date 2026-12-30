package com.loomis.mobile.ui.screens

import androidx.compose.animation.animateBounds
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.LookaheadScope
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Column
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.ProjectData
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.State
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TasksData
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalBottomSpace
import com.loomis.mobile.ui.parts.PriorityBars
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.Shelf
import com.loomis.mobile.ui.parts.StatusMark
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.dueWord
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.floats
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.landing
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.shakes
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.urgent
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.abs
import kotlin.math.min
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** A card in the air: where it is, and the place it would land in. */
@Stable
private class Lifted(val task: Task, val width: Int, val height: Int, val grab: Offset, start: Offset, column: Int, index: Int) {
    val from = column to index
    var finger by mutableStateOf(start)
    var column by mutableIntStateOf(column)
    var index by mutableIntStateOf(index)
    var landing by mutableStateOf(false)
    var moved = false
}

/** The columns with [task] taken out and put at [index] of the status [to]. Nothing moves when that status is gone. */
internal fun placed(columns: List<Column>, task: Task, to: String, index: Int): List<Column> {
    if (columns.none { it.state.id == to }) return columns
    return columns.map { column ->
        val rest = column.tasks.filter { it.id != task.id }
        if (column.state.id != to) return@map column.copy(tasks = rest)
        val at = index.coerceIn(0, rest.size)
        column.copy(tasks = rest.take(at) + task.copy(state = column.state) + rest.drop(at))
    }
}

/** The status a card goes to by its button: the next one, and from the end back to where work waits. */
internal fun nextState(columns: List<Column>, at: Int): State? {
    val steps = columns.map { it.state }.filter { it.category != StatusCategory.Canceled }
    val state = columns[at].state
    if (state.category == StatusCategory.Done || state.category == StatusCategory.Canceled) {
        return steps.find { it.category == StatusCategory.Todo } ?: steps.firstOrNull()?.takeIf { it.id != state.id }
    }
    return steps.getOrNull(steps.indexOf(state) + 1)
}

/** A board to draw: its columns, and what each one means for a task. Only an [ordered] one keeps the place a card was dropped at. */
internal class Lanes(val columns: List<Column>, val today: Int, val ordered: Boolean, val status: (Task, Int) -> State?, val next: (Task, Int) -> State?)

internal fun ProjectData.lanes() = Lanes(columns, today, ordered = true, status = { _, at -> columns[at].state }, next = { _, at -> nextState(columns, at) })

/** This person's tasks of every project side by side. A column stands for the status that is the same in the project of each task. */
internal fun TasksData.lanes(): Lanes {
    val all = groups.flatMap { it.tasks } + done
    val columns = stages.map { stage ->
        val states = stage.states.map { it.state.id }.toSet()
        Column(State(stage.name, stage.name, stage.category), all.filter { it.state.id in states })
    }
    fun status(task: Task, at: Int) = stages[at].states.find { it.project == task.project.id }?.state
    return Lanes(columns, today, ordered = false, ::status) { task, at ->
        val own = stages.indices.mapNotNull { i -> status(task, i)?.let { i to Column(it, emptyList()) } }
        val here = own.indexOfFirst { it.first == at }
        // Its project may not have the status it is held over.
        if (here < 0) null else nextState(own.map { it.second }, here)
    }
}

/** The board of this person's own tasks. */
@Composable
internal fun MineBoard(tasks: TasksData, page: LazyListState, onDrag: (Boolean) -> Unit) = Board(remember(tasks) { tasks.lanes() }, page, onDrag)

@Composable
internal fun BoardView(project: ProjectRef?, list: LazyListState, fresh: Any, place: Place, head: LazyListScope.() -> Unit) {
    if (project != null) Watch(Screen.Project(project.id))
    val open by LocalActions.current.loomis.openProjects.collectAsStateWithLifecycle()
    val data = open[project?.id]
    var dragging by remember { mutableStateOf(false) }
    val sheets = remember { Sheets<ListOver>() }
    if (project != null) ListSheets(project.id, sheets, place)
    TabPage("Tasks", LocalSession.current.loaded, list, fresh, scrolls = !dragging, bottom = 0.dp) {
        head()
        if (project != null) item("show") { ShowBar(data?.showing, sheets, place) }
        item("board") { if (data == null) Skeleton() else key(data.card.project.id) { Board(remember(data) { data.lanes() }, list) { dragging = it } } }
    }
}

/** From one column to the next. */
private val STEP = 318.dp

/**
 * The columns side by side, each with its own scroll once the head of the page has gone. Hold a card
 * to lift it and drag it to its place: both ways scroll at the edges. A card held and let go opens
 * its menu; its button moves it one status on.
 */
@Composable
private fun Board(lanes: Lanes, page: LazyListState, onDrag: (Boolean) -> Unit) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val glide = moving.defaultSpatialSpec<Offset>()
    val lift = moving.fastSpatialSpec<Float>()
    val still = LocalReducedMotion.current
    val columns by rememberUpdatedState(lanes.columns)
    val rules by rememberUpdatedState(lanes)
    val ids = lanes.columns.map { it.state.id }
    val places = remember(ids) { arrayOfNulls<LayoutCoordinates>(ids.size) }
    val cards = remember(ids) { HashMap<String, LayoutCoordinates>() }
    // It opens on the first column with something in it.
    val shelf = rememberScrollState(with(density) { STEP.roundToPx() } * lanes.columns.indexOfFirst { it.tasks.isNotEmpty() }.coerceAtLeast(0))
    val scrolls = ids.map { key(it) { rememberScrollState() } }
    val window = LocalWindowInfo.current.containerSize.height
    val room by remember(page) { derivedStateOf { page.layoutInfo.run { viewportSize.height - beforeContentPadding } } }
    val tall = if (room > 0) room else window
    var board by remember { mutableStateOf<LayoutCoordinates?>(null) }
    // A status added or removed ends a drag: the card is back in its column at once.
    var lifted by remember(ids) { mutableStateOf<Lifted?>(null) }
    var sent by remember(ids) { mutableStateOf<List<Column>?>(null) }
    val rise = remember { Animatable(0f) }
    val settle = remember { Animatable(Offset.Zero, Offset.VectorConverter) }
    LaunchedEffect(lanes.columns) { sent = null }
    LaunchedEffect(lifted == null) { onDrag(lifted != null) }

    val card = lifted
    val shown = if (card != null) placed(lanes.columns, card.task, ids[card.column], card.index) else sent ?: lanes.columns

    fun move(task: Task, column: Int, index: Int) {
        val to = rules.status(task, column) ?: return actions.refuse("${task.project.name} has no status “${columns[column].state.name}”")
        val next = placed(columns, task, columns[column].state.id, index)
        val before = next[column].tasks.let { tasks -> tasks.getOrNull(tasks.indexOfFirst { it.id == task.id } + 1)?.id }.takeIf { rules.ordered }
        sent = next
        val said = if (to.category == StatusCategory.Done) "Done. Nice work" else "Moved to ${to.name}"
        actions.send(Call.MoveTask(task.id, to.id, before), said, task.id, failed = { sent = null })
    }

    /** Where a card or column stands on the board now. */
    fun spot(of: LayoutCoordinates?, seen: Boolean = false): Rect? = of?.takeIf { it.isAttached }?.let { board?.takeIf { it.isAttached }?.localBoundingBoxOf(it, seen) }

    /** Which place the middle of the lifted card is over. */
    fun aim(card: Lifted) {
        val middle = card.finger - card.grab + Offset(card.width / 2f, card.height / 2f)
        val column = places.indices.filter { spot(places[it]) != null }.minByOrNull { abs(spot(places[it])!!.center.x - middle.x) } ?: return
        val rest = columns[column].tasks.filter { it.id != card.task.id }
        val index = rest.indexOfFirst { task -> spot(cards[task.id])?.let { it.center.y > middle.y } == true }.let { if (it < 0) rest.size else it }
        if (column to index != card.column to card.index) {
            card.column = column
            card.index = index
            haptics.tick()
        }
    }

    Box(
        Modifier.arrives().fillMaxWidth().height(with(density) { tall.toDp() })
            .nestedScroll(remember(page) { HeadFirst(page) }).onGloballyPositioned { board = it }.pointerInput(ids) {
            detectDragGesturesAfterLongPress(
                onDragStart = { at ->
                    val task = columns.flatMap { it.tasks }.find { spot(cards[it.id], seen = true)?.contains(at) == true }
                    val place = spot(cards[task?.id])
                    if (lifted != null || task == null || place == null) return@detectDragGesturesAfterLongPress
                    val column = columns.indexOfFirst { task in it.tasks }
                    haptics.dragStart()
                    lifted = Lifted(task, place.width.toInt(), place.height.toInt(), at - place.topLeft, at, column, columns[column].tasks.indexOf(task))
                    scope.launch {
                        rise.snapTo(0f)
                        rise.animateTo(1f, lift)
                    }
                },
                onDrag = { change, by ->
                    lifted?.takeIf { !it.landing }?.let {
                        change.consume()
                        it.moved = true
                        if (!it.task.canEdit) return@let
                        it.finger += by
                        aim(it)
                    }
                },
                onDragEnd = {
                    lifted?.takeIf { !it.landing }?.let { up ->
                        up.landing = true
                        scope.launch {
                            val now = up.finger - up.grab
                            settle.snapTo(now)
                            launch { rise.animateTo(0f, lift) }
                            settle.animateTo(spot(cards[up.task.id])?.topLeft ?: now, glide)
                            if (up.from != up.column to up.index && (rules.ordered || up.from.first != up.column)) {
                                haptics.dragEnd()
                                move(up.task, up.column, up.index)
                            } else if (!up.moved) {
                                go.open(Over.Menu(up.task))
                            } else if (!up.task.canEdit) {
                                haptics.reject()
                            }
                            lifted = null
                            // The edges moved the shelf by any distance: it comes to rest on a column.
                            shelf.animateScrollTo(landing(shelf.value.toFloat(), 0f, with(density) { STEP.toPx() }, shelf.maxValue.toFloat()).toInt())
                        }
                    }
                },
                onDragCancel = { lifted = null },
            )
        },
    ) {
        LookaheadScope {
            Shelf(STEP, Modifier.fillMaxHeight(), shelf, padding = PaddingValues(horizontal = 20.dp), gap = 12.dp, enabled = card == null) {
                shown.forEachIndexed { i, column ->
                    BoardColumn(column, scrolls[i], card == null, tall, Modifier.onGloballyPositioned { places[i] = it }) { task ->
                        key(task.id) {
                            Box(Modifier.animateBounds(this@LookaheadScope, boundsTransform = { _, _ -> if (still) snap() else tween(220, easing = Glide) })) {
                                TaskCard(
                                    task,
                                    lanes.today,
                                    lanes.next(task, i).takeIf { task.canEdit },
                                    Modifier.onGloballyPositioned { cards[task.id] = it }.graphicsLayer { alpha = if (task.id == card?.task?.id) 0f else 1f }
                                        .shakes(actions.refused[task.id]),
                                    onOpen = { if (lifted == null) go.task(task.id) },
                                ) { next ->
                                    if (lifted != null) return@TaskCard
                                    haptics.confirm()
                                    move(task, rules.columns.indices.first { rules.status(task, it)?.id == next.id }, if (next.category == StatusCategory.Done) 0 else Int.MAX_VALUE)
                                }
                            }
                        }
                    }
                }
            }
        }
        if (card != null) {
            val step = with(density) { 9.dp.toPx() }
            val edge = with(density) { 56.dp.toPx() }
            LaunchedEffect(card) {
                while (!card.landing) {
                    withFrameMillis { }
                    if (!card.moved || !card.task.canEdit) continue
                    val wide = board?.size?.width ?: 0
                    val aside = if (card.finger.x < edge) -step else if (card.finger.x > wide - edge) step else 0f
                    val height = board?.takeIf { it.isAttached }?.localToWindow(card.finger)?.y ?: continue
                    val down = if (height < edge * 2) -step else if (height > window - edge * 3) step else 0f
                    val slid = if (aside != 0f) shelf.scrollBy(aside) else 0f
                    val column = scrolls[card.column]
                    // The head of the page goes first and comes back last, as under a finger that scrolls.
                    val rolled = if (down < 0f) column.scrollBy(down) else 0f
                    val dropped = if (down != 0f && rolled == 0f) page.scrollBy(down) else 0f
                    val rest = if (down > 0f && dropped == 0f) column.scrollBy(down) else rolled
                    // The board moved under a finger that stands still.
                    if (dropped != 0f) card.finger += Offset(0f, dropped)
                    if (slid != 0f || dropped != 0f || rest != 0f) aim(card)
                }
            }
            val tilt = if (still) 0f else 2f
            Box(
                Modifier.width(with(density) { card.width.toDp() }).graphicsLayer {
                    val at = if (card.landing) settle.value else card.finger - card.grab
                    translationX = at.x
                    translationY = at.y
                    scaleX = 1f + 0.03f * rise.value
                    scaleY = scaleX
                    rotationZ = tilt * rise.value
                },
            ) { TaskCard(card.task, lanes.today, lanes.next(card.task, card.from.first).takeIf { card.task.canEdit }, Modifier.floats(Corners.Control), {}) { } }
        }
    }
}

/** Scrolling down a column first takes the head of the page away, so the columns get the whole screen. */
private class HeadFirst(private val page: LazyListState) : NestedScrollConnection {
    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset =
        if (available.y < 0f) Offset(0f, -page.dispatchRawDelta(-available.y)) else Offset.Zero
}

/** A list that reaches the bars at the foot of a screen [tall] high gets room to come out from behind them. */
private fun Modifier.clears(bars: Dp, tall: Int): Modifier = layout { measurable, limits ->
    val list = measurable.measure(limits)
    val room = bars.roundToPx()
    layout(list.width, if (list.height > tall - room - HEAD.roundToPx()) list.height + room else list.height) { list.place(0, 0) }
}

/** The name of a column, with the space around it. */
private val HEAD = 54.dp

/** Cards of a column that show at first; the rest wait behind a button, so a long column stays quick. */
private const val FIRST = 15

@Composable
private fun BoardColumn(column: Column, scroll: ScrollState, scrolls: Boolean, tall: Int, modifier: Modifier, card: @Composable (Task) -> Unit) {
    val colors = LoomisTheme.colors
    var most by rememberSaveable { mutableIntStateOf(FIRST) }
    Column(modifier.width(306.dp).background(colors.soft, Corners.Card).padding(6.dp)) {
        Row(Modifier.heightIn(min = 42.dp).padding(horizontal = 12.dp).semantics(mergeDescendants = true) { heading() }, Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
            StatusMark(column.state)
            Text(column.state.name, style = type(15f, Strong), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
            Quiet("${column.tasks.size}", size = 15f)
        }
        Column(Modifier.weight(1f, fill = false).clip(Corners.Control).verticalScroll(scroll, scrolls).clears(LocalBottomSpace.current, tall), Arrangement.spacedBy(6.dp)) {
            column.tasks.take(most).forEach { card(it) }
            if (column.tasks.size > most) TextAction("Show ${min(FIRST, column.tasks.size - most)} more", { most += FIRST }, Modifier.align(Alignment.CenterHorizontally))
            if (column.tasks.isEmpty()) {
                Text("Nothing here", Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 22.dp), colors.quiet, textAlign = TextAlign.Center, style = type(14f))
            }
        }
    }
}

@Composable
private fun TaskCard(task: Task, today: Int, next: State?, modifier: Modifier, onOpen: () -> Unit, onNext: (State) -> Unit) {
    val colors = LoomisTheme.colors
    val done = task.state.category == StatusCategory.Done
    val (due, tint) = task.dueWord(today, done)
    val edge = if (task.pressing && !done) colors.priority(task.priority).copy(alpha = 0.5f) else colors.line
    Column(
        modifier.fillMaxWidth().clip(Corners.Control).background(colors.card).urgent(task, done, bar = false).border(1.dp, edge, Corners.Control).padding(start = 14.dp, end = 14.dp, top = 14.dp, bottom = 8.dp),
        Arrangement.spacedBy(6.dp),
    ) {
        Column(Modifier.fillMaxWidth().tap(onOpen, label = "Open")) {
            Row {
                Text(task.key, Modifier.weight(1f), colors.quiet, fontFamily = mono, style = type(12.5f))
                if (!done && task.priority != Priority.None) PriorityBars(task.priority, Modifier.padding(end = 7.dp).semantics { contentDescription = "${task.priority.label} priority" })
                Text(due, color = tint, style = type(12.5f, Medium))
            }
            Text(task.title, Modifier.padding(top = 3.dp), style = type(16f, Medium, -0.01f, 1.3f), maxLines = 4, overflow = TextOverflow.Ellipsis)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Avatar(task.assignee, size = 28.dp)
            val steps = task.subtasks
            val who = task.assignee?.name ?: "Nobody"
            Text(
                if (steps.total > 0) "${steps.done} of ${count(steps.total, "step")}" else task.assignee?.first ?: "Nobody",
                Modifier.weight(1f).semantics { contentDescription = listOfNotNull(who, count(steps.total, "step").takeIf { steps.total > 0 }?.let { "${steps.done} of $it" }).joinToString() },
                colors.quiet,
                style = type(13f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (next == null) {
                Spacer(Modifier.height(44.dp))
            } else {
                Row(
                    Modifier.offset(x = 8.dp).press({ onNext(next) }, Corners.Control).semantics { contentDescription = "Move ${task.title} to ${next.name}" }
                        .heightIn(min = 44.dp).padding(horizontal = 10.dp),
                    Arrangement.spacedBy(6.dp),
                    Alignment.CenterVertically,
                ) {
                    val reopen = task.state.category == StatusCategory.Done
                    Text(if (reopen) "Reopen" else next.name, color = colors.accent, style = type(13f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Icon(Icons.Move, null, Modifier.size(14.dp), tint = colors.accent)
                }
            }
        }
    }
}
