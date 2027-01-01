package com.loomis.mobile.ui.parts

import androidx.compose.animation.animateContentSize
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDefaults
import androidx.compose.material3.DateRangePicker
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TimePicker
import androidx.compose.material3.TimePickerDefaults
import androidx.compose.material3.rememberBottomSheetState
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.material3.rememberDateRangePickerState
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.loomis.mobile.ui.model.Options
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.TaskKind
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Raised
import com.loomis.mobile.ui.theme.Scrim
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable

/** A bottom sheet. `close` slides it away before `onClosed` removes it. */
@Composable
fun Sheet(title: String?, onClosed: () -> Unit, content: @Composable ColumnScope.(close: () -> Unit) -> Unit) {
    val state = rememberBottomSheetState(SheetValue.Hidden, setOf(SheetValue.Hidden, SheetValue.Expanded))
    val scope = rememberCoroutineScope()
    val open = LocalActions.current.sheets
    val here = remember { OpenSheet() }
    DisposableEffect(open) {
        open += here
        onDispose { open -= here }
    }
    // Once it is on its way out nothing on it can be pressed, so a double tap acts once.
    var closing by remember { mutableStateOf(false) }
    var gone by remember { mutableStateOf(false) }
    val finish = {
        if (!gone) {
            gone = true
            onClosed()
        }
    }
    val close: () -> Unit = {
        if (!closing) {
            closing = true
            open -= here
            scope.launch { state.hide() }.invokeOnCompletion { finish() }
        }
    }
    val tall = with(LocalDensity.current) { (LocalWindowInfo.current.containerSize.height * 0.88f).toDp() }
    ModalBottomSheet(
        finish,
        Modifier.pointerInput(Unit) {
            awaitPointerEventScope {
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    if (closing) event.changes.forEach { it.consume() }
                }
            }
        },
        sheetState = state,
        shape = Corners.Sheet,
        sheetMaxWidth = 560.dp,
        containerColor = LoomisTheme.raised.ground,
        scrimColor = Scrim,
        contentWindowInsets = { WindowInsets() },
        dragHandle = {
            Box(Modifier.fillMaxWidth().height(24.dp), Alignment.Center) {
                Box(Modifier.size(38.dp, 5.dp).background(LoomisTheme.raised.edge, round(3)))
            }
        },
    ) {
        Raised {
            Column(Modifier.heightIn(max = tall).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))) {
                if (title != null) SheetHead(title, close)
                here.refusal?.let { Trouble(it, Modifier.padding(horizontal = 16.dp).padding(bottom = 12.dp)) }
                Column(Modifier.animateContentSize(moving.defaultSpatialSpec())) { content(close) }
            }
        }
    }
}

@Composable
private fun SheetHead(title: String, close: () -> Unit) = Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 8.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
    Text(title, Modifier.weight(1f).semantics { heading() }, style = type(20f, Strong, -0.02f, 1.25f))
    Box(Modifier.press(close, CircleShape).semantics { contentDescription = "Close" }.size(48.dp), Alignment.Center) {
        Box(Modifier.size(30.dp).background(LoomisTheme.colors.neutral.fill, CircleShape), Alignment.Center) { Icon(Icons.Close, null, Modifier.size(15.dp), tint = LoomisTheme.colors.text2) }
    }
}

/** What a sheet asks for, which scrolls, above the button that does it, which the keyboard never covers. */
@Composable
internal fun ColumnScope.Form(act: @Composable () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    Column(
        Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 18.dp),
        Arrangement.spacedBy(18.dp),
        content = content,
    )
    val card = LoomisTheme.colors.ground
    Box(
        Modifier.drawBehind {
            val tall = 18.dp.toPx()
            drawRect(Brush.verticalGradient(listOf(card.copy(alpha = 0f), card), -tall, 0f), Offset(0f, -tall), Size(size.width, tall))
        }.padding(start = 16.dp, end = 16.dp, bottom = 22.dp),
    ) { act() }
}

/** The rows of a sheet, which scroll once they are many. */
@Composable
internal fun SheetRows(content: @Composable ColumnScope.() -> Unit) =
    Column(Modifier.verticalScroll(rememberScrollState()).padding(start = 10.dp, end = 10.dp, bottom = 22.dp), content = content)

/** One row of a sheet: something to do, to pick, to turn on, or just to read when it has no [onClick]. */
@Composable
internal fun SheetRow(
    text: String,
    detail: String? = null,
    end: String? = null,
    chosen: Boolean? = null,
    turned: Boolean? = null,
    color: Color = LoomisTheme.colors.text,
    mark: (@Composable () -> Unit)? = null,
    leads: Boolean = LocalPanel.current && turned == null && chosen == null && color == LoomisTheme.colors.text,
    onClick: (() -> Unit)?,
) {
    val colors = LoomisTheme.colors
    val panel = LocalPanel.current
    val pressed = if (panel) RectangleShape else Corners.Control
    val acts = when {
        onClick == null -> Modifier.semantics(mergeDescendants = true) { }
        turned != null -> Modifier.tap(onClick, pressed, role = Role.Switch).semantics { toggleableState = ToggleableState(turned) }
        else -> Modifier.tap(onClick, pressed).semantics { selected = chosen == true }
    }
    Row(
        Modifier.fillMaxWidth().then(acts).parted(if (mark == null) 14.dp else WORDS).heightIn(min = 54.dp).padding(horizontal = if (panel) 14.dp else 10.dp, vertical = 7.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        mark?.invoke()
        // Beside a sentence the end takes no more than it needs.
        val said = !detail.isNullOrEmpty()
        Column(Modifier.weight(if (end != null && !said) 1.2f else 1f)) {
            Text(text, color = color, style = type(15f, Medium), maxLines = if (turned != null) 2 else 1, overflow = TextOverflow.Ellipsis)
            if (said) Text(detail.orEmpty(), color = colors.quiet, style = type(13f))
        }
        if (end != null) Text(end, if (said) Modifier.widthIn(max = 140.dp) else Modifier.weight(1f), colors.quiet, textAlign = TextAlign.End, maxLines = 2, overflow = TextOverflow.Ellipsis, style = type(14f, figures = true))
        if (turned != null) Knob(turned)
        if (chosen == true) Icon(Icons.Check, null, Modifier.size(20.dp), tint = colors.accent)
        if (leads && onClick != null) Icon(Icons.Next, null, Modifier.size(15.dp), tint = colors.faint)
    }
}

class Option<T>(val value: T, val text: String, val detail: String? = null, val mark: @Composable () -> Unit)

/** Pick one, or several with [several]. The search field shows once the list is long. [foot] stands under the options. */
@Composable
fun <T> Picker(
    title: String,
    options: List<Option<T>>,
    chosen: Set<T>,
    onPick: (T) -> Unit,
    onClosed: () -> Unit,
    several: Boolean = false,
    foot: (@Composable (close: () -> Unit) -> Unit)? = null,
) {
    val haptics = LocalHaptics.current
    val query = rememberTextFieldState()
    Sheet(title, onClosed) { close ->
        if (options.size > 8) SoftField(query, "Search", Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp), one = true)
        val words = query.text.trim().toString()
        val shown = options.filter { it.text.contains(words, ignoreCase = true) || it.detail?.contains(words, ignoreCase = true) == true }
        LazyColumn(
            Modifier.fillMaxWidth().weight(1f, fill = false),
            contentPadding = PaddingValues(start = 10.dp, end = 10.dp, bottom = if (several) 8.dp else 22.dp),
        ) {
            items(shown) { option ->
                SheetRow(option.text, option.detail, chosen = option.value in chosen, mark = option.mark) {
                    haptics.tick()
                    onPick(option.value)
                    if (!several) close()
                }
            }
            if (shown.isEmpty()) {
                item { Quiet(if (words.isEmpty()) "Nothing here yet." else "Nothing matches “$words”.", Modifier.padding(12.dp), 15f) }
            }
            if (foot != null) item { foot(close) }
        }
        if (several) MainButton("Done", close, Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp))
    }
}

@Composable
internal fun ProjectMark(project: ProjectRef) = Square(LoomisTheme.colors.chosen(project.color), size = 12.dp)

internal fun peopleOptions(people: List<Person>): List<Option<String?>> =
    people.map { Option<String?>(it.id, it.name) { Avatar(it, size = 36.dp) } } + Option(null, "Nobody") { Avatar(null, size = 36.dp) }

/** What a picker is open for. */
enum class Field { Status, Priority, Assignee, Labels, Points, Start, Due, Kind }

/** What a task has now, as the pickers show and change it. */
@Serializable
data class Draft(
    val state: String? = null,
    val priority: Priority = Priority.None,
    val assignee: String? = null,
    val labels: Set<String> = emptySet(),
    val due: Int? = null,
    val dueMinute: Int? = null,
    val start: Int? = null,
    val points: Int? = null,
    val kind: TaskKind = TaskKind.Task,
)

/** The pickers a task has, for a new task and for an existing one. */
@Composable
fun FieldPicker(field: Field, options: Options, today: Int, draft: Draft, onChange: (Draft) -> Unit, onNewLabel: () -> Unit, onClosed: () -> Unit) {
    when (field) {
        Field.Status -> Picker(
            "Status",
            options.states.map { Option(it.id, it.name) { StatusMark(it) } },
            setOfNotNull(draft.state),
            { onChange(draft.copy(state = it)) },
            onClosed,
        )
        Field.Priority -> Picker(
            "How urgent is it?",
            Priority.entries.map { Option(it, it.label) { PriorityBars(it) } },
            setOf(draft.priority),
            { onChange(draft.copy(priority = it)) },
            onClosed,
        )
        Field.Assignee -> Picker("Who is doing this?", peopleOptions(options.people), setOf(draft.assignee), { onChange(draft.copy(assignee = it)) }, onClosed)
        Field.Labels -> Picker(
            "Labels",
            options.labels.map { label -> Option(label.id, label.name) { Dot(LoomisTheme.colors.chosen(label.color)) } },
            draft.labels,
            { onChange(draft.copy(labels = if (it in draft.labels) draft.labels - it else draft.labels + it)) },
            onClosed,
            several = true,
            foot = {
                if (options.canLabel) SheetRow("New label", mark = { Icon(Icons.Plus, null, Modifier.size(20.dp)) }, onClick = onNewLabel)
            },
        )
        Field.Kind -> Picker("What kind of task is it?", TaskKind.entries.map { Option(it, it.name) {} }, setOf(draft.kind), { onChange(draft.copy(kind = it)) }, onClosed)
        Field.Points -> PointsSheet(draft.points, { onChange(draft.copy(points = it)) }, onClosed)
        Field.Start -> DaySheet("When does it start?", draft.start, today, { onChange(draft.copy(start = it)) }, onClosed)
        Field.Due -> DaySheet(
            "When is it due?",
            draft.due,
            today,
            { onChange(draft.copy(due = it, dueMinute = draft.dueMinute.takeIf { _ -> it != null })) },
            onClosed,
            time = DayTime(draft.dueMinute) { day, minute -> onChange(draft.copy(due = day, dueMinute = minute)) },
        )
    }
}

internal fun points(points: Int?): String = if (points == null) "No estimate" else count(points, "point")

/** How large a task is, in the steps people estimate with or any other number. */
@Composable
private fun PointsSheet(chosen: Int?, onPick: (Int?) -> Unit, onClosed: () -> Unit) {
    val haptics = LocalHaptics.current
    val focus = remember { FocusRequester() }
    var typing by rememberSaveable { mutableStateOf(false) }
    var typed by rememberSaveable { mutableStateOf(chosen?.toString().orEmpty()) }
    Sheet("How large is it?", onClosed) { close ->
        val pick = { points: Int? ->
            haptics.tick()
            onPick(points)
            close()
        }
        if (typing) {
            val number = typed.toIntOrNull()?.takeIf { it <= POINTS_MAX }
            LaunchedEffect(Unit) { focus.requestFocus() }
            Form({ MainButton("Set estimate", { pick(number) }, enabled = number != null) }) {
                Plain(
                    typed,
                    { typed = it.filter(Char::isDigit) },
                    "Points, up to $POINTS_MAX",
                    type(22f, Medium, -0.02f, figures = true),
                    Modifier.padding(vertical = 4.dp).focusRequester(focus),
                    KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                    onDone = { if (number != null) pick(number) },
                )
            }
        } else {
            SheetRows {
                (listOf(null) + UsualPoints).forEach { SheetRow(points(it), chosen = it == chosen) { pick(it) } }
                SheetRow("Another number", end = chosen?.takeIf { it !in UsualPoints }?.toString()) { typing = true }
            }
        }
    }
}

private val UsualPoints = listOf(1, 2, 3, 5, 8, 13)

/** More than this belongs in several tasks. */
private const val POINTS_MAX = 1000

/** The days people mean when they say when, with their names. */
internal fun likelyDays(today: Int): List<Pair<String, Int>> {
    val monday = today + 7 - weekday(today)
    val friday = today + (4 - weekday(today)).mod(7)
    val next = if (friday > today + 1 && weekday(today) < 4) "Friday" to friday else "Next Friday" to friday + if (friday > today + 1) 0 else 7
    return listOf("Today" to today, "Tomorrow" to today + 1, "Monday" to monday, next, "In two weeks" to today + 14)
        .distinctBy { it.second }.sortedBy { it.second }
}

/** A day in a form, which opens the calendar. */
@Composable
internal fun DayTile(name: String, day: String, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.fillMaxWidth().press(onClick, Corners.Control, label = "Change").card(Corners.Control).heightIn(min = 60.dp).padding(horizontal = 16.dp, vertical = 9.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        Icon(Icons.Calendar, null, Modifier.size(21.dp), tint = colors.text2)
        Column {
            Quiet(name, size = 12.5f)
            Text(day, style = type(15.5f, Medium, figures = true))
        }
    }
}

/** The time a day sheet asks for too, in minutes after midnight, and what takes it with its day. */
internal class DayTime(val chosen: Int?, val onPick: (day: Int, minute: Int?) -> Unit)

private enum class Asks { Likely, Date, Time }

/** The likely days first, then the calendar, and the clock where a time counts. */
@Composable
internal fun DaySheet(title: String, chosen: Int?, today: Int, onPick: (Int?) -> Unit, onClosed: () -> Unit, past: Boolean = false, needed: Boolean = false, time: DayTime? = null) {
    val haptics = LocalHaptics.current
    // Time is logged on days that were, so there the calendar is all there is.
    var asks by remember { mutableStateOf(if (past) Asks.Date else Asks.Likely) }
    Sheet(title, onClosed) { close ->
        val pick: (Int?) -> Unit = {
            haptics.tick()
            onPick(it)
            close()
        }
        if (asks == Asks.Time && time != null) {
            Clock(chosen, time, close)
        } else if (asks == Asks.Date) {
            val state = rememberDatePickerState((chosen ?: today) * DAY_MS, selectableDates = if (past) Until(today) else DatePickerDefaults.AllDates)
            Column(Modifier.verticalScroll(rememberScrollState())) {
                DatePicker(
                    state,
                    title = null,
                    headline = null,
                    showModeToggle = false,
                    colors = DatePickerDefaults.colors(
                        containerColor = Clear,
                        todayContentColor = LoomisTheme.colors.accent,
                        todayDateBorderColor = LoomisTheme.colors.accent,
                    ),
                )
                MainButton(
                    "Set date",
                    { pick(state.selectedDateMillis?.let { (it / DAY_MS).toInt() }) },
                    Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp),
                    enabled = state.selectedDateMillis != null,
                )
            }
        } else {
            SheetRows {
                likelyDays(today).forEach { (name, day) -> SheetRow(name, end = shortDay(day, today), chosen = day == chosen) { pick(day) } }
                SheetRow("Another date", end = chosen?.takeIf { day -> likelyDays(today).none { it.second == day } }?.let { shortDay(it, today) }) { asks = Asks.Date }
                if (time != null) SheetRow("Time", end = time.chosen?.let { clockTime(it, LocalHere.current.fullDay) } ?: "Any time") { asks = Asks.Time }
                if (!needed) SheetRow("No date", chosen = chosen == null) { pick(null) }
            }
        }
    }
}

/** Two days up to [today] on the calendar, for what was between them. With the first alone it is that day. */
@Composable
internal fun DaysSheet(title: String, from: Int?, to: Int?, today: Int, onPick: (from: Int, to: Int) -> Unit, onClosed: () -> Unit) {
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    val state = rememberDateRangePickerState(from?.let { it * DAY_MS }, to?.let { it * DAY_MS }, (to ?: today) * DAY_MS, selectableDates = Until(today))
    val first = state.selectedStartDateMillis?.let { (it / DAY_MS).toInt() }
    val last = state.selectedEndDateMillis?.let { (it / DAY_MS).toInt() } ?: first
    Sheet(title, onClosed) { close ->
        DateRangePicker(
            state,
            Modifier.weight(1f, fill = false).heightIn(max = 460.dp),
            title = null,
            headline = null,
            showModeToggle = false,
            colors = DatePickerDefaults.colors(
                containerColor = Clear,
                todayContentColor = colors.accent,
                todayDateBorderColor = colors.accent,
                dayInSelectionRangeContainerColor = colors.track,
                dayInSelectionRangeContentColor = colors.text,
            ),
        )
        MainButton(
            if (first == null || last == null) "Pick the first day" else "Show ${daysBetween(first, last, today)}",
            {
                if (first != null && last != null) {
                    haptics.tick()
                    onPick(first, last)
                    close()
                }
            },
            Modifier.padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 22.dp),
            enabled = first != null,
        )
    }
}

/** Sets the time on the [day] it has. Without one that is today, or tomorrow once the time has passed. */
@Composable
private fun Clock(day: Int?, time: DayTime, close: () -> Unit) {
    val haptics = LocalHaptics.current
    val here = LocalHere.current
    val colors = LoomisTheme.colors
    val start = time.chosen ?: END_OF_WORK
    val state = rememberTimePickerState(start / 60, start % 60, here.fullDay)
    val pick = { minute: Int? ->
        val now = (here.local(nowMs()).mod(DAY_MS) / 60_000).toInt()
        haptics.tick()
        time.onPick(day ?: if (minute != null && minute <= now) here.today + 1 else here.today, minute)
        close()
    }
    Column(
        Modifier.verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 22.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterHorizontally,
    ) {
        TimePicker(
            state,
            colors = TimePickerDefaults.colors(
                clockDialColor = colors.track,
                selectorColor = colors.accent,
                periodSelectorBorderColor = colors.track,
            ),
        )
        MainButton("Set time", { pick(state.hour * 60 + state.minute) })
        if (time.chosen != null) WideButton("Any time that day", { pick(null) })
    }
}

/** Where the clock starts: 5 in the afternoon. */
private const val END_OF_WORK = 17 * 60

private class Until(private val last: Int) : SelectableDates {
    override fun isSelectableDate(utcTimeMillis: Long) = utcTimeMillis / DAY_MS <= last
}

/** Asks once before something that cannot be taken back, or that [needs] a second thought. */
@Composable
internal fun Confirm(title: String, text: String, yes: String, onYes: () -> Unit, onClosed: () -> Unit, no: String = "Cancel", needs: Boolean = false) {
    Sheet(title, onClosed) { close ->
        Column(Modifier.verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(10.dp)) {
            Text(text, Modifier.padding(start = 2.dp, bottom = 8.dp), LoomisTheme.colors.text2, style = type(15.5f, line = 1.5f))
            if (needs) {
                MainButton(yes, { close(); onYes() })
                return@Column WideButton(no, close)
            }
            Harsh(yes, { close(); onYes() }, close, no)
        }
    }
}

/** The two ways out of a question about something that is hard to take back. */
@Composable
internal fun Harsh(yes: String, onYes: () -> Unit, onNo: () -> Unit, no: String = "Cancel", enabled: Boolean = true) = Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
    MainButton(no, onNo)
    RedButton(yes, enabled, onYes)
}

/** A wide button for what is hard to take back. */
@Composable
internal fun RedButton(text: String, enabled: Boolean = true, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    Box(
        Modifier.fillMaxWidth().press(onClick, round(16), enabled).alpha(if (enabled) 1f else 0.4f)
            .background(colors.bad.fill, round(16)).heightIn(min = 50.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        Alignment.Center,
    ) { Text(text, color = colors.bad.text, style = type(15.5f, Strong), textAlign = TextAlign.Center) }
}

/** A sheet to write on. Closed with something [unsaved], it asks before the words are lost, and comes back with them on a no. */
@Composable
internal fun Written(unsaved: () -> Boolean, onClosed: () -> Unit, sheet: @Composable (onClosed: () -> Unit) -> Unit) {
    var asking by rememberSaveable { mutableStateOf(false) }
    var sure by remember { mutableStateOf(false) }
    if (!asking) return sheet { if (unsaved()) asking = true else onClosed() }
    Confirm("Discard what you wrote?", "It was not saved, and it cannot be brought back.", "Discard", { sure = true }, { if (sure) onClosed() else asking = false }, no = "Keep writing")
}

/** The sheet a page has open. Another one asked for from within it waits until that has gone. */
@Stable
internal class Sheets<T : Any> {
    var open by mutableStateOf<T?>(null)
        private set
    private var next: T? = null

    fun show(sheet: T) = if (open == null) open = sheet else next = sheet

    fun closed() {
        open = next
        next = null
    }
}
