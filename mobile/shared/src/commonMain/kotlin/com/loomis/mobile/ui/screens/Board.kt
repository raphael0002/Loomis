package com.loomis.mobile.ui.screens

import androidx.compose.animation.animateBounds
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State as Held
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.LookaheadScope
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.Column
import com.loomis.mobile.ui.model.Label
import com.loomis.mobile.ui.model.Order
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.ProjectData
import com.loomis.mobile.ui.model.State
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TasksData
import com.loomis.mobile.ui.model.Timer
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ClockText
import com.loomis.mobile.ui.parts.Counted
import com.loomis.mobile.ui.parts.Dot
import com.loomis.mobile.ui.parts.DueMark
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalBottomSpace
import com.loomis.mobile.ui.parts.LocalPrefs
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.PriorityTag
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Shelf
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.StatusMark
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.elapsedSeconds
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.floats
import com.loomis.mobile.ui.parts.landing
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.pulses
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.shakes
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.urgency
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.Haptics
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlin.math.abs
import kotlin.math.min
import kotlin.math.roundToInt
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** A card in the air: where it is, and the place it would land in. */
@Stable
private class Lifted(val task: Task, val width: Int, val height: Int, val grab: Offset, start: Offset, column: Int, index: Int) {
    val from = column to index
    private val start = start
    private var travel = Offset.Zero
    var finger by mutableStateOf(start)
    var column by mutableIntStateOf(column)
    var index by mutableIntStateOf(index)
    var landing by mutableStateOf(false)

    /** Whether it was carried, and not only held by a finger that trembles. */
    var moved = false
        private set

    /** The finger went on [by]. Less than [slop] in all is no way. */
    fun goes(by: Offset, slop: Float) {
        travel += by
        moved = moved || travel.getDistance() > slop
        if (moved && task.canEdit) finger = start + travel
    }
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

/** A card on its way to [index] of the status [to], and whether that was [answered]. */
internal class Sent(val task: Task, val to: String, val index: Int, var answered: Boolean = false)

/** The columns with everything that was [sent] in its new place already. */
internal fun List<Column>.with(sent: List<Sent>): List<Column> = sent.fold(this) { columns, one -> placed(columns, one.task, one.to, one.index) }

/** What is still on its way now that these columns came. They know what was answered, and a card that has its new status has arrived. */
internal fun List<Column>.waits(sent: List<Sent>): List<Sent> = sent.filter { one ->
    !one.answered && (one.task.state.id == one.to || none { column -> column.state.id == one.to && column.tasks.any { it.id == one.task.id } })
}

/** The place for a card whose middle is [at], among those with these [middles]. One that is not drawn has none: below the last drawn card is after that one, not after the hidden ones. */
internal fun placeAt(middles: List<Float?>, at: Float): Int {
    val below = middles.indexOfFirst { it != null && it > at }
    val last = middles.indexOfLast { it != null }
    return if (below >= 0) below else if (last >= 0) last + 1 else middles.size
}

/** How many cards of a column are drawn when that is [most]: one that is [held] over it takes no other's room, and where it is [landing] it stays in sight. */
internal fun drawn(most: Int, held: Int?, landing: Boolean): Int = if (held == null) most else if (landing) maxOf(most, held + 1) else most + 1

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

/** Only the own order of a board is kept by hand. Sorted by something else, a card goes where that puts it. */
internal fun ProjectData.lanes(): Lanes {
    val order = showing.order
    val sorted = columns.map { column ->
        when (order) {
            Order.Manual -> column
            Order.Priority -> column.copy(tasks = column.tasks.sortedBy { it.priority.rank })
            // Tasks are numbered as they are made.
            Order.Newest -> column.copy(tasks = column.tasks.sortedByDescending { it.key.substringAfterLast('-').toIntOrNull() ?: 0 })
        }
    }
    return Lanes(sorted, today, ordered = order == Order.Manual, status = { _, at -> columns[at].state }, next = { _, at -> nextState(columns, at) })
}

/** Urgent first, and those without a priority last. */
internal val Priority.rank: Int get() = if (this == Priority.None) Priority.entries.size else ordinal

/** Whether a column shows as a narrow strip: one without tasks does, unless it was opened or folded by hand. */
internal fun Column.folds(byHand: Map<String, Boolean>): Boolean = byHand[state.id] ?: tasks.isEmpty()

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
internal fun MineBoard(tasks: TasksData, modifier: Modifier = Modifier) = Board(remember(tasks) { tasks.lanes() }, "mine", tasks.timer, modifier)

/** The board of a project. */
@Composable
internal fun ProjectBoard(data: ProjectData, modifier: Modifier = Modifier) {
    val home by LocalActions.current.loomis.home.collectAsStateWithLifecycle()
    val project = data.card.project.id
    Board(remember(data) { data.lanes() }, project, home?.timer, modifier, project.takeIf { data.canCreateTask })
}

/** Where the board stands: its parts, the card in the air, and where that would land. */
@Stable
private class Bench(val lanes: Held<Lanes>, val ids: List<String>, val shelf: ScrollState, val haptics: Haptics, private val actions: Actions) {
    val places = arrayOfNulls<LayoutCoordinates>(ids.size)
    val cards = HashMap<String, LayoutCoordinates>()
    var board by mutableStateOf<LayoutCoordinates?>(null)
    var lifted by mutableStateOf<Lifted?>(null)
    private val sent = mutableStateListOf<Sent>()
    val rise = Animatable(0f)
    val settle = Animatable(Offset.Zero, Offset.VectorConverter)
    val columns by derivedStateOf { lanes.value.columns.with(sent) }

    /** What shows: a card in the air stands where it would land. */
    val shown by derivedStateOf { lifted?.let { placed(columns, it.task, ids[it.column], it.index) } ?: columns }

    /** Other columns came from the core. */
    fun came() {
        sent.retainAll(lanes.value.columns.waits(sent))
    }

    /** Where a card or column stands on the board now. */
    fun spot(of: LayoutCoordinates?, seen: Boolean = false): Rect? = of?.takeIf { it.isAttached }?.let { board?.takeIf { it.isAttached }?.localBoundingBoxOf(it, seen) }

    /** Where each column begins on the shelf. */
    fun stops(): List<Float> = places.mapNotNull { spot(it)?.left }.map { shelf.value + it - MARGIN_PX }

    var MARGIN_PX = 0f

    /** Which place the middle of the lifted card is over. */
    fun aim(card: Lifted) {
        val middle = card.finger - card.grab + Offset(card.width / 2f, card.height / 2f)
        val column = places.indices.filter { spot(places[it]) != null }.minByOrNull { at -> spot(places[at])?.let { maxOf(it.left - middle.x, middle.x - it.right, 0f) } ?: Float.MAX_VALUE } ?: return
        val rest = columns.getOrNull(column)?.tasks.orEmpty().filter { it.id != card.task.id }
        val index = placeAt(rest.map { spot(cards[it.id])?.center?.y }, middle.y)
        if (column to index != card.column to card.index) {
            card.column = column
            card.index = index
            haptics.tick()
        }
    }

    /** Puts [task] at [index] of the status [id]. Nothing happens when that was removed meanwhile. */
    fun move(task: Task, id: String, index: Int) {
        val rules = lanes.value
        val column = columns.indexOfFirst { it.state.id == id }
        if (column < 0) return
        val to = rules.status(task, column) ?: return actions.refuse("${task.project.name} has no status “${columns[column].state.name}”")
        val one = Sent(task, id, index)
        val next = placed(columns, task, id, index)
        val before = next[column].tasks.let { tasks -> tasks.getOrNull(tasks.indexOfFirst { it.id == task.id } + 1)?.id }.takeIf { rules.ordered }
        sent += one
        val said = if (to.category == StatusCategory.Done) "Done. Nice work" else if (to.id == task.state.id) "Order changed" else "Moved to ${to.name}"
        actions.send(Call.MoveTask(task.id, to.id, before), said, task.id, failed = { sent -= one }) { one.answered = true }
    }

    /** The way without dragging: to the top of what is done, and to the end of anything else. */
    fun moveTo(task: Task, to: State) = move(task, to.id, if (to.category == StatusCategory.Done) 0 else Int.MAX_VALUE)

    fun lift(at: Offset): Boolean {
        val task = columns.flatMap { it.tasks }.find { spot(cards[it.id], seen = true)?.contains(at) == true }
        val place = spot(cards[task?.id])
        if (lifted != null || task == null || place == null) return false
        val column = columns.indexOfFirst { task in it.tasks }
        haptics.dragStart()
        lifted = Lifted(task, place.width.toInt(), place.height.toInt(), at - place.topLeft, at, column, columns[column].tasks.indexOf(task))
        return true
    }

    /** Lets the card go. What that changes is sent at once: the page may be left before the card has landed. */
    fun letGo(up: Lifted) {
        up.landing = true
        if (up.from != up.column to up.index && (lanes.value.ordered || up.from.first != up.column)) {
            haptics.dragEnd()
            move(up.task, ids[up.column], up.index)
        } else if (up.moved && !up.task.canEdit) {
            haptics.reject()
        }
    }

    /** The card flies to its place. What follows when it was held and not carried is left to [onHeld]. */
    suspend fun land(up: Lifted, glide: FiniteAnimationSpec<Offset>, lift: FiniteAnimationSpec<Float>, onHeld: () -> Unit) = coroutineScope {
        val now = up.finger - up.grab
        settle.snapTo(now)
        launch { rise.animateTo(0f, lift) }
        settle.animateTo(spot(cards[up.task.id])?.topLeft ?: now, glide)
        if (!up.moved) onHeld()
        lifted = null
        // The edges moved the shelf by any distance: it comes to rest on a column.
        shelf.animateScrollTo(landing(shelf.value.toFloat(), 0f, stops(), shelf.maxValue.toFloat()).roundToInt())
    }
}

/** The space at the sides of a board, and between its columns. */
private val MARGIN = 16.dp
private val GAP = 12.dp

/** A folded column. */
private val NARROW = 52.dp

/**
 * The columns side by side under a strip that names them, follows the shelf and jumps along it. Hold
 * a card to lift it and drag it to its place: both ways scroll at the edges, faster the further out.
 * A card held and let go opens its menu, and its arrow moves it without any dragging. Empty columns
 * are narrow until they are pressed. [adds] is the project a task can be written down for here.
 */
@Composable
private fun Board(lanes: Lanes, name: String, timer: Timer?, modifier: Modifier, adds: String? = null) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val prefs = LocalPrefs.current
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    val still = LocalReducedMotion.current
    val glide: FiniteAnimationSpec<Offset> = if (still) snap() else spring(0.78f, 420f)
    val lift = moving.fastSpatialSpec<Float>()
    val rules = rememberUpdatedState(lanes)
    val ids = lanes.columns.map { it.state.id }
    var byHand by remember(name) { mutableStateOf(prefs.folded(name)) }
    fun fold(id: String, folded: Boolean) {
        haptics.toggle(!folded)
        byHand = byHand + (id to folded)
        prefs.keepFolded(name, byHand)
    }
    BoxWithConstraints(modifier.fillMaxSize()) {
        val several = maxWidth >= 600.dp
        val wide = if (several) 300.dp else minOf(maxWidth * 0.82f, 330.dp)
        val shelf = rememberScrollState()
        // A status added or removed ends a drag: the card is back in its column at once.
        val desk = remember(ids) { Bench(rules, ids, shelf, haptics, actions) }
        desk.MARGIN_PX = with(density) { MARGIN.toPx() }
        LaunchedEffect(lanes.columns) { desk.came() }
        val jump: (Int) -> Unit = { at -> scope.launch { desk.stops().getOrNull(at)?.let { shelf.animateScrollTo(it.roundToInt(), spring(0.9f, 380f)) } } }
        Column(Modifier.fillMaxSize()) {
            if (!several) StatusStrip(desk, { lanes.columns[it].folds(byHand) }, jump) { at -> fold(ids[at], !lanes.columns[at].folds(byHand)) }
            val scrolls = ids.map { key(it) { rememberScrollState() } }
            Box(
                Modifier.arrives().weight(1f).fillMaxWidth().clipToBounds().onGloballyPositioned { desk.board = it }.pointerInput(desk) {
                    detectDragGesturesAfterLongPress(
                        onDragStart = { at ->
                            if (desk.lift(at)) scope.launch {
                                desk.rise.snapTo(0f)
                                desk.rise.animateTo(1f, lift)
                            }
                        },
                        onDrag = { change, by ->
                            desk.lifted?.takeIf { !it.landing }?.let {
                                change.consume()
                                it.goes(by, viewConfiguration.touchSlop)
                                if (it.moved && it.task.canEdit) desk.aim(it)
                            }
                        },
                        onDragEnd = {
                            desk.lifted?.takeIf { !it.landing }?.let { up ->
                                desk.letGo(up)
                                scope.launch { desk.land(up, glide, lift) { go.open(Over.Menu(up.task)) } }
                            }
                        },
                        onDragCancel = { desk.lifted = null },
                    )
                },
            ) {
                Columns(desk, scrolls, wide, several, lanes, timer, adds, byHand, ::fold)
                desk.lifted?.let { InTheAir(it, desk, scrolls, lanes.today, timer) }
            }
        }
    }
}

@Composable
private fun Columns(desk: Bench, scrolls: List<ScrollState>, wide: Dp, several: Boolean, lanes: Lanes, timer: Timer?, adds: String?, byHand: Map<String, Boolean>, onFold: (String, Boolean) -> Unit) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val still = LocalReducedMotion.current
    val card = desk.lifted
    var moving by remember { mutableStateOf<Pair<Task, String>?>(null) }
    val slide: FiniteAnimationSpec<Rect> = if (still) snap() else spring(0.82f, 520f)
    LookaheadScope {
        Shelf(wide + GAP, Modifier.fillMaxHeight(), desk.shelf, PaddingValues(horizontal = MARGIN), GAP, card == null, desk::stops) {
            desk.shown.forEachIndexed { at, column ->
                // What is dropped on a folded column opens it once it is there.
                val folded = lanes.columns.getOrNull(at)?.folds(byHand) == true
                val over = card?.column == at && card.moved && card.from.first != at
                val place = Modifier.onGloballyPositioned { desk.places[at] = it }
                // A column that opens or folds is another thing in the same place.
                if (folded) {
                    FoldedColumn(column, over, place) { onFold(column.state.id, false) }
                } else {
                    val held = column.tasks.indexOfFirst { it.id == card?.task?.id }.takeIf { it >= 0 }
                    BoardColumn(column, scrolls[at], card == null, over, wide, place, several, held, card?.landing == true, { onFold(column.state.id, true) }, adds) { task ->
                        key(task.id) {
                            val hole = task.id == card?.task?.id
                            Box(Modifier.animateBounds(this@LookaheadScope, boundsTransform = { _, _ -> slide }).then(if (hole) Modifier.hole() else Modifier)) {
                                TaskCard(
                                    task,
                                    lanes.today,
                                    timer,
                                    Modifier.onGloballyPositioned { desk.cards[task.id] = it }.graphicsLayer { alpha = if (hole) 0f else 1f }.shakes(actions.refused[task.id]),
                                    onOpen = { if (desk.lifted == null) go.task(task.id) },
                                    onMove = { if (desk.lifted == null) moving = task to column.state.id }.takeIf { task.canEdit },
                                )
                            }
                        }
                    }
                }
            }
        }
    }
    val from = desk.ids.indexOf(moving?.second)
    // Its status was removed while the sheet was open.
    if (from < 0) LaunchedEffect(moving) { moving = null }
    moving?.takeIf { from >= 0 }?.let { (task) -> MoveSheet(task, from, desk) { moving = null } }
}

/** Where the card in the air would land. */
@Composable
private fun Modifier.hole(): Modifier {
    val accent = LoomisTheme.colors.accent
    return drawBehind {
        val corner = CornerRadius(16.dp.toPx())
        drawRoundRect(accent.copy(alpha = 0.1f), cornerRadius = corner)
        drawRoundRect(accent.copy(alpha = 0.55f), cornerRadius = corner, style = Stroke(1.5.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 5.dp.toPx()))))
    }
}

/** The card that is held, above everything, and what scrolls while it is at an edge. */
@Composable
private fun InTheAir(card: Lifted, desk: Bench, scrolls: List<ScrollState>, today: Int, timer: Timer?) {
    val density = LocalDensity.current
    val edge = with(density) { 64.dp.toPx() }
    val step = with(density) { 14.dp.toPx() }
    val under = with(density) { LocalBottomSpace.current.toPx() }
    LaunchedEffect(card) {
        while (!card.landing) {
            withFrameMillis { }
            if (!card.moved || !card.task.canEdit) continue
            val size = desk.board?.takeIf { it.isAttached }?.size ?: continue
            val aside = shove(card.finger.x, size.width.toFloat(), edge) * step
            val down = shove(card.finger.y, size.height - under * 0.6f, edge) * step
            val slid = if (aside != 0f) desk.shelf.scrollBy(aside) else 0f
            val rolled = if (down != 0f) scrolls[card.column].scrollBy(down) else 0f
            // The board moved under a finger that stands still.
            if (slid != 0f || rolled != 0f) desk.aim(card)
        }
    }
    val tilt = if (LocalReducedMotion.current) 0f else 2f
    val ring = LoomisTheme.colors.accent
    Box(
        Modifier.width(with(density) { card.width.toDp() }).graphicsLayer {
            val at = if (card.landing) desk.settle.value else card.finger - card.grab
            translationX = at.x
            translationY = at.y
            scaleX = 1f + 0.035f * desk.rise.value
            scaleY = scaleX
            rotationZ = tilt * desk.rise.value
        },
    ) { TaskCard(card.task, today, timer, Modifier.floats(round(16)).border(1.5.dp, ring, round(16)), {}, null) }
}

/** How hard a finger at [at] pushes what is [long] on: nothing in the middle, and up to 1 or -1 at an [edge]. */
internal fun shove(at: Float, long: Float, edge: Float): Float = when {
    at < edge -> -((edge - at) / edge).coerceAtMost(1f)
    at > long - edge -> ((at - long + edge) / edge).coerceAtMost(1f)
    else -> 0f
}

/** The statuses over the board. The one in view is marked; a press goes to its column, and holding it folds that. */
@Composable
private fun StatusStrip(desk: Bench, folded: (Int) -> Boolean, onJump: (Int) -> Unit, onFold: (Int) -> Unit) {
    val narrow by rememberUpdatedState(folded)
    val colors = LoomisTheme.colors
    val at by remember(desk) {
        derivedStateOf {
            // Read for its place on the shelf, which the columns report too late to follow.
            val now = desk.shelf.value.toFloat()
            val stops = desk.stops()
            // At rest the first open column counts, not the folded ones before it.
            if (now <= 0f) desk.ids.indices.firstOrNull { !narrow(it) } ?: 0 else if (now >= desk.shelf.maxValue) stops.indexOfLast { it <= now + desk.MARGIN_PX }.coerceAtLeast(0) else stops.indices.minByOrNull { abs(stops[it] - now) } ?: 0
        }
    }
    val strip = rememberLazyListState()
    LaunchedEffect(at) { strip.animateScrollToItem((at - 1).coerceAtLeast(0)) }
    val lit = desk.lifted?.column ?: at
    LazyRow(Modifier.fillMaxWidth().padding(bottom = 4.dp), strip, PaddingValues(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        itemsIndexed(desk.shown, { _, it -> it.state.id }) { i, column ->
            val fill by animateColorAsState(if (i == lit) colors.neutral.fill else colors.neutral.fill.copy(alpha = 0f), tween(180))
            val ink by animateColorAsState(if (i == lit) colors.text else colors.quiet, tween(180))
            Row(
                Modifier.press({ onJump(i) }, round(11), role = Role.Tab, holdLabel = "Fold or open", onHold = { onFold(i) }).semantics { selected = i == at }.padding(vertical = 4.dp)
                    .background(fill, round(11)).heightIn(min = 36.dp).padding(horizontal = 10.dp),
                Arrangement.spacedBy(6.dp),
                Alignment.CenterVertically,
            ) {
                StatusMark(column.state, size = 16.dp)
                Text(column.state.name, color = ink, style = type(13.5f, Medium), maxLines = 1)
                Counted("${column.tasks.size}", type(12f).copy(fontFamily = mono), color = ink)
            }
        }
    }
}

/** Cards of a column that show at first; the rest wait behind a button, so a long column stays quick. */
private const val FIRST = 15

@Composable
private fun BoardColumn(
    column: Column,
    scroll: ScrollState,
    scrolls: Boolean,
    over: Boolean,
    wide: Dp,
    modifier: Modifier,
    headed: Boolean,
    held: Int?,
    landing: Boolean,
    onFold: () -> Unit,
    adds: String?,
    card: @Composable (Task) -> Unit,
) {
    val colors = LoomisTheme.colors
    var most by rememberSaveable { mutableIntStateOf(FIRST) }
    val draws = drawn(most, held, landing)
    LaunchedEffect(landing) { if (landing) most = draws }
    Column(modifier.width(wide).fillMaxHeight().lane(over)) {
        if (headed) {
            Row(Modifier.fillMaxWidth().padding(start = 14.dp, end = 2.dp, top = 2.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                StatusMark(column.state, size = 17.dp)
                Heading(column.state.name, Modifier.weight(1f), column.tasks.size)
                IconAction(Icons.Before, "Fold ${column.state.name}", onFold, size = 17.dp, tint = colors.quiet)
            }
        }
        Column(
            Modifier.weight(1f).imePadding().verticalScroll(scroll, scrolls).padding(start = 10.dp, end = 10.dp, top = if (headed) 2.dp else 10.dp, bottom = LocalBottomSpace.current),
            Arrangement.spacedBy(9.dp),
        ) {
            column.tasks.take(draws).forEach { card(it) }
            if (column.tasks.size > draws) TextAction("Show ${min(FIRST, column.tasks.size - draws)} more", { most += FIRST }, Modifier.align(Alignment.CenterHorizontally))
            if (adds != null) AddCard(adds, column.state, column.tasks.size) else if (column.tasks.isEmpty()) {
                Text("Nothing here", Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 22.dp), colors.quiet, textAlign = TextAlign.Center, style = type(13f))
            }
        }
    }
}

/** The ground of a column, lit while a card from another one is over it. */
@Composable
private fun Modifier.lane(over: Boolean): Modifier {
    val colors = LoomisTheme.colors
    val lit by animateFloatAsState(if (over) 1f else 0f, moving.fastEffectsSpec())
    val (ground, fill, ring) = Triple(if (colors.dark) LANE_DARK else colors.soft, colors.info.fill, colors.accent)
    return clip(Corners.Column).drawBehind {
        drawRect(ground)
        drawRect(fill, alpha = lit)
        if (lit > 0f) drawRoundRect(ring, Offset(1.dp.toPx(), 1.dp.toPx()), Size(size.width - 2.dp.toPx(), size.height - 2.dp.toPx()), CornerRadius(19.dp.toPx()), Stroke(2.dp.toPx()), lit)
    }
}

private val LANE_DARK = Color(0xFF101013)

/** A column that takes little room: its name goes down. */
@Composable
private fun FoldedColumn(column: Column, over: Boolean, modifier: Modifier, onOpen: () -> Unit) {
    val colors = LoomisTheme.colors
    Column(
        modifier.width(NARROW).fillMaxHeight().press(onOpen, Corners.Column, label = "Open ${column.state.name}").lane(over).padding(vertical = 15.dp)
            .semantics(mergeDescendants = true) { contentDescription = "${column.state.name}, ${count(column.tasks.size, "task")}" },
        Arrangement.spacedBy(11.dp),
        Alignment.CenterHorizontally,
    ) {
        StatusMark(column.state, size = 17.dp)
        Text("${column.tasks.size}", color = colors.quiet, fontFamily = mono, style = type(12f))
        Text(
            column.state.name,
            Modifier.layout { words, limits ->
                // Measured along the column and laid down in it.
                val said = words.measure(Constraints(maxWidth = limits.maxHeight))
                layout(said.height, said.width) { said.placeWithLayer((said.height - said.width) / 2, (said.width - said.height) / 2) { rotationZ = 90f } }
            },
            colors.text2,
            style = type(13.5f, Medium),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** Writes tasks down where they belong: each goes to the end of this column, and the field is ready for the next. */
@Composable
private fun AddCard(project: String, state: State, above: Int) {
    val colors = LoomisTheme.colors
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var open by rememberSaveable { mutableStateOf(false) }
    var title by rememberSaveable { mutableStateOf("") }
    if (!open) {
        val edge = colors.edge
        Row(
            Modifier.fillMaxWidth().press({ open = true }, Corners.Control, label = "Add a task to ${state.name}").drawBehind {
                drawRoundRect(edge, cornerRadius = CornerRadius(14.dp.toPx()), style = Stroke(1.5.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 4.dp.toPx()))))
            }.heightIn(min = 46.dp),
            Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
            Alignment.CenterVertically,
        ) {
            Icon(Icons.Plus, null, Modifier.size(17.dp), tint = colors.quiet)
            Text("Add task", color = colors.quiet, style = type(15f, Medium))
        }
        return
    }
    fun add() {
        val said = title.trim()
        if (said.isEmpty()) return run { open = false }
        sending.send(Call.CreateTask(project, said, state = state.id), "Added to ${state.name}") {
            haptics.confirm()
            title = ""
        }
    }
    val whole = remember { BringIntoViewRequester() }
    val keyboard = WindowInsets.ime
    val density = LocalDensity.current
    val under by rememberUpdatedState(with(density) { LocalBottomSpace.current.toPx() })
    var size by remember { mutableStateOf(IntSize.Zero) }
    LaunchedEffect(Unit) { focus.requestFocus() }
    LaunchedEffect(above) {
        // The keyboard rises over some frames, and each task written down pushes the card further: it stays in sight, with its buttons.
        withFrameMillis { }
        // Without a keyboard on the screen it is the timer and the tabs that it must not hide behind.
        snapshotFlow { keyboard.getBottom(density) }.collectLatest { up -> whole.bringIntoView(Rect(Offset.Zero, Size(size.width.toFloat(), size.height + if (up > 0) 0f else under))) }
    }
    Column(Modifier.bringIntoViewRequester(whole).onSizeChanged { size = it }.fillMaxWidth().clip(round(16)).background(colors.card).border(1.5.dp, colors.accent, round(16)).padding(start = 13.dp, end = 8.dp, top = 12.dp, bottom = 6.dp)) {
        Plain(title, { title = it }, "What has to be done?", type(15f, Medium), Modifier.focusRequester(focus), onDone = ::add, name = "Title of the new task")
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp, Alignment.End), Alignment.CenterVertically) {
            TextAction("Close", { title = ""; open = false }, color = colors.quiet)
            SmallButton("Add", ::add)
        }
    }
}

/** Every status a task can go to, for those who do not drag. */
@Composable
private fun MoveSheet(task: Task, at: Int, desk: Bench, onClosed: () -> Unit) {
    val rules = desk.lanes.value
    val haptics = LocalHaptics.current
    val next = rules.next(task, at)
    val ways = rules.columns.indices.mapNotNull { i -> rules.status(task, i)?.let { i to it } }
    Picker(
        "Move ${task.key} to",
        ways.map { (i, state) -> Option(i, state.name, "Next".takeIf { state.id == next?.id }) { Box(Modifier.width(28.dp), Alignment.Center) { StatusMark(state) } } },
        setOf(at),
        { to ->
            if (to != at) {
                haptics.confirm()
                desk.moveTo(task, rules.columns[to].state)
            }
        },
        onClosed,
    )
}

/**
 * A task on a board: what it is, how much it presses and when it is due, how far its steps are, and who
 * has it. Urgent ones stand on a tint. [onMove] opens the statuses it can go to.
 */
@Composable
internal fun TaskCard(task: Task, today: Int, timer: Timer?, modifier: Modifier, onOpen: () -> Unit, onMove: (() -> Unit)?) {
    val colors = LoomisTheme.colors
    val done = task.state.category == StatusCategory.Done
    val edge = if (!done && task.priority == Priority.Urgent) colors.urgent.mark.copy(alpha = 0.35f) else colors.line
    val steps = task.subtasks
    // With nothing to say under the title, the arrow stands beside it.
    val bare = !done && task.due == null && steps.total == 0 && task.estimate == null && task.assignee == null
    Column(
        modifier.fillMaxWidth().clip(round(16)).background(colors.card).urgency(task, done).border(1.dp, edge, round(16)).tap(onOpen, round(16), label = "Open")
            .semantics { if (onMove != null) customActions = listOf(CustomAccessibilityAction("Move to another status") { onMove(); true }) }.padding(start = 13.dp, end = 13.dp, top = 11.dp, bottom = 10.dp),
        Arrangement.spacedBy(7.dp),
    ) {
        Row(Modifier.heightIn(min = 20.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Text(task.key, Modifier.weight(1f), colors.quiet, fontFamily = mono, style = type(12f), maxLines = 1)
            if (task.timing) Running(timer?.takeIf { it.task == task.id })
            if (!done && task.priority != Priority.None) PriorityTag(task.priority)
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                task.title,
                Modifier.weight(1f),
                if (done) colors.quiet else colors.text,
                style = type(15f, Medium, -0.005f, 1.33f),
                textDecoration = if (done) TextDecoration.LineThrough else null,
                maxLines = 4,
                overflow = TextOverflow.Ellipsis,
            )
            if (bare && onMove != null) MoveArrow(task, onMove)
        }
        if (task.labels.isNotEmpty()) Labels(task.labels)
        if (!bare) Row(Modifier.heightIn(min = 30.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Row(Modifier.weight(1f), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                if (done || task.due != null) DueMark(task, today, done)
                if (steps.total > 0) Small(Icons.Steps, "${steps.done}/${steps.total}", "${steps.done} of ${count(steps.total, "step")} done")
                task.estimate?.let { Small(Icons.Estimate, "$it", count(it, "point")) }
            }
            if (onMove != null) MoveArrow(task, onMove)
            if (task.assignee != null) Avatar(task.assignee, Modifier.semantics { contentDescription = task.assignee.name }, 25.dp, signed = false)
        }
        if (steps.total > 0) Meter(steps.done.toFloat() / steps.total, if (steps.done == steps.total) colors.ok.mark else colors.ownBubble, Modifier.fillMaxWidth().height(4.dp))
    }
}

@Composable
private fun MoveArrow(task: Task, onMove: () -> Unit) = Box(Modifier.press(onMove, Corners.Small).semantics { contentDescription = "Move ${task.title}" }.size(40.dp, 30.dp), Alignment.Center) {
    Icon(Icons.Move, null, Modifier.size(17.dp), tint = LoomisTheme.colors.quiet)
}

/** A sign and a figure, as small as they can be read. */
@Composable
internal fun Small(icon: ImageVector, text: String, said: String, tint: Color = LoomisTheme.colors.quiet) =
    Row(Modifier.clearAndSetSemantics { contentDescription = said }, Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        Icon(icon, null, Modifier.size(13.dp), tint = tint)
        Text(text, color = tint, style = type(12.5f, Medium, figures = true), maxLines = 1)
    }

/** The timer of a task, going on. */
@Composable
internal fun Running(timer: Timer?) {
    val ok = LoomisTheme.colors.ok
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
        Icon(Icons.Timer, null, Modifier.size(14.dp).pulses(), tint = ok.text)
        if (timer == null) Text("Timer on", color = ok.text, style = type(12f, Medium)) else ClockText(elapsedSeconds(timer.startedMs), type(12f, Medium, figures = true).copy(fontFamily = mono), color = ok.text)
    }
}

/** As many labels as a line has room for, and how many more there are. */
@Composable
private fun Labels(labels: List<Label>) {
    val colors = LoomisTheme.colors
    Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
        labels.take(LABELS).forEach { label ->
            Row(Modifier.weight(1f, fill = false).background(colors.neutral.fill, round(7)).padding(horizontal = 7.dp, vertical = 2.dp), Arrangement.spacedBy(5.dp), Alignment.CenterVertically) {
                Dot(colors.chosen(label.color), size = 7.dp)
                Text(label.name, color = colors.text2, style = type(12f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (labels.size > LABELS) Quiet("+${labels.size - LABELS}", size = 12f)
    }
}

private const val LABELS = 2
