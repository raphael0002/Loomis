package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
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
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.GitHubCall
import com.loomis.mobile.core.Reply
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.GitChecks
import com.loomis.mobile.ui.model.GitFound
import com.loomis.mobile.ui.model.GitHubChoice
import com.loomis.mobile.ui.model.GitHubCode
import com.loomis.mobile.ui.model.GitHubData
import com.loomis.mobile.ui.model.GitKind
import com.loomis.mobile.ui.model.GitLine
import com.loomis.mobile.ui.model.GitState
import com.loomis.mobile.ui.model.Repo
import com.loomis.mobile.ui.model.RepoRef
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TaskGitData
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.Trouble
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable
import kotlinx.serialization.builtins.serializer

/** "#48 Add login", "web-12-add-login" or "a1b2c3d Trim". */
internal fun GitLine.name(): String = called(kind, external, title)

internal fun GitFound.name(): String = called(kind, external, title)

private fun called(kind: GitKind, external: String, title: String): String = when (kind) {
    GitKind.Pull -> "#$external $title".trim()
    GitKind.Branch -> external
    GitKind.Commit, GitKind.Unknown -> title.ifEmpty { external.take(7) }
}

private fun stands(kind: GitKind, state: GitState): String = when (kind) {
    GitKind.Pull -> when (state) {
        GitState.Merged -> "Merged"
        GitState.Closed -> "Closed"
        GitState.Draft -> "Draft"
        GitState.Open, GitState.Unknown -> "Open"
    }
    GitKind.Branch -> when (state) {
        GitState.Merged -> "Branch, merged"
        GitState.Closed -> "Branch, deleted"
        else -> "Branch"
    }
    GitKind.Commit, GitKind.Unknown -> "Commit"
}

/** "Open, checks passed", "Commit a1b2c3d". */
internal fun GitLine.words(): String = listOfNotNull(
    stands(kind, state) + if (kind == GitKind.Commit) " ${external.take(7)}" else "",
    checks?.takeIf { kind == GitKind.Pull && it != GitChecks.Unknown }?.words,
).joinToString()

/** What of a project's GitHub is shown. */
internal enum class GitTab(val title: String, val none: String) {
    Pulls("Pull requests", "No open pull request names a task."),
    Branches("Branches", "No branch names a task yet."),
    Activity("Activity", "Branches, commits and pull requests that name a task show here."),
}

internal fun GitHubData.of(tab: GitTab): List<GitLine> = when (tab) {
    GitTab.Pulls -> lines.filter { it.kind == GitKind.Pull && (it.state == GitState.Open || it.state == GitState.Draft) }
    GitTab.Branches -> lines.filter { it.kind == GitKind.Branch && it.state == GitState.Open }
    GitTab.Activity -> lines
}

@Composable
private fun GitMark(line: GitLine) {
    val colors = LoomisTheme.colors
    val ink = when {
        line.checks == GitChecks.Failed && line.kind == GitKind.Pull -> colors.bad.text
        line.state == GitState.Merged -> colors.ok.text
        else -> colors.text2
    }
    Icon(Icons.GitHub, null, Modifier.size(22.dp), tint = ink)
}

/** The repositories of a project, and the pull requests, branches and commits that name its tasks. */
@Composable
internal fun GitHubPage(project: String) {
    Watch(Screen.GitHub(project))
    val open by LocalActions.current.loomis.openGitHub.collectAsStateWithLifecycle()
    val data = open[project]
    var tab by rememberSaveable { mutableStateOf(GitTab.Pulls) }
    var connecting by rememberSaveable { mutableStateOf(false) }
    var cut by remember { mutableStateOf<Repo?>(null) }
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead { if (data != null) ProjectName(data.project, Modifier.weight(1f)) }
        OfflineBanner()
        if (data == null) return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = under + 28.dp)) {
                item("head") { Text("GitHub", Modifier.semantics { heading() }.padding(bottom = 12.dp), style = type(27f, Strong, -0.03f, 1.16f)) }
                repos(data, { connecting = true }) { cut = it }
                if (data.repos.isNotEmpty() || data.lines.isNotEmpty()) lines(data, tab) { tab = it }
            }
        }
    }
    if (connecting) ConnectSheet(project) { connecting = false }
    cut?.let { DisconnectSheet(it) { cut = null } }
}

private fun LazyListScope.repos(data: GitHubData, onConnect: () -> Unit, onCut: (Repo) -> Unit) {
    if (data.repos.isEmpty()) {
        item("none") {
            val margin = Modifier.layoutOut(20.dp)
            if (data.canConnect) Message(Icons.GitHub, "No repository connected yet", "Connect one and Loomis links its branches, commits and pull requests to tasks.", margin, action = "Connect a repository", onAction = onConnect)
            else Message(Icons.GitHub, "No repository connected yet", "The project’s lead and the workspace’s admins connect them.", margin)
        }
        return
    }
    items(data.repos, key = { it.id }) { RepoRow(it, moves(), if (data.canConnect) ({ onCut(it) }) else null) }
    if (data.canConnect) item("connect") { WideButton("Connect another", onConnect, Modifier.padding(top = 8.dp), icon = Icons.Plus) }
}

@Composable
private fun RepoRow(repo: Repo, modifier: Modifier, onCut: (() -> Unit)?) {
    val colors = LoomisTheme.colors
    Row(modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        Icon(Icons.GitHub, null, Modifier.size(22.dp), tint = if (repo.trouble != null) colors.bad.text else colors.text2)
        Column(Modifier.weight(1f)) {
            Text(repo.name, style = type(16f, Medium, -0.01f), maxLines = 2, overflow = TextOverflow.Ellipsis)
            when {
                repo.trouble != null -> Quiet("GitHub’s last message was not taken: ${repo.trouble}", size = 13.5f, color = colors.bad.text)
                repo.heardMs != null -> Quiet("Last message: ${moment(repo.heardMs, LocalHere.current)}", size = 13.5f)
                else -> Quiet("Nothing heard from it yet", size = 13.5f)
            }
        }
        if (onCut != null) IconAction(Icons.Close, "Disconnect ${repo.name}", onCut, Modifier.offset(x = 14.dp), size = 18.dp)
    }
}

private fun LazyListScope.lines(data: GitHubData, tab: GitTab, onTab: (GitTab) -> Unit) {
    item("tabs") { Segments(GitTab.entries.map { it to it.title }, tab, onTab, Modifier.padding(top = 20.dp, bottom = 8.dp)) }
    val some = data.of(tab)
    if (some.isEmpty()) item("no lines") { Quiet(tab.none, Modifier.padding(vertical = 10.dp), 15f) }
    itemsIndexed(some, key = { _, one -> "${tab.name} ${one.id}" }) { at, line ->
        val go = LocalGo.current
        val browser = LocalUriHandler.current
        PanelRow(at, some.size, moves()) {
            LinkRow(
                line.name(),
                "${line.key}, ${line.words().replaceFirstChar { it.lowercase() }}, ${moment(line.updatedMs, LocalHere.current)}",
                { go.task(line.task) },
                end = { IconAction(Icons.Forward, "Open on GitHub", { browser.openUri(line.url) }, Modifier.offset(x = 10.dp), size = 20.dp, tint = LoomisTheme.colors.text2) },
            ) { GitMark(line) }
        }
    }
}

@Composable
private fun DisconnectSheet(repo: Repo, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    Confirm("Disconnect ${repo.name}?", "New commits and pull requests no longer show in Loomis or move tasks. Those already here stay.", "Disconnect", {
        haptics.reject()
        actions.send(GitHubCall.Disconnect(repo.id)) { reply -> actions.say(reply.read(String.serializer().nullable) ?: "Disconnected ${repo.name}") }
    }, onClosed)
}

/** Shows [content] once this phone is signed in to GitHub, and the way there until then. [byHand] is how to do without. */
@Composable
private fun ColumnScope.OnGitHub(why: String, byHand: String? = null, content: @Composable ColumnScope.() -> Unit) {
    val actions = LocalActions.current
    var known by remember { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(Unit) { known = actions.loomis.call(GitHubCall.Account).read(Boolean.serializer()) ?: false }
    when (known) {
        null -> Unit
        true -> content()
        false -> SignIn(why, byHand) { known = true }
    }
}

/** GitHub shows no page of its own for an app like this one: a code is entered there by hand. */
@Composable
private fun SignIn(why: String, byHand: String?, onIn: () -> Unit) {
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val browser = LocalUriHandler.current
    var code by remember { mutableStateOf<GitHubCode?>(null) }
    var trouble by remember { mutableStateOf<String?>(null) }
    var round by remember { mutableStateOf(0) }
    LaunchedEffect(round) {
        if (round == 0) return@LaunchedEffect
        trouble = null
        val started = actions.loomis.call(GitHubCall.SignIn)
        code = started.read(GitHubCode.serializer())
        trouble = started.error
        if (code == null) return@LaunchedEffect
        val waited = actions.loomis.call(GitHubCall.Wait)
        code = null
        trouble = waited.error
        if (waited.error == null) onIn()
    }
    DisposableEffect(Unit) { onDispose { actions.send(GitHubCall.Stop) } }
    Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(14.dp)) {
        val asked = code
        if (asked == null) {
            Text(why, Modifier.padding(horizontal = 2.dp), LoomisTheme.colors.text2, style = type(15.5f, line = 1.5f))
            trouble?.let {
                Trouble(it)
                if (byHand != null) Quiet(byHand)
            }
            MainButton(if (trouble == null) "Connect GitHub" else "Try again", { round++ })
        } else {
            Text("Enter this code on GitHub, then come back here.", Modifier.padding(horizontal = 2.dp), LoomisTheme.colors.text2, style = type(15.5f, line = 1.5f))
            Text(asked.code, Modifier.fillMaxWidth().padding(vertical = 8.dp), fontFamily = mono, style = type(30f, Strong), textAlign = TextAlign.Center)
            MainButton("Copy code and open GitHub", {
                phone.copy(asked.code)
                browser.openUri(asked.page)
            })
            Quiet("Waiting for GitHub…", Modifier.fillMaxWidth())
        }
    }
}

/** What GitHub said to a question asked once: still to come, a list, or why there is none. */
@Composable
private fun <T> asked(call: GitHubCall, read: Reply.() -> List<T>?): Pair<List<T>?, String?> {
    val actions = LocalActions.current
    var answer by remember { mutableStateOf<Pair<List<T>?, String?>>(null to null) }
    LaunchedEffect(call) { answer = actions.loomis.call(call).let { it.read() to it.error } }
    return answer
}

@Composable
private fun ConnectSheet(project: String, onClosed: () -> Unit) = Sheet("Connect a repository", onClosed) { close ->
    OnGitHub("Loomis asks GitHub for your repositories and adds a webhook to the one you choose. GitHub opens in your browser.", "Repositories can also be connected by hand in the desktop app.") {
        val actions = LocalActions.current
        val haptics = LocalHaptics.current
        val sending = rememberOnce()
        val words = rememberTextFieldState()
        val (repos, trouble) = asked(GitHubCall.Repos(project)) { read(ListSerializer(GitHubChoice.serializer())) }
        val query = words.text.trim().toString()
        if (trouble != null) Trouble(trouble, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        else if (repos == null || sending.busy) Quiet(if (repos == null) "Loading from GitHub…" else "Connecting…", Modifier.padding(horizontal = 22.dp, vertical = 8.dp), 15f)
        if (repos.orEmpty().size > 8) SoftField(words, "Search", Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp), one = true)
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(start = 10.dp, end = 10.dp, bottom = 22.dp)) {
            items(repos.orEmpty().filter { it.name.contains(query, ignoreCase = true) }, key = { it.name }) { repo ->
                val free = repo.admin && !repo.connected && !sending.busy
                val about = if (repo.connected) "Connected already" else if (!repo.admin) "Only its admins on GitHub can connect it" else repo.about ?: if (repo.private) "Private" else null
                SheetRow(repo.name, about, color = if (free) LoomisTheme.colors.text else LoomisTheme.colors.quiet, onClick = if (!free) null else ({
                    sending.send(GitHubCall.Connect(project, repo.name)) {
                        haptics.confirm()
                        actions.say("Connected ${repo.name}")
                        close()
                    }
                }))
            }
            if (repos?.isEmpty() == true) item("none") { Quiet("GitHub shows no repository of yours.", Modifier.padding(12.dp), 15f) }
            item("out") {
                SheetRow("Sign out of GitHub", "On this phone only") {
                    actions.send(GitHubCall.SignOut, "Signed out of GitHub")
                    close()
                }
            }
        }
    }
}

/** What GitHub links to a task, on its page. */
internal fun LazyListScope.git(data: TaskGitData?, task: Task, go: Go) {
    if (data == null || (data.links.isEmpty() && data.repos.isEmpty())) return
    item("git") {
        Row(Modifier.padding(top = 24.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
            Heading("GitHub", Modifier.weight(1f))
            if (data.repos.isNotEmpty()) IconAction(Icons.Plus, "Link or make a branch", { go.open(Over.TaskGit(task)) }, Modifier.offset(x = 14.dp))
        }
    }
    if (data.links.isEmpty()) item("no git") { Quiet("Nothing yet. A branch or pull request with ${task.key} in its name links itself.", size = 14.5f) }
    itemsIndexed(data.links, key = { _, one -> "git ${one.id}" }) { at, one -> PanelRow(at, data.links.size, moves()) { GitRow(one, data.canLink) } }
}

@Composable
private fun GitRow(line: GitLine, canCut: Boolean) {
    val browser = LocalUriHandler.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    var asking by rememberSaveable { mutableStateOf(false) }
    LinkRow(
        line.name(),
        line.words(),
        { browser.openUri(line.url) },
        height = 58.dp,
        end = { if (canCut) IconAction(Icons.Close, "Unlink ${line.name()}", { asking = true }, Modifier.offset(x = 10.dp), size = 18.dp) },
    ) { GitMark(line) }
    if (asking) {
        Confirm("Unlink “${line.name()}”?", "It stays on GitHub. Loomis does not link it to this task by itself again.", "Unlink", {
            haptics.reject()
            actions.send(GitHubCall.Unlink(line.task, line.id), "Unlinked ${line.name()}")
        }, { asking = false })
    }
}

private enum class GitStep { Link, Branch }

/** What can be done with a task on GitHub: copy its branch name, make that branch, or link what is there. */
@Composable
internal fun TaskGitSheet(task: Task, onClosed: () -> Unit) {
    Watch(Screen.TaskGit(task.id))
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val open by actions.loomis.openTaskGit.collectAsStateWithLifecycle()
    val data = open[task.id]
    var step by rememberSaveable { mutableStateOf<GitStep?>(null) }
    if (data == null) return LaunchedEffect(Unit) { onClosed() }
    val back = { step = null }
    when (step) {
        GitStep.Link -> return LinkGitSheet(task, data.repos, back, onClosed)
        GitStep.Branch -> return BranchSheet(task, data, back, onClosed)
        null -> Unit
    }
    Sheet("${task.key} on GitHub", onClosed) { close ->
        SheetRows {
            SheetRow("Copy branch name", data.branch, mark = { RowMark() }) {
                phone.copy(data.branch)
                actions.say("Branch name copied")
                close()
            }
            if (data.canLink) {
                SheetRow("Make the branch", "On GitHub, from the main branch", mark = { RowMark() }) { step = GitStep.Branch }
                SheetRow("Link a pull request or branch", "One that is on GitHub already", mark = { RowMark() }) { step = GitStep.Link }
            }
        }
    }
}

@Composable
private fun RowMark(color: Color = LoomisTheme.colors.text2) = Icon(Icons.GitHub, null, Modifier.size(22.dp), tint = color)

@Composable
private fun BranchSheet(task: Task, data: TaskGitData, onBack: () -> Unit, onClosed: () -> Unit) = Sheet("Make ${data.branch}", onBack) {
    OnGitHub("Loomis makes the branch with your own GitHub sign-in. GitHub opens in your browser.") {
        val actions = LocalActions.current
        val haptics = LocalHaptics.current
        val phone = LocalPhone.current
        val sending = rememberOnce()
        SheetRows {
            data.repos.forEach { repo ->
                SheetRow(if (sending.busy) "Making it…" else "In ${repo.name}", mark = { RowMark() }, onClick = if (sending.busy) null else ({
                    sending.send(GitHubCall.MakeBranch(task.id, repo.id)) { reply ->
                        haptics.confirm()
                        phone.copy(reply.read(String.serializer()) ?: data.branch)
                        actions.say("Branch made and linked. Its name is copied")
                        onClosed()
                    }
                }))
            }
        }
    }
}

@Composable
private fun LinkGitSheet(task: Task, repos: List<RepoRef>, onBack: () -> Unit, onClosed: () -> Unit) = Sheet("Link to ${task.key}", onBack) {
    val sending = rememberOnce()
    val words = rememberTextFieldState()
    val text = words.text.trim().toString()
    val address = "github.com/" in text
    fun link(call: GitHubCall, name: String) = sending.send(call, "Linked $name") { onClosed() }
    SoftField(
        words,
        "Search, or paste an address",
        Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp),
        one = true,
        keyboard = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Done),
        onDone = { if (address) link(GitHubCall.LinkAddress(task.id, text), "it") },
    )
    if (address) {
        MainButton("Link this address", { link(GitHubCall.LinkAddress(task.id, text), "it") }, Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp), enabled = !sending.busy)
        return@Sheet
    }
    OnGitHub("Paste the GitHub address of a pull request, branch or commit above. Connect GitHub to choose from a list.") {
        val (found, trouble) = asked(GitHubCall.Find(task.id)) { read(ListSerializer(GitFound.serializer())) }
        if (trouble != null) Trouble(trouble, Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        else if (found == null) Quiet("Loading from GitHub…", Modifier.padding(horizontal = 22.dp, vertical = 8.dp), 15f)
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(start = 10.dp, end = 10.dp, bottom = 22.dp)) {
            val shown = found.orEmpty().filter { it.name().contains(text, ignoreCase = true) }
            items(shown, key = { "${it.repo} ${it.kind} ${it.external}" }) { one ->
                val at = repos.find { it.id == one.repo }?.name.takeIf { repos.size > 1 }
                SheetRow(one.name(), listOfNotNull(stands(one.kind, one.state), at).joinToString(), mark = { RowMark() }) { link(GitHubCall.Link(task.id, one), one.name()) }
            }
            if (found != null && shown.isEmpty()) item("none") { Quiet(if (text.isEmpty()) "GitHub has nothing to link yet." else "Nothing matches “$text”.", Modifier.padding(12.dp), 15f) }
        }
    }
}
