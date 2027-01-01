package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.TriageAction
import com.loomis.mobile.core.TriageCall
import com.loomis.mobile.ui.model.Repeat
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.Template
import com.loomis.mobile.ui.model.TriageData
import com.loomis.mobile.ui.model.Triaged
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Notice
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.Swipe
import com.loomis.mobile.ui.parts.Swiped
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.parts.planDay
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.SwipeGreen
import com.loomis.mobile.ui.theme.SwipeRed
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.builtins.serializer

/** How often a repeat makes a task. */
internal fun every(days: Int): String = when {
    days == 1 -> "Every day"
    days == 7 -> "Every week"
    days % 7 == 0 -> "Every ${days / 7} weeks"
    else -> "Every $days days"
}

internal fun Repeat.words(today: Int): String = if (name == null) "Makes nothing, its template was removed" else "${every(everyDays)}, next ${planDay(next, today)}"

/** Takes a task from triage into the project, or into the archive. */
internal fun Actions.triage(task: Task, action: TriageAction) = send(
    TriageCall.TriageTask(task.id, action),
    when (action) {
        TriageAction.Send -> "${task.key} waits on triage"
        TriageAction.Accept -> "${task.key} is in the project"
        TriageAction.Decline -> "${task.key} declined"
    },
    task.id,
)

/** What one page shows of a project's triage and templates. */
@Composable
private fun TriageFrame(project: String, page: ProjectPage, content: LazyListScope.(TriageData) -> Unit, after: @Composable (TriageData) -> Unit = {}) {
    Watch(Screen.Triage(project))
    val open by LocalActions.current.loomis.openTriage.collectAsStateWithLifecycle()
    val data = open[project]
    ProjectBody(project, page, data != null) { if (data != null) content(data) }
    if (data != null) after(data)
}

/** Tasks that wait for someone to say whether they belong in the project. */
@Composable
internal fun TriagePage(project: String) = TriageFrame(project, ProjectPage.Triage, { data ->
    if (data.waiting.isEmpty()) {
        item("none") { Message(Icons.Check, "Nothing waits here", "New tasks can wait here until someone accepts them. Send one here from the menu on its page.", Modifier.layoutOut(16.dp), LoomisTheme.colors.ok) }
        return@TriageFrame
    }
    val decides = data.waiting.any { it.canDecide }
    item("about") {
        val how = if (decides) "Swipe right to accept and left to decline, or tap to read first." else "They stay out of the board and the lists until someone accepts them."
        Notice(Icons.Inbox, "New tasks wait here", how, LoomisTheme.colors.info, Modifier.arrives().padding(bottom = 22.dp))
    }
    itemsIndexed(data.waiting, key = { _, one -> one.task.id }) { at, one -> PanelRow(at, data.waiting.size, moves().arrives()) { WaitingRow(one) } }
})

/** A task that waits. Whoever decides swipes it, or presses a sign at its end. */
@Composable
private fun WaitingRow(one: Triaged) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    val accept = { actions.triage(one.task, TriageAction.Accept) }
    val decline = { actions.triage(one.task, TriageAction.Decline) }
    Swiped(
        right = if (one.canDecide) Swipe("Accept", SwipeGreen, Icons.Check, leaves = true, act = accept) else null,
        left = if (one.canDecide) Swipe("Decline", SwipeRed, Icons.Close, leaves = true, act = decline) else null,
    ) {
        Row(Modifier.fillMaxWidth().background(colors.card).parted(), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f).tap({ go.task(one.task.id) }, label = "Open").heightIn(min = 62.dp).padding(start = 14.dp, top = 10.dp, bottom = 10.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Tile(Icons.Inbox, colors.info)
                Column(Modifier.weight(1f)) {
                    Text(one.task.title, style = type(15f, Medium, -0.005f, 1.33f), maxLines = 3, overflow = TextOverflow.Ellipsis)
                    Quiet(one.task.key, size = 13f)
                }
            }
            if (one.canDecide) {
                IconAction(Icons.Close, "Decline ${one.task.title}", decline, size = 19.dp, tint = colors.bad.text)
                IconAction(Icons.Check, "Accept ${one.task.title}", { haptics.confirm(); accept() }, Modifier.padding(end = 4.dp), 21.dp, colors.ok.text)
            }
        }
    }
}

/** Yes or no to a task on triage. */
@Composable
internal fun Decide(task: Task, modifier: Modifier = Modifier) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    FlowRow(modifier, Arrangement.spacedBy(8.dp), Arrangement.spacedBy(4.dp)) {
        SmallButton("Accept", { haptics.confirm(); actions.triage(task, TriageAction.Accept) }, Modifier.align(Alignment.CenterVertically))
        TextAction("Decline", { actions.triage(task, TriageAction.Decline) }, color = LoomisTheme.colors.bad.text)
    }
}

private sealed interface TemplateOver {
    data class Menu(val template: Template) : TemplateOver
    data class Repeat(val template: Template) : TemplateOver
    data class Remove(val template: Template) : TemplateOver
    data class Stop(val repeat: com.loomis.mobile.ui.model.Repeat) : TemplateOver
}

/** Shapes for new tasks, and those that make one every so many days. */
@Composable
internal fun TemplatesPage(project: String) {
    val sheets = remember { Sheets<TemplateOver>() }
    TriageFrame(project, ProjectPage.Templates, { templates(it, sheets) }) { TemplateSheets(it, sheets) }
}

private fun LazyListScope.templates(data: TriageData, sheets: Sheets<TemplateOver>) {
    if (data.templates.isEmpty()) {
        item("none") {
            val how = if (data.canMake) "Open a task like the ones you need, then choose Save as template from its menu." else "People who may add tasks to this project save them."
            Message(Icons.Copy, "No templates yet", how, Modifier.layoutOut(16.dp))
        }
    }
    if (data.templates.isNotEmpty()) item("about") { Quiet("Start a task from a shape you use often, or have one made every few days.", Modifier.padding(start = 4.dp, end = 4.dp, bottom = 12.dp), 13.5f) }
    itemsIndexed(data.templates, key = { _, one -> one.id }) { at, template ->
        val act = data.canMake || data.canRepeat
        PanelRow(at, data.templates.size, moves()) {
            SheetRow(template.name, template.title.takeIf { it != template.name }, mark = { Tile(Icons.Copy) }, onClick = if (act) ({ sheets.show(TemplateOver.Menu(template)) }) else null)
        }
    }
    if (data.repeats.isEmpty()) return
    item("repeats") { Heading("Repeating", moves().padding(start = 4.dp, top = 22.dp, bottom = 8.dp), data.repeats.size) }
    itemsIndexed(data.repeats, key = { _, one -> one.id }) { at, repeat -> PanelRow(at, data.repeats.size, moves().arrives()) { RepeatRow(repeat, data) { sheets.show(TemplateOver.Stop(repeat)) } } }
}

@Composable
private fun RepeatRow(repeat: Repeat, data: TriageData, onStop: () -> Unit) {
    Row(Modifier.fillMaxWidth().parted().heightIn(min = 60.dp).padding(horizontal = 14.dp, vertical = 9.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Tile(Icons.Sprint)
        Column(Modifier.weight(1f)) {
            Text(repeat.name ?: "Removed template", style = type(16f, Medium, -0.01f), maxLines = 2, overflow = TextOverflow.Ellipsis)
            Quiet(repeat.words(data.today), size = 13.5f)
        }
        if (data.canRepeat) IconAction(Icons.Stop, "Stop ${repeat.name ?: "this repeat"}", onStop, Modifier.offset(x = 14.dp), size = 21.dp)
    }
}

@Composable
private fun TemplateSheets(data: TriageData, sheets: Sheets<TemplateOver>) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    when (val sheet = sheets.open) {
        null -> Unit
        is TemplateOver.Menu -> TemplateMenu(sheet.template, data, sheets)
        is TemplateOver.Repeat -> RepeatSheet(sheet.template, data, sheets::closed)
        is TemplateOver.Remove -> {
            val stops = if (data.repeats.any { it.name == sheet.template.name }) " What repeats from it makes no new tasks." else ""
            Confirm("Remove ${sheet.template.name}?", "The template goes away for everyone. Tasks made from it stay.$stops", "Remove template", {
                haptics.reject()
                actions.send(TriageCall.RemoveTemplate(sheet.template.id), "${sheet.template.name} removed")
            }, sheets::closed)
        }
        is TemplateOver.Stop -> Confirm("Stop this repeat?", "It makes no new tasks. Those it made stay.", "Stop repeat", {
            haptics.reject()
            actions.send(TriageCall.StopRepeat(sheet.repeat.id), "Repeat stopped")
        }, sheets::closed)
    }
}

@Composable
private fun TemplateMenu(template: Template, data: TriageData, sheets: Sheets<TemplateOver>) = Sheet(template.name, sheets::closed) { close ->
    val go = LocalGo.current
    val actions = LocalActions.current
    val open = { over: TemplateOver -> { sheets.show(over); close() } }
    SheetRows {
        if (data.canMake) {
            SheetRow("Start a task") {
                actions.send(TriageCall.StartTemplate(template.id)) { reply ->
                    close()
                    reply.read(String.serializer())?.let(go::task)
                }
            }
        }
        if (data.canRepeat) SheetRow("Repeat", "Have a task made every few days", onClick = open(TemplateOver.Repeat(template)))
        else SheetRow("Repeat", "The project’s lead and the workspace’s admins set this up.", color = LoomisTheme.colors.quiet, onClick = null)
        if (data.canMake) SheetRow("Remove template", color = LoomisTheme.colors.bad.text, onClick = open(TemplateOver.Remove(template)))
    }
}

private val USUAL_DAYS = listOf(1, 7, 14, 28)

@Composable
private fun RepeatSheet(template: Template, data: TriageData, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val typed = rememberTextFieldState("7")
    var starts by rememberSaveable { mutableIntStateOf(data.today) }
    var dating by rememberSaveable { mutableStateOf(false) }
    val days = typed.text.trim().toString().toIntOrNull()
    if (dating) return DaySheet("First task", starts, data.today, { if (it != null) starts = it }, { dating = false }, needed = true)
    Sheet("Repeat ${template.name}", onClosed) { close ->
        Form({
            MainButton("Repeat", {
                if (days == null || days !in 1..data.everyMax) return@MainButton actions.refuse("Type a number of days, 1 to ${data.everyMax}")
                sending.send(TriageCall.RepeatTemplate(template.id, days, starts)) { reply ->
                    haptics.confirm()
                    actions.say("${template.name} repeats ${every(days).lowercase()}", reply.undo)
                    close()
                }
            }, enabled = !sending.busy)
        }) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                USUAL_DAYS.forEach { usual -> ChipButton(every(usual), days == usual, { typed.setTextAndPlaceCursorAtEnd("$usual") }) }
            }
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Quiet("Days from one task to the next")
                SoftField(typed, "Days, 1 to ${data.everyMax}", one = true, keyboard = KeyboardOptions(keyboardType = KeyboardType.Number))
            }
            SheetRow("First task", end = planDay(starts, data.today)) { dating = true }
        }
    }
}
