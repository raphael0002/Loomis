package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.TaskChange
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.Tie
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.StatusMark
import com.loomis.mobile.ui.parts.Trouble
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import kotlinx.coroutines.delay
import kotlinx.serialization.builtins.ListSerializer

/** How the two stand to each other, seen from the task whose page is open. */
internal val Tie.title: String
    get() = when (this) {
        Tie.Parent -> "Part of"
        Tie.WaitsFor -> "Waiting for"
        Tie.Blocks -> "Holding up"
    }

private fun Tie.said(task: Task, other: Task): String = when (this) {
    Tie.Parent -> "${task.key} is part of ${other.key}"
    Tie.WaitsFor -> "${task.key} waits for ${other.key}"
    Tie.Blocks -> "${other.key} waits for ${task.key}"
}

private fun Tie.call(task: Task, other: Task, on: Boolean): Call = when (this) {
    Tie.Parent -> Call.EditTask(task.id, TaskChange.Parent(other.id.takeIf { on }))
    Tie.WaitsFor -> Call.WaitFor(task.id, other.id, on)
    Tie.Blocks -> Call.WaitFor(other.id, task.id, on)
}

/** What takes [task] and the [other] one apart again. */
internal fun Tie.cut(task: Task, other: Task): Call = call(task, other, false)

/** Ties a task to another one: first how, then to which. */
@Composable
internal fun TieSheet(task: Task, parent: Task?, onClosed: () -> Unit) {
    var tie by rememberSaveable { mutableStateOf<Tie?>(null) }
    tie?.let { return OtherTask(task, it, onClosed) }
    Sheet("Link ${task.key} to another task", onClosed) {
        SheetRows {
            SheetRow("It is part of", if (parent == null) "It becomes a step of that task" else "Now a step of ${parent.key}", mark = { TieMark(Icons.Tasks) }) { tie = Tie.Parent }
            // What waits for what is the plan, as on the timeline.
            if (task.canPlan) {
                SheetRow("It waits for", "It can only start once that one is done", mark = { TieMark(Icons.Clock) }) { tie = Tie.WaitsFor }
                SheetRow("It holds up", "That one can only start once this is done", mark = { TieMark(Icons.Lock) }) { tie = Tie.Blocks }
            }
        }
    }
}

@Composable
private fun TieMark(icon: ImageVector) = Icon(icon, null, Modifier.size(22.dp), tint = LoomisTheme.colors.text2)

@Composable
private fun OtherTask(task: Task, tie: Tie, onClosed: () -> Unit) = Sheet("${tie.title}…", onClosed) { close -> OtherTasks(task, tie, close) }

@Composable
private fun ColumnScope.OtherTasks(task: Task, tie: Tie, close: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val words = rememberTextFieldState()
    val query = words.text.trim().toString()
    var found by remember { mutableStateOf<List<Task>?>(null) }
    var trouble by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(query, actions.changes) {
        if (query.isNotEmpty()) delay(80)
        val reply = actions.loomis.call(Call.TiesFor(task.id, tie, query))
        trouble = reply.error
        found = reply.read(ListSerializer(Task.serializer()))
    }
    SoftField(words, "Search tasks", Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 8.dp), one = true, keyboard = KeyboardOptions(imeAction = ImeAction.Search))
    trouble?.let { Trouble(it, Modifier.padding(horizontal = 20.dp, vertical = 8.dp)) }
    val tasks = found ?: return
    LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(start = 10.dp, end = 10.dp, bottom = 22.dp)) {
        items(tasks, key = { it.id }) { other ->
            SheetRow(other.title, "${other.key}, ${other.state.name.lowercase()}", mark = { StatusMark(other.state, size = 22.dp) }) {
                haptics.tick()
                actions.send(tie.call(task, other, true), tie.said(task, other), task.id)
                close()
            }
        }
        if (tasks.isEmpty()) {
            item { Quiet(if (query.isEmpty()) "${task.project.name} has no other task that fits here." else "Nothing matches “$query”.", Modifier.padding(12.dp), 15f) }
        }
    }
}
