package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Icon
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
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.TriageAction
import com.loomis.mobile.core.TriageCall
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.Repeat
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.Template
import com.loomis.mobile.ui.model.TriageData
import com.loomis.mobile.ui.model.Triaged
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.planDay
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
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
private fun TriageFrame(project: String, title: String, about: String, content: LazyListScope.(TriageData) -> Unit, after: @Composable (TriageData) -> Unit = {}) {
    Watch(Screen.Triage(project))
    val open by LocalActions.current.loomis.openTriage.collectAsStateWithLifecycle()
    val data = open[project]
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead { if (data != null) ProjectName(data.project, Modifier.weight(1f)) }
        OfflineBanner()
        if (data == null) return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = under + 28.dp)) {
                item("head") {
                    Column(Modifier.padding(bottom = 20.dp), Arrangement.spacedBy(10.dp)) {
                        Text(title, Modifier.semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f))
                        Quiet(about, size = 14.5f)
                    }
                }
                content(data)
            }
        }
    }
    if (data != null) after(data)
}

@Composable
internal fun ProjectName(project: ProjectRef, modifier: Modifier) {
    Row(modifier.padding(start = 4.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
        ProjectMark(project)
        Text(project.name, color = LoomisTheme.colors.text2, style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** Tasks that wait for someone to say whether they belong in the project. */
@Composable
internal fun TriagePage(project: String) = TriageFrame(
    project,
    "Triage",
    "New tasks wait here until someone accepts them. They stay out of the board and the lists.",
    { data ->
        if (data.waiting.isEmpty()) {
            item("none") { Message(Icons.Check, "Nothing waits here", "Send a task here from the menu on its page.", Modifier.layoutOut(20.dp), LoomisTheme.colors.ok) }
        }
        items(data.waiting, key = { it.task.id }) { WaitingCard(it, moves()) }
    },
)

@Composable
private fun WaitingCard(one: Triaged, modifier: Modifier) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    Column(
        modifier.padding(bottom = 10.dp).arrives().fillMaxWidth().press({ go.task(one.task.id) }, Corners.Card, label = "Open")
            .card().padding(16.dp),
        Arrangement.spacedBy(3.dp),
    ) {
        Text(one.task.title, style = type(16.5f, Strong, -0.01f, 1.3f), maxLines = 3, overflow = TextOverflow.Ellipsis)
        Quiet(one.task.key, size = 13.5f)
        if (one.canDecide) Decide(one.task, Modifier.padding(top = 9.dp))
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
    TriageFrame(project, "Templates", "Start a task from a shape you use often, or have one made every few days.", { templates(it, sheets) }) { TemplateSheets(it, sheets) }
}

private fun LazyListScope.templates(data: TriageData, sheets: Sheets<TemplateOver>) {
    if (data.templates.isEmpty()) {
        item("none") {
            val how = if (data.canMake) "Open a task like the ones you need, then choose Save as template from its menu." else "People who may add tasks to this project save them."
            Message(Icons.Copy, "No templates yet", how, Modifier.layoutOut(20.dp))
        }
    }
    itemsIndexed(data.templates, key = { _, one -> one.id }) { at, template ->
        val act = data.canMake || data.canRepeat
        PanelRow(at, data.templates.size, moves()) {
            SheetRow(template.name, template.title.takeIf { it != template.name }, mark = { Tile(Icons.Copy) }, onClick = if (act) ({ sheets.show(TemplateOver.Menu(template)) }) else null)
        }
    }
    if (data.repeats.isEmpty()) return
    item("repeats") { Heading("Repeating", Modifier.padding(top = 22.dp, bottom = 6.dp).then(moves()), data.repeats.size) }
    items(data.repeats, key = { it.id }) { RepeatRow(it, data, moves()) { sheets.show(TemplateOver.Stop(it)) } }
}

@Composable
private fun RepeatRow(repeat: Repeat, data: TriageData, modifier: Modifier, onStop: () -> Unit) {
    Row(modifier.arrives().fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Icon(Icons.Sprint, null, Modifier.size(22.dp), tint = LoomisTheme.colors.text2)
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
