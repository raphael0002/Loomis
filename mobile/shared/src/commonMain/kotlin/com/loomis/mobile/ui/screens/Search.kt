package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.SearchHits
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Trouble
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.theme.LoomisTheme
import kotlinx.coroutines.delay
import kotlinx.serialization.builtins.serializer

/** Tasks, people and projects by name, and last the files with the words in them, so nothing moves under the finger. Before anything is typed, the tasks opened last. */
@Composable
internal fun SearchPage() {
    val go = LocalGo.current
    val actions = LocalActions.current
    val loomis = actions.loomis
    val recent = LocalRecent.current
    val here = LocalHere.current
    val focus = remember { FocusRequester() }
    val words = rememberTextFieldState()
    val query = words.text.trim().toString()
    var hits by remember { mutableStateOf<SearchHits?>(null) }
    var trouble by remember { mutableStateOf<String?>(null) }
    val inside = rememberFound(query)
    LaunchedEffect(Unit) { if (words.text.isEmpty()) focus.requestFocus() }
    val home by loomis.home.collectAsStateWithLifecycle()
    LaunchedEffect(query, actions.changes) {
        if (query.isEmpty()) {
            hits = null
            return@LaunchedEffect
        }
        delay(80)
        val reply = loomis.call(Call.Search(query))
        trouble = reply.error
        hits = reply.read(SearchHits.serializer())
    }
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground).statusBarsPadding().imePadding()) {
        Row(Modifier.padding(start = 16.dp, end = 8.dp, bottom = 10.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            SoftField(words, "Tasks, people, projects, files", Modifier.weight(1f).focusRequester(focus), one = true, keyboard = KeyboardOptions(imeAction = ImeAction.Search))
            TextAction("Cancel", go::back, color = LoomisTheme.colors.text, size = 15f)
        }
        val found = hits
        val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
        LazyColumn(contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 30.dp + under)) {
            if (query.isEmpty()) {
                item("do") { DoSomething(home?.canTrack != false) }
                val tasks = recent.ifEmpty { home?.focus.orEmpty() }
                if (tasks.isNotEmpty()) item("head") { Head(if (recent.isEmpty()) "Up next" else "Recent") }
                tasks(tasks, here.today, go)
                return@LazyColumn
            }
            trouble?.let { item("trouble") { Trouble(it, Modifier.padding(vertical = 8.dp)) } }
            if (found == null) return@LazyColumn
            val named = found.projects.isNotEmpty() || found.people.isNotEmpty() || found.tasks.isNotEmpty()
            if (!named && inside.files.hits.isEmpty()) {
                item("none") { Quiet(if (inside.busy) "Looking inside files" else "Nothing matches. Try a task ID or a name.", Modifier.padding(horizontal = 4.dp, vertical = 18.dp), 15f) }
                return@LazyColumn
            }
            if (found.projects.isNotEmpty()) item("projects") { Head("Projects") }
            itemsIndexed(found.projects, { _, it -> it.id }) { at, project ->
                PanelRow(at, found.projects.size, moves()) { LinkRow(project.name, project.key, { go.open(Over.Facts(project)) }, height = 54.dp) { ProjectMark(project) } }
            }
            if (found.people.isNotEmpty()) item("people") { Head("People") }
            itemsIndexed(found.people, { _, it -> it.person.id }) { at, one ->
                PanelRow(at, found.people.size, moves()) { LinkRow(one.person.name, one.about(here), { openDirect(one.person.id, go, actions) }) { Avatar(one.person, size = 38.dp) } }
            }
            if (found.tasks.isNotEmpty()) item("tasks") { Head("Tasks") }
            tasks(found.tasks, here.today, go)
            insideFiles(inside.files) { hit -> go.files(inside.files.hits.map { it.file }.distinctBy { it.id }, hit.file.id, page = hit.page) }
        }
    }
}

@Composable
private fun Head(text: String) = Heading(text, Modifier.padding(start = 4.dp, top = 20.dp, bottom = 8.dp))

/** What one may want before a word is typed. */
@Composable
private fun DoSomething(tracks: Boolean) {
    val go = LocalGo.current
    @Composable
    fun Act(icon: ImageVector, text: String, act: () -> Unit) = SheetRow(text, mark = { Icon(icon, null, Modifier.size(20.dp), tint = LoomisTheme.colors.accent) }, onClick = act)
    Panel("Do something", Modifier.padding(top = 8.dp)) {
        Act(Icons.Plus, "New task") { go.open(Over.Make(time = false)) }
        if (tracks) Act(Icons.Timer, "Start a timer", go::timer)
        if (tracks) Act(Icons.Clock, "Log time") { go.open(Over.Make(time = true)) }
    }
}

private fun LazyListScope.tasks(tasks: List<Task>, today: Int, go: Go) = itemsIndexed(tasks, { _, it -> it.id }) { at, task ->
    PanelRow(at, tasks.size, moves()) { TaskRow(task, today, { go.task(task.id) }, { go.open(Over.Menu(task)) }, about = task.key) }
}
