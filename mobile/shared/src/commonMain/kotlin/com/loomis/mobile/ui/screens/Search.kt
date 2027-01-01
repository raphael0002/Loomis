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
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.SearchHits
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Letters
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Trouble
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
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
        LazyColumn(contentPadding = PaddingValues(bottom = 30.dp + under)) {
            if (query.isEmpty()) {
                val tasks = recent.ifEmpty { home?.focus.orEmpty() }
                if (tasks.isNotEmpty()) item("head") { Head(if (recent.isEmpty()) "Up next" else "Recent") }
                items(tasks, key = { it.id }) { TaskHit(it, go) }
                return@LazyColumn
            }
            trouble?.let { item("trouble") { Trouble(it, Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) } }
            if (found == null) return@LazyColumn
            val named = found.projects.isNotEmpty() || found.people.isNotEmpty() || found.tasks.isNotEmpty()
            if (!named && inside.files.hits.isEmpty()) {
                item("none") { Quiet(if (inside.busy) "Looking inside files" else "Nothing matches. Try a task ID or a name.", Modifier.padding(horizontal = 16.dp, vertical = 18.dp), 15f) }
                return@LazyColumn
            }
            if (named) item("head") { Head("Results") }
            items(found.projects, key = { it.id }) { project ->
                Hit(project.name, "Project", { go.open(Over.Facts(project)) }) {
                    Letters(project.name.take(1).uppercase(), LoomisTheme.colors.deep(project.color), Color.White, shape = Corners.Small)
                }
            }
            items(found.people, key = { it.person.id }) { one ->
                Hit(one.person.name, one.about(here), { openDirect(one.person.id, go, actions) }) { Avatar(one.person, size = 36.dp) }
            }
            items(found.tasks, key = { it.id }) { TaskHit(it, go) }
            insideFiles(inside.files, Modifier.padding(horizontal = 16.dp)) { hit -> go.files(inside.files.hits.map { it.file }.distinctBy { it.id }, hit.file.id, page = hit.page) }
        }
    }
}

@Composable
private fun Head(text: String) = Text(text, Modifier.padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 4.dp).semantics { heading() }, LoomisTheme.colors.quiet, style = type(14f, Medium))

@Composable
private fun Hit(name: String, about: String, onClick: () -> Unit, mark: @Composable () -> Unit) = LinkRow(name, about, onClick, height = 58.dp, mark = mark)

@Composable
private fun TaskHit(task: Task, go: Go) = LinkRow(
    task.title,
    "${task.key}, ${task.state.name.lowercase()}",
    { go.task(task.id) },
    height = 58.dp,
    onHold = { go.open(Over.Menu(task)) },
) { Letters(task.key.substringAfterLast('-'), LoomisTheme.colors.track, LoomisTheme.colors.text2, shape = Corners.Small) }
