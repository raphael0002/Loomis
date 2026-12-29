package com.loomis.mobile.ui.screens

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Entry
import com.loomis.mobile.ui.model.TimeData
import com.loomis.mobile.ui.model.TimeWeek
import com.loomis.mobile.ui.model.WeekApproval
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.DayTile
import com.loomis.mobile.ui.parts.Figure
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.OneLine
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.hm
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.longDay
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.pastDay
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.spokenDuration
import com.loomis.mobile.ui.parts.stands
import com.loomis.mobile.ui.parts.target
import com.loomis.mobile.ui.parts.weekSpan
import com.loomis.mobile.ui.parts.weekdayName
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlin.math.max
import kotlin.math.min

/** The week in days, what went into the one that is chosen, and the week as a whole sent for approval. */
@Composable
internal fun TimeScreen(place: Place) {
    Watch(Screen.Time)
    val go = LocalGo.current
    val actions = LocalActions.current
    val data by actions.loomis.time.collectAsStateWithLifecycle()
    val sheets = remember { Sheets<TimeOver>() }
    val time = data
    LaunchedEffect(place.day, time?.weeks) {
        val asked = place.day ?: return@LaunchedEffect
        if (time == null || time.weeks.any { asked in it.monday..it.monday + 6 }) return@LaunchedEffect
        place.day = null
        actions.say("That week is too old to show here")
    }
    val day = place.day ?: time?.today ?: 0
    val week = time?.weeks?.let { weeks -> weeks.find { day in it.monday..it.monday + 6 } ?: weeks.firstOrNull() }
    TabPage("Time", loaded = time != null && LocalSession.current.loaded, fresh = week?.monday ?: 0) {
        if (time == null || week == null) return@TabPage
        if (!time.canTrack && week.total == 0) {
            item("none") { Message(Icons.Clock, "No time to show", "Your role does not track time here.") }
            return@TabPage
        }
        val shown = week.days.find { it.day == day }
        item("week") {
            Column(Modifier.arrives()) {
                Total(week, time) { if (time.weeks.size > 1) sheets.show(TimeOver.Weeks) }
                Days(week, day) { place.day = it }
            }
        }
        item("day") {
            Row(Modifier.arrives().padding(start = 20.dp, end = 20.dp, top = 24.dp, bottom = 6.dp)) {
                Heading(if (day == time.today) "Today" else longDay(day), Modifier.weight(1f).alignByBaseline())
                Text(hm(shown?.minutes ?: 0), Modifier.alignByBaseline(), style = type(15f, Medium, figures = true))
            }
        }
        val entries = shown?.entries.orEmpty()
        items(entries, key = { it.id }) { entry ->
            EntryRow(entry, moves(), { go.task(entry.task) }, if (entry.locked) null else ({ sheets.show(TimeOver.Change(entry, shown?.day ?: day)) }))
        }
        if (entries.isEmpty()) item("empty") { Quiet("Nothing logged. Use the plus button to add time.", Modifier.padding(horizontal = 20.dp, vertical = 14.dp), 14.5f) }
        if (entries.any { !it.locked }) item("hint") { Quiet("Hold an entry to change its time or day, or to remove it.", Modifier.arrives().padding(start = 20.dp, end = 20.dp, top = 10.dp), 13f) }
        item("send") { Approval(week, Modifier.arrives().padding(start = 20.dp, end = 20.dp, top = 18.dp)) }
    }
    key(sheets.open) {
        when (val sheet = sheets.open) {
            null -> Unit
            TimeOver.Weeks -> if (time != null) {
                Picker(
                    "Which week?",
                    time.weeks.map { Option(it.monday, weekSpan(it.monday, time.today), listOfNotNull(hm(it.total), it.approval.said).joinToString(", ")) {} },
                    setOfNotNull(week?.monday),
                    { monday -> place.day = if (time.today in monday..monday + 6) null else monday },
                    sheets::closed,
                )
            }
            is TimeOver.Change -> EntrySheet(sheet.entry, sheet.day, sheets::closed)
        }
    }
}

private sealed interface TimeOver {
    data object Weeks : TimeOver
    data class Change(val entry: Entry, val day: Int) : TimeOver
}

private val WeekApproval.said: String?
    get() = when (this) {
        WeekApproval.Open -> null
        WeekApproval.Sent -> "Sent for approval"
        WeekApproval.Approved -> "Approved"
        WeekApproval.Returned -> "Sent back"
    }

@Composable
private fun Total(week: TimeWeek, time: TimeData, onWeeks: () -> Unit) {
    val current = time.today in week.monday..week.monday + 6
    FlowRow(Modifier.fillMaxWidth().padding(horizontal = 20.dp), Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.Bottom) {
        Figure(hm(week.total), Modifier.alignByBaseline())
        Quiet("of ${target(week.target)} " + if (current) "this week" else "that week", Modifier.weight(1f).alignByBaseline())
        Row(
            Modifier.alignByBaseline().press(onWeeks, CircleShape, enabled = time.weeks.size > 1, label = "Choose a week"),
            Arrangement.spacedBy(4.dp),
            Alignment.CenterVertically,
        ) {
            Quiet(weekSpan(week.monday, time.today))
            if (time.weeks.size > 1) Icon(Icons.Down, null, Modifier.size(14.dp), tint = LoomisTheme.colors.quiet)
        }
    }
}

/** Seven columns, each as high as its day was long, in the colours of what it went into. */
@Composable
private fun Days(week: TimeWeek, chosen: Int, onChoose: (Int) -> Unit) {
    val colors = LoomisTheme.colors
    val haptics = LocalHaptics.current
    val most = max(week.target / 5f * 1.125f, 60f)
    Row(Modifier.fillMaxWidth().height(193.dp).padding(start = 20.dp, end = 20.dp, top = 13.dp).selectableGroup(), Arrangement.spacedBy(6.dp)) {
        week.days.forEachIndexed { i, day ->
            val on = day.day == chosen
            val fill by animateColorAsState(if (on) colors.track else colors.soft, tween(150))
            val strong by animateFloatAsState(if (on) 1f else 0.45f, tween(150))
            Column(
                Modifier.weight(1f).fillMaxHeight().press(
                    {
                        if (!on) haptics.tick()
                        onChoose(day.day)
                    },
                    Corners.Small,
                    role = Role.Tab,
                ).semantics {
                    selected = on
                    contentDescription = "${longDay(day.day)}, ${spokenDuration(day.minutes)}"
                },
                Arrangement.spacedBy(7.dp),
                Alignment.CenterHorizontally,
            ) {
                Box(Modifier.fillMaxWidth().weight(1f).clip(Corners.Small).background(fill), Alignment.BottomCenter) {
                    Column(
                        Modifier.fillMaxWidth().fillMaxHeight((day.minutes / most).coerceIn(0f, 1f)).stands(i * 40).graphicsLayer { alpha = strong },
                        Arrangement.spacedBy(2.dp),
                    ) {
                        day.split.asReversed().forEach { Box(Modifier.fillMaxWidth().weight(it.minutes.coerceAtLeast(1).toFloat()).background(colors.chosen(it.project.color))) }
                    }
                }
                Text(
                    weekdayName(day.day).take(1),
                    Modifier.clearAndSetSemantics { },
                    if (on) colors.text else colors.quiet,
                    style = type(13f, if (on) Strong else FontWeight.Normal),
                )
            }
        }
    }
}

@Composable
private fun EntryRow(entry: Entry, modifier: Modifier, onClick: () -> Unit, onHold: (() -> Unit)?) {
    val about = listOfNotNull(entry.project.name, entry.note.ifBlank { null }, if (entry.billable) null else "not billable").joinToString(", ")
    LinkRow(entry.title, about, onClick, modifier, gap = 13.dp, holdLabel = "Change", onHold = onHold, end = { Text(hm(entry.minutes), style = type(15f, figures = true)) }) {
        Box(Modifier.size(5.dp, 36.dp).background(LoomisTheme.colors.chosen(entry.project.color), round(3)))
    }
}

/** Where the week stands with whoever approves it. */
@Composable
private fun Approval(week: TimeWeek, modifier: Modifier) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    var asking by rememberSaveable { mutableStateOf(false) }
    val submit = {
        haptics.confirm()
        actions.send(Call.SubmitWeek(week.monday), "Week sent for approval")
    }
    Column(modifier, Arrangement.spacedBy(12.dp)) {
        when (week.approval) {
            WeekApproval.Open -> if (week.canSubmit) WideButton("Submit this week", submit)
            WeekApproval.Sent -> WideButton("Sent for approval. Take it back", { asking = true }, outline = true)
            WeekApproval.Approved -> Row(
                Modifier.fillMaxWidth().background(colors.ok.fill, Corners.Control).heightIn(min = 52.dp).padding(horizontal = 16.dp),
                Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally),
                Alignment.CenterVertically,
            ) {
                Icon(Icons.Check, null, Modifier.size(18.dp), tint = colors.ok.text)
                Text("This week is approved", color = colors.ok.text, style = type(15.5f, Medium))
            }
            WeekApproval.Returned -> {
                Column(Modifier.fillMaxWidth().background(colors.warn.fill, Corners.Card).padding(horizontal = 16.dp, vertical = 14.dp), Arrangement.spacedBy(2.dp)) {
                    Text("This week was sent back", style = type(15f, Strong))
                    Text(week.note.ifBlank { "Check the hours and send it again." }, color = colors.text2, style = type(13.5f))
                }
                if (week.canSubmit) WideButton("Submit it again", submit)
            }
        }
    }
    if (!asking) return
    Confirm(
        "Take this week back?",
        "It no longer waits for approval, and you can change its time again. Send it once more when it is ready.",
        "Take it back",
        { actions.send(Call.WithdrawWeek(week.monday), "Taken back. You can edit it again") },
        { asking = false },
    )
}

/** Changes or removes time that was written down. */
@Composable
private fun EntrySheet(entry: Entry, on: Int, onClosed: () -> Unit) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val today = LocalHere.current.today
    var minutes by rememberSaveable { mutableIntStateOf(entry.minutes) }
    var day by rememberSaveable { mutableIntStateOf(on) }
    val note = rememberTextFieldState(entry.note)
    var dating by rememberSaveable { mutableStateOf(false) }
    var saved by remember { mutableStateOf(false) }
    val changed = { minutes != entry.minutes || day != on || note.text.trim().toString() != entry.note }
    var asking by rememberSaveable { mutableStateOf(false) }
    if (asking) {
        return Confirm(
            "Remove this time?",
            "${hm(entry.minutes)} on “${entry.title}” will no longer count.",
            "Remove",
            { actions.send(Call.DeleteEntry(entry.id), "Time removed") },
            onClosed,
        )
    }
    var leaving by remember { mutableStateOf(false) }
    Written({ !saved && changed() }, { onClosed(); if (leaving) go.task(entry.task) }) { closed ->
        // Back from the question with a no: it is not left any more.
        LaunchedEffect(Unit) { leaving = false }
        Sheet(entry.title, closed) { close ->
            Form({
                MainButton("Save", {
                    haptics.confirm()
                    actions.send(Call.EditEntry(entry.id, minutes, note.text.trim().toString(), day), if (day == on) "Saved" else "Moved to ${pastDay(day, today).inside}") {
                        saved = true
                        close()
                    }
                }, enabled = changed())
            }) {
                Stepper(minutes) { minutes = it }
                DayTile("Day", pastDay(day, today)) { dating = true }
                SoftField(note, "Add a note", Modifier.fillMaxWidth())
                Column(Modifier.layoutOut(12.dp)) {
                    SheetRow("Open the task", entry.key) { leaving = true; close() }
                    SheetRow("Remove this time", color = LoomisTheme.colors.bad.text) { asking = true }
                }
            }
        }
        if (dating) DaySheet("Which day?", day, today, { it?.let { picked -> day = picked } }, { dating = false }, past = true)
    }
}

/** A length of time, a quarter of an hour at a time. */
@Composable
internal fun Stepper(minutes: Int, onChange: (Int) -> Unit) {
    val haptics = LocalHaptics.current
    // Time that was logged may be shorter or longer than what the buttons reach; they never turn it the other way.
    val step = { to: Int ->
        haptics.tick()
        onChange(to)
    }
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        StepButton(Icons.Minus, "15 minutes less") { step(min(minutes, ((minutes - 1) / 15 * 15).coerceAtLeast(15))) }
        val still = LocalReducedMotion.current
        AnimatedContent(
            minutes,
            Modifier.weight(1f).padding(horizontal = 8.dp).clearAndSetSemantics {
                liveRegion = LiveRegionMode.Polite
                contentDescription = spokenDuration(minutes)
            },
            transitionSpec = {
                val way = if (still) 0 else if (targetState > initialState) 1 else -1
                slideInVertically(tween(200, easing = Glide)) { it / 3 * way } + fadeIn(tween(160)) togetherWith
                    slideOutVertically(tween(160)) { -it / 3 * way } + fadeOut(tween(90)) using null
            },
        ) { OneLine(hm(it), Modifier.fillMaxWidth(), type(46f, Strong, -0.045f, 1.4f, figures = true).copy(textAlign = TextAlign.Center)) }
        StepButton(Icons.Plus, "15 minutes more") { step(max(minutes, (minutes / 15 * 15 + 15).coerceAtMost(720))) }
    }
}

@Composable
private fun StepButton(icon: ImageVector, label: String, onClick: () -> Unit) = Box(
    Modifier.press(onClick, CircleShape).semantics { contentDescription = label }.size(60.dp).background(LoomisTheme.colors.track, CircleShape),
    Alignment.Center,
) { Icon(icon, null, Modifier.size(24.dp)) }
