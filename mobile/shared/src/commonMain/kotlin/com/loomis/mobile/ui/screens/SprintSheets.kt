package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.Sprint
import com.loomis.mobile.ui.model.SprintTo
import com.loomis.mobile.ui.model.SprintsData
import com.loomis.mobile.ui.model.WaitingOrder
import com.loomis.mobile.ui.model.Work
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.DayTile
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.firstDay
import com.loomis.mobile.ui.parts.longDay
import com.loomis.mobile.ui.parts.planDay
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.soft
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type

/** What is open over the sprints of a project. */
internal sealed interface SprintOver {
    data class Menu(val id: String) : SprintOver
    data class Start(val id: String) : SprintOver
    data class Edit(val id: String) : SprintOver
    data class Complete(val id: String) : SprintOver
    data class Remove(val id: String) : SprintOver

    /** What a sprint came to, once it is complete. */
    data class Finished(val name: String, val work: Work, val place: String, val usual: Int?, val said: String, val undo: Boolean) : SprintOver

    data object Order : SprintOver
}

@Composable
internal fun SprintSheets(data: SprintsData, sheets: Sheets<SprintOver>, order: WaitingOrder, onOrder: (WaitingOrder) -> Unit, onPlan: () -> Unit) {
    val actions = LocalActions.current
    @Composable
    fun of(id: String, sheet: @Composable (Sprint) -> Unit) {
        val sprint = data.open.find { it.id == id }
        if (sprint == null) LaunchedEffect(Unit) { sheets.closed() } else sheet(sprint)
    }
    when (val over = sheets.open) {
        null -> Unit
        is SprintOver.Menu -> of(over.id) { SprintMenu(it, data, sheets) }
        is SprintOver.Start -> of(over.id) { StartSheet(it, data, sheets::closed) }
        is SprintOver.Edit -> of(over.id) { EditSheet(it, data.today, sheets::closed) }
        is SprintOver.Complete -> {
            // It is no longer among the open ones by the time the sheet has closed.
            val sprint = remember { data.open.find { it.id == over.id } }
            if (sprint == null) LaunchedEffect(Unit) { sheets.closed() } else CompleteSheet(sprint, data, sheets)
        }
        is SprintOver.Remove -> of(over.id) { RemoveSprint(it, sheets::closed) }
        is SprintOver.Finished -> FinishedSheet(over, onPlan) {
            sheets.closed()
            // Only now: under the sheet nobody could reach its way back.
            actions.say(over.said, over.undo)
        }
        SprintOver.Order -> Picker("Backlog order", WaitingOrder.entries.map { Option(it, it.title) {} }, setOf(order), onOrder, sheets::closed)
    }
}

@Composable
private fun SprintMenu(sprint: Sprint, data: SprintsData, sheets: Sheets<SprintOver>) = Sheet(sprint.name, sheets::closed) { close ->
    val open = { over: SprintOver -> { sheets.show(over); close() } }
    SheetRows {
        if (sprint.running) {
            SheetRow("Complete sprint", onClick = open(SprintOver.Complete(sprint.id)))
        } else if (data.open.none { it.running }) {
            SheetRow("Start sprint", onClick = open(SprintOver.Start(sprint.id)))
        } else {
            SheetRow("Start sprint", "A sprint is running. Complete it before the next one starts.", color = LoomisTheme.colors.quiet, onClick = null)
        }
        SheetRow("Edit sprint", "Its name, goal and days", onClick = open(SprintOver.Edit(sprint.id)))
        SheetRow("Remove sprint", color = LoomisTheme.colors.bad.text, onClick = open(SprintOver.Remove(sprint.id)))
    }
}

@Composable
private fun RemoveSprint(sprint: Sprint, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    Confirm("Remove ${sprint.name}?", "Its tasks go back to the backlog.", "Remove sprint", {
        haptics.reject()
        actions.send(Call.RemoveSprint(sprint.id), "Removed ${sprint.name}")
    }, onClosed)
}

/** What is written about a sprint, and against what it was when the sheet opened. */
private class SprintWords(val name: String, val goal: String, val starts: Int, val ends: Int)

@Composable
private fun StartSheet(sprint: Sprint, data: SprintsData, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val planned = count(sprint.work.tasks, "task") + if (sprint.work.points && sprint.work.all > 0) ", ${sprint.work.amount(sprint.work.all)} planned" else " planned"
    val usual = data.usual?.let { count(it, "point") }
    val load = when {
        usual == null -> "Your usual speed shows once a sprint is complete."
        sprint.over != null -> "That is ${sprint.over} more than the $usual the team usually finishes."
        else -> "The team usually finishes $usual."
    }
    val today = data.today
    SprintForm("Start ${sprint.name}", "Start sprint", sprint, today, today, today + sprint.ends - sprint.starts, onClosed, { Call.StartSprint(sprint.id, it.name, it.goal, it.ends) }, {
        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text("It runs from today, ${longDay(today)}.", style = type(15.5f, Medium))
            Quiet("$planned. $load", size = 14.5f, color = if (sprint.over != null) LoomisTheme.colors.warn.text else LoomisTheme.colors.quiet)
        }
    }) { words, undo -> actions.say("${words.name.ifEmpty { sprint.numbered }} started today", undo) }
}

@Composable
private fun EditSheet(sprint: Sprint, today: Int, onClosed: () -> Unit) {
    val actions = LocalActions.current
    SprintForm("Edit sprint", "Save", sprint, today, null, sprint.ends, onClosed, { Call.EditSprint(sprint.id, it.name, it.goal, it.starts, it.ends) }) { _, undo -> actions.say("Saved", undo) }
}

/** The name, the goal and the days of a sprint; its first day only when that is not [from] already. */
@Composable
private fun SprintForm(
    title: String,
    verb: String,
    sprint: Sprint,
    today: Int,
    from: Int?,
    to: Int,
    onClosed: () -> Unit,
    call: (SprintWords) -> Call,
    about: (@Composable () -> Unit)? = null,
    onSaved: (SprintWords, Boolean) -> Unit,
) {
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    var name by rememberSaveable { mutableStateOf(if (sprint.named) sprint.name else "") }
    var goal by rememberSaveable { mutableStateOf(sprint.goal) }
    var starts by rememberSaveable { mutableIntStateOf(from ?: sprint.starts) }
    var ends by rememberSaveable { mutableIntStateOf(to) }
    var saved by remember { mutableStateOf(false) }
    var dating by rememberSaveable { mutableStateOf<Boolean?>(null) }
    val was = remember { listOf(name, goal, starts, ends) }
    Written({ !saved && listOf(name, goal, starts, ends) != was }, onClosed) { closed ->
        Sheet(title, closed) { close ->
            fun save() {
                val words = SprintWords(name.trim(), goal.trim(), starts, ends)
                sending.send(call(words)) {
                    haptics.confirm()
                    saved = true
                    close()
                    onSaved(words, it.undo)
                }
            }
            Form({ MainButton(verb, ::save, enabled = !sending.busy) }) {
                about?.invoke()
                Plain(name, { name = it }, "${sprint.numbered}, or a name of its own", type(20f, Medium, -0.02f), Modifier.padding(vertical = 4.dp))
                Plain(goal, { goal = it }, "What should be true when it ends?", type(16f), Modifier.soft())
                if (from == null) DayTile("First day", firstDay(starts, today)) { dating = true }
                DayTile("Last day", planDay(ends, today)) { dating = false }
            }
        }
        when (dating) {
            null -> Unit
            // It stays as long as it was.
            true -> DaySheet("When does it start?", starts, today, { day -> if (day != null) { ends += day - starts; starts = day } }, { dating = null }, needed = true)
            false -> DaySheet("When does it end?", ends, today, { day -> if (day != null) ends = day }, { dating = null }, needed = true)
        }
    }
}

/** A place for what is not done, and what to call it. */
private class Heir(val to: SprintTo, val text: String, val detail: String, val said: String)

private fun places(sprint: Sprint, data: SprintsData): List<Heir> {
    val usual = data.usual
    val coming = data.open.filter { it.id != sprint.id }.map { next ->
        val all = next.work.all + if (next.work.points && sprint.work.points) sprint.work.all - sprint.work.done else 0
        val fit = when {
            usual == null || !next.work.points -> ""
            all > usual -> ", ${all - usual} over the usual pace"
            else -> ", within the usual pace"
        }
        Heir(SprintTo.Into(next.id), next.name, "Starts ${shortDay(next.starts, data.today)} with ${next.work.amount(all)}$fit", next.name)
    }
    return coming + Heir(SprintTo.New, "A new sprint", "Two weeks, after the last sprint that is planned", "a new sprint") +
        Heir(SprintTo.Backlog, "Backlog", "Decide later which sprint they join", "the backlog")
}

/** Where the unfinished tasks of a sprint go as it is completed. */
@Composable
private fun CompleteSheet(sprint: Sprint, data: SprintsData, sheets: Sheets<SprintOver>) {
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val work = sprint.work
    val places = remember { places(sprint, data) }
    var at by remember { mutableStateOf(places.first().takeIf { it.to is SprintTo.Into } ?: places.last()) }
    val done = "${work.amount(work.done)} ${if (work.done == 1) "is" else "are"} done"
    val points = if (work.points) " (${work.amount(work.all - work.done)})" else ""
    val text = when (work.unfinished) {
        0 -> "$done and nothing is still open."
        1 -> "$done and 1 task$points is still open. Where should it go?"
        else -> "$done and ${work.unfinished} tasks$points are still open. Where should they go?"
    }
    Sheet("Complete ${sprint.name}", sheets::closed) { close ->
        Form({
            MainButton("Complete sprint", {
                sending.send(Call.CompleteSprint(sprint.id, if (work.unfinished == 0) SprintTo.Backlog else at.to)) {
                    haptics.confirm()
                    val moved = if (work.unfinished == 0) "" else ". ${count(work.unfinished, "task")} moved to ${at.said}"
                    sheets.show(SprintOver.Finished(sprint.name, work, at.said, data.usual, "${sprint.name} completed$moved", it.undo))
                    close()
                }
            }, enabled = !sending.busy)
        }) {
            Text(text, color = LoomisTheme.colors.text2, style = type(15.5f, line = 1.5f))
            if (work.unfinished > 0) {
                Column {
                    places.forEach { place ->
                        SheetRow(place.text, place.detail, chosen = place.to == at.to) {
                            haptics.tick()
                            at = place
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun FinishedSheet(over: SprintOver.Finished, onPlan: () -> Unit, onClosed: () -> Unit) = Sheet("${over.name} is complete", onClosed) { close ->
    val work = over.work
    val speed = over.usual?.takeIf { work.points }?.let { usual ->
        when {
            work.done == usual -> "The same as usual"
            work.done > usual -> "${count(work.done - usual, "point")} more than usual"
            else -> "${count(usual - work.done, "point")} fewer than usual"
        }
    }
    Form({
        Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            MainButton("Plan the next sprint", { onPlan(); close() })
            WideButton("Done", close)
        }
    }) {
        Column {
            val tasks = "${work.tasks - work.unfinished} of ${count(work.tasks, "task")}"
            SheetRow("Finished", if (work.points) "${work.done} of ${work.amount(work.all)}, $tasks" else tasks, onClick = null)
            if (work.unfinished > 0) SheetRow("Moved", "${count(work.unfinished, "task")} to ${over.place}", onClick = null)
            if (speed != null) SheetRow("Speed", speed, onClick = null)
        }
    }
}
