package com.loomis.mobile.ui.screens

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.TaskChange
import com.loomis.mobile.ui.model.Comment
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.Reaction
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.TaskChanged
import com.loomis.mobile.ui.model.TaskData
import com.loomis.mobile.ui.model.Tie
import com.loomis.mobile.ui.model.Unsent
import com.loomis.mobile.ui.parts.AboutBar
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Dot
import com.loomis.mobile.ui.parts.Edit
import com.loomis.mobile.ui.parts.EmojiPill
import com.loomis.mobile.ui.parts.EmojiRow
import com.loomis.mobile.ui.parts.EmojiSheet
import com.loomis.mobile.ui.parts.FactRow
import com.loomis.mobile.ui.parts.FactSign
import com.loomis.mobile.ui.parts.Field
import com.loomis.mobile.ui.parts.FocusOnce
import com.loomis.mobile.ui.parts.GridSign
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.PriorityBars
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SignGrid
import com.loomis.mobile.ui.parts.StatusMark
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tick
import com.loomis.mobile.ui.parts.WORDS
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WriteBar
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.clock
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.dueAt
import com.loomis.mobile.ui.parts.dueDay
import com.loomis.mobile.ui.parts.dueWord
import com.loomis.mobile.ui.parts.elapsedSeconds
import com.loomis.mobile.ui.parts.emoji
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.hm
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.marked
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.parts.points
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.rememberEdit
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.shakes
import com.loomis.mobile.ui.parts.snug
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.StepGreen
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.Tone
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** One task: what it is, how it stands, its steps and what people say about it. */
@Composable
internal fun TaskPage(id: String) {
    Watch(Screen.Task(id))
    Watch(Screen.TaskGit(id))
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val recent = LocalRecent.current
    val open by actions.loomis.openTasks.collectAsStateWithLifecycle()
    val data = open[id]
    val list = rememberLazyListState()
    val unsent = LocalUnsent.current
    val writing = rememberWriting(unsent[id] ?: Unsent())
    val words = writing.words
    DisposableEffect(id) { onDispose { unsent[id] = writing.own } }
    val focus = remember { FocusRequester() }
    val sending = rememberOnce()
    var about by remember { mutableStateOf<Comment?>(null) }
    var past by rememberSaveable(id) { mutableStateOf(false) }
    // What goes on once a change to a comment may be dropped.
    var stopping by remember { mutableStateOf<(() -> Unit)?>(null) }
    val changed by remember(writing) { derivedStateOf { writing.changed } }
    var sent by remember { mutableStateOf(false) }
    val write = remember { mutableStateOf(false) }
    var smile by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val files = remember { Sheets<FileOver>() }
    FocusOnce(write, about != null || smile, focus)
    LaunchedEffect(data?.news) {
        // What shows first can be from an earlier visit. It counts as read only once its comments are here again.
        while (data?.news == true) {
            actions.loomis.call(Call.ReadTask(id))
            delay(1_000)
        }
    }
    LaunchedEffect(data?.task) {
        val task = data?.task ?: return@LaunchedEffect
        recent.removeAll { it.id == id }
        recent.add(0, task)
        if (recent.size > 8) recent.removeAt(recent.lastIndex)
    }
    LaunchedEffect(data?.comments?.size) {
        if (sent) list.animateScrollToItem(list.layoutInfo.totalItemsCount)
        sent = false
    }
    val stop = { then: () -> Unit ->
        if (writing.changed) {
            stopping = then
        } else {
            writing.resume()
            then()
        }
    }
    NavigationBackHandler(rememberNavigationEventState(NavigationEventInfo.None), isBackEnabled = changed) { stop(go::back) }
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground).imePadding()) {
        PageHead(onBack = { stop(go::back) }, end = {
            if (data != null) {
                HeadAction(Icons.Share, "Share with a chat", { go.open(Over.Share(data.task)) })
                HeadAction(Icons.More, "More actions", { go.open(Over.Menu(data.task, page = true, data.archived, data.parent)) })
            }
        }) { Spacer(Modifier.weight(1f)) }
        OfflineBanner()
        if (data == null) {
            Skeleton()
            return@Column
        }
        Details(data, list, Modifier.weight(1f), files, past, { past = it }) { if (data.canComment) about = it }
        if (!data.canComment) return@Column Spacer(Modifier.navigationBarsPadding())
        val changing = data.comments.find { it.id == writing.edits }
        if (changing != null) AboutBar("Edit your comment", changing.body, "Stop editing") { stop { } }
        else data.comments.find { it.id == writing.reply }?.let { AboutBar("Reply to ${it.author?.first ?: "a former member"}", it.body, "Cancel reply") { writing.reply = null } }
        WriteBar(
            words,
            if (changing != null) "Edit your comment" else "Write a comment",
            !sending.busy,
            {
                if (!sending.busy) {
                    sent = writing.isNew
                    past = false
                    val (call, back) = writing.take(id)
                    sending.send(call, failed = { sent = false; back() }) { haptics.confirm() }
                }
            },
            Modifier.topline().padding(start = 6.dp, end = 14.dp, top = 10.dp),
            focus,
            gap = 4.dp,
        ) { IconAction(Icons.Smile, "Emoji", { smile = true }, size = 24.dp) }
    }
    if (smile) {
        EmojiSheet("Emoji", { emoji ->
            words.put(emoji)
            write.value = true
            scope.launch { actions.loomis.call(Call.UsedEmoji(emoji)) }
        }) { smile = false }
    }
    about?.let { comment ->
        CommentSheet(comment, {
            stop {
                writing.reply(comment)
                write.value = true
            }
        }, {
            stop {
                writing.edit(comment)
                write.value = true
            }
        }) { about = null }
    }
    if (data != null) FileSheets(files, data)
    // The sheet it was asked for from goes first.
    stopping?.takeIf { about == null }?.let { then ->
        Confirm("Discard your change?", "The comment stays as it was, and what you wrote is lost.", "Discard", { writing.resume(); then() }, { stopping = null }, no = "Keep writing")
    }
}

/** What is written under a task: something new, or a comment that is changed while the new one waits [aside]. */
@Stable
private class Writing(val words: TextFieldState, reply: MutableState<String?>, edits: MutableState<String?>, was: MutableState<String>, aside: MutableState<String>) {
    var reply by reply
    var edits by edits
        private set

    /** What the comment that is changed said before. */
    private var was by was
    private var aside by aside
    private val text: String get() = if (edits != null) aside else words.text.toString()

    /** What this person has of their own that is not sent. */
    val own: Unsent get() = text.let { Unsent(it, replyTo = if (it.isBlank()) null else reply) }
    val isNew: Boolean get() = edits == null && reply == null
    val changed: Boolean get() = edits != null && words.text.trim().toString() != was

    fun reply(comment: Comment) {
        reply = comment.parent ?: comment.id
    }

    fun edit(comment: Comment) {
        aside = text
        edits = comment.id
        was = comment.body.trim()
        words.setTextAndPlaceCursorAtEnd(comment.body)
    }

    /** Leaves the comment that is changed, if one is, and brings back what waited. */
    fun resume() {
        if (edits == null) return
        words.setTextAndPlaceCursorAtEnd(aside)
        aside = ""
        edits = null
    }

    /** What to send now, and what brings the words back if that is refused. */
    fun take(task: String): Pair<Call, () -> Unit> {
        val text = words.text.trim().toString()
        val changed = edits
        val parent = reply
        if (changed != null) {
            resume()
            val waits = this.text
            return Call.EditComment(changed, text) to {
                if (edits == null && this.text == waits) {
                    aside = waits
                    edits = changed
                    words.setTextAndPlaceCursorAtEnd(text)
                }
            }
        }
        words.clearText()
        reply = null
        return Call.Comment(task, text, parent) to {
            if (words.text.isEmpty()) {
                words.setTextAndPlaceCursorAtEnd(text)
                reply = parent
            }
        }
    }
}

@Composable
private fun rememberWriting(start: Unsent): Writing {
    val words = rememberTextFieldState(start.text)
    val reply = rememberSaveable { mutableStateOf(start.replyTo) }
    val edits = rememberSaveable { mutableStateOf<String?>(null) }
    val was = rememberSaveable { mutableStateOf("") }
    val aside = rememberSaveable { mutableStateOf("") }
    return remember { Writing(words, reply, edits, was, aside) }
}

@Composable
private fun Modifier.topline(): Modifier {
    val color = LoomisTheme.colors.line
    return drawBehind { drawLine(color, Offset(0f, 0f), Offset(size.width, 0f), 1.dp.toPx()) }
}

@Composable
private fun Details(data: TaskData, list: LazyListState, modifier: Modifier, sheets: Sheets<FileOver>, past: Boolean, onPast: (Boolean) -> Unit, onComment: (Comment) -> Unit) {
    val task = data.task
    val go = LocalGo.current
    val actions = LocalActions.current
    val colors = LoomisTheme.colors
    val ties = task.canEdit && !data.archived
    val gits by actions.loomis.openTaskGit.collectAsStateWithLifecycle()
    val git = gits[task.id]
    val cut = { tie: Tie -> if (ties && (tie == Tie.Parent || task.canPlan)) ({ other: Task -> actions.send(tie.cut(task, other), "Link to ${other.key} removed", task.id) }) else null }
    fun save(edit: Edit, text: String, change: TaskChange) = actions.send(Call.EditTask(task.id, change), task = task.id, failed = edit::refuse) { edit.saved(text) }
    LazyColumn(modifier.fillMaxWidth(), list, PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = 24.dp)) {
        item("title") {
            val title = rememberEdit(task.title)
            val save = { text: String -> save(title, text, TaskChange.Title(text)) }
            Row(Modifier.padding(start = 4.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                TheKey(task.key)
                Row(Modifier.press({ go.project(task.project.id, TaskView.Board) }, Corners.Small, label = "Open the project").heightIn(min = 40.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
                    Dot(colors.chosen(task.project.color), size = 9.dp)
                    Quiet(if (data.archived) "${task.project.name}, archived" else task.project.name, size = 13.5f)
                }
            }
            Column(Modifier.padding(start = 4.dp, bottom = 6.dp).snug(23f, 1.26f).shakes(actions.refused[task.id])) {
                Editable(title, task.title, "Title", task.canEdit, type(23f, Strong, -0.02f, 1.26f).copy(lineBreak = LineBreak.Heading), oneLine = true, onSave = save)
                NotSaved(title, task.title, save)
            }
        }
        if (data.triage && !data.archived) item("triage") { OnTriage(data) }
        item("properties") { Properties(data) }
        item("act") { Acts(data) }
        linked(Tie.Parent, listOfNotNull(data.parent), go, cut(Tie.Parent))
        linked(Tie.WaitsFor, data.blockedBy, go, cut(Tie.WaitsFor))
        linked(Tie.Blocks, data.blocking, go, cut(Tie.Blocks))
        // A step is a new task.
        val adds = data.options.canLabel && !data.archived
        if (data.subtasks.isNotEmpty() || adds) {
            item("steps") {
                Row(Modifier.padding(start = 4.dp, top = 24.dp, bottom = 10.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                    Heading("Subtasks")
                    val steps = task.subtasks
                    if (steps.total > 0) {
                        val part by animateFloatAsState(steps.done.toFloat() / steps.total, if (LocalReducedMotion.current) snap() else tween(350, easing = Glide))
                        Quiet("${steps.done}/${steps.total}", Modifier.semantics { contentDescription = "${steps.done} of ${steps.total} done" })
                        Box(Modifier.weight(1f).height(5.dp).clip(round(3)).background(colors.track)) {
                            Box(Modifier.fillMaxHeight().fillMaxWidth(part).background(StepGreen, round(3)))
                        }
                    }
                }
            }
            val rows = data.subtasks.size + if (adds) 1 else 0
            itemsIndexed(data.subtasks, key = { _, it -> "step ${it.id}" }) { at, step -> PanelRow(at, rows, moves()) { StepRow(step, Modifier.parted()) } }
            if (adds) item("add") { PanelRow(rows - 1, rows) { AddStep(task, Modifier.parted()) } }
        }
        item("description") {
            Heading("Description", Modifier.padding(start = 4.dp, top = 24.dp, bottom = 10.dp))
            Description(data.description, if (task.canEdit) "Add a description" else "No description", task.canEdit) { edit, text -> save(edit, text, TaskChange.Description(text)) }
        }
        item("facts") { Facts(data) }
        git(git, task, go)
        files(data, sheets)
        item("comments") {
            val said = data.comments.count { !it.deleted }
            val comments = if (said == 0) "Comments" else "Comments $said" + if (data.olderComments) "+" else ""
            Segments(listOf(false to comments, true to "History"), past, onPast, Modifier.padding(top = 24.dp, bottom = 10.dp))
        }
        if (past) {
            if (data.commentsLoaded && data.changes.isEmpty()) item("unchanged") { Quiet("Nothing has changed yet.", size = 14.5f) }
            itemsIndexed(data.changes, key = { at, _ -> "change ${data.changes.size - at}" }) { _, one -> ChangeRow(one, moves()) }
            if (data.olderChanges) item("cut") { Quiet("Older changes are not shown.", Modifier.padding(top = 8.dp)) }
            return@LazyColumn
        }
        if (data.olderComments) {
            item("older") { TextAction("Show older", { actions.send(Call.LoadOlderComments(task.id)) }, Modifier.offset(x = (-12).dp)) }
        }
        if (data.commentsLoaded && data.comments.isEmpty()) item("none") { Quiet("No comments yet.", size = 14.5f) }
        items(threaded(data.comments), key = { it.id }) { CommentRow(it, data.canComment, { onComment(it) }, moves()) }
    }
}

/** Says that the task waits, with the two answers for whoever may give one. */
@Composable
private fun OnTriage(data: TaskData) {
    Column(Modifier.padding(bottom = 14.dp).fillMaxWidth().card().padding(16.dp)) {
        Text("Waits on triage", style = type(16f, Strong, -0.01f))
        Quiet("It is not on the board or in the lists until someone accepts it.", size = 14f)
        if (data.task.canEdit) Decide(data.task, Modifier.padding(top = 9.dp))
    }
}

/** Who changed what, and when. */
@Composable
private fun ChangeRow(one: TaskChanged, modifier: Modifier) {
    val colors = LoomisTheme.colors
    Row(modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.padding(vertical = 8.dp), Arrangement.spacedBy(12.dp)) {
        Avatar(one.who, size = 34.dp)
        Column(Modifier.weight(1f)) {
            Text(
                buildAnnotatedString {
                    withStyle(SpanStyle(colors.text, fontWeight = Strong)) { append(one.name) }
                    append(" ${one.did}")
                },
                color = colors.text2,
                style = type(15f),
            )
            Quiet(moment(one.atMs, LocalHere.current), size = 13f)
        }
    }
}

/** Replies right under what they answer. */
internal fun threaded(comments: List<Comment>): List<Comment> {
    val known = comments.mapTo(HashSet()) { it.id }
    val (replies, roots) = comments.partition { it.parent != null && it.parent in known }
    val byParent = replies.groupBy { it.parent }
    fun under(comment: Comment): List<Comment> = listOf(comment) + byParent[comment.id].orEmpty().flatMap(::under)
    return roots.flatMap(::under)
}

/** The tasks this one is tied to that way. [onCut] takes one of them away. */
private fun LazyListScope.linked(tie: Tie, tasks: List<Task>, go: Go, onCut: ((Task) -> Unit)?) {
    if (tasks.isEmpty()) return
    item(tie.name) { Heading(tie.title, Modifier.padding(top = 24.dp, bottom = 4.dp)) }
    items(tasks, key = { "${tie.name} ${it.id}" }) { task ->
        LinkRow(
            task.title,
            "${task.key}, ${task.state.name.lowercase()}",
            { go.task(task.id) },
            moves().layoutOut(16.dp),
            58.dp,
            end = { if (onCut != null) IconAction(Icons.Close, "Remove the link to ${task.key}", { onCut(task) }, Modifier.offset(x = 14.dp), size = 18.dp) },
        ) { StatusMark(task.state, size = 22.dp) }
    }
}

/** The key of the task, which a press copies. */
@Composable
private fun TheKey(key: String) {
    val phone = LocalPhone.current
    val actions = LocalActions.current
    Row(
        Modifier.press({ phone.copy(key); actions.say("Copied") }, Corners.Small, label = "Copy").heightIn(min = 40.dp),
        Arrangement.spacedBy(5.dp),
        Alignment.CenterVertically,
    ) {
        Text(key, color = LoomisTheme.colors.quiet, fontFamily = mono, style = type(13f))
        Icon(Icons.Copy, null, Modifier.size(14.dp), tint = LoomisTheme.colors.quiet)
    }
}

/** Where the task stands, how much it presses, when it is due and who has it: a press changes each. */
@Composable
private fun Properties(data: TaskData) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val task = data.task
    val done = task.state.category == StatusCategory.Done
    val (due, tint) = task.dueWord(data.today, done)
    val urgent = !done && task.priority == Priority.Urgent
    val late = !done && task.dueGroup == DueGroup.Overdue
    val edit = { field: Field -> { go.open(Over.Edit(task, field)) } }
    FlowRow(Modifier.padding(bottom = 14.dp), Arrangement.spacedBy(8.dp)) {
        Property("Status", task.state.name, task.canEdit, edit(Field.Status)) { StatusMark(task.state, size = 16.dp) }
        Property("Priority", task.priority.label, task.canEdit, edit(Field.Priority), colors.urgent.takeIf { urgent }) { PriorityBars(task.priority, Modifier.size(16.dp)) }
        Property("Due", if (done) task.due?.let { dueDay(it, data.today) } ?: "No date" else due, task.canPlan, edit(Field.Due), if (late) colors.bad else if (!done && task.dueGroup == DueGroup.Today) colors.warn else null) {
            Icon(if (late) Icons.Warning else Icons.Calendar, null, Modifier.size(16.dp), tint = tint)
        }
        Property("Assignee", task.assignee?.first ?: "Nobody", task.canEdit, edit(Field.Assignee)) { Avatar(task.assignee, size = 20.dp, signed = false) }
    }
}

/** One of them. What presses stands on its [tone], in words and with its sign. */
@Composable
private fun Property(name: String, value: String, canEdit: Boolean, onClick: () -> Unit, tone: Tone? = null, mark: @Composable () -> Unit) {
    val colors = LoomisTheme.colors
    val fill by animateColorAsState(tone?.fill ?: colors.card, tween(200))
    val edge by animateColorAsState(tone?.mark?.copy(alpha = 0.35f) ?: colors.edge, tween(200))
    Row(
        Modifier.press(onClick, Corners.Small, canEdit, label = "Change").clearAndSetSemantics {
            contentDescription = "$name: $value"
            role = Role.Button
            if (canEdit) onClick { onClick(); true }
        }.padding(vertical = 4.dp).background(colors.card, Corners.Small).background(fill, Corners.Small).border(1.dp, edge, Corners.Small).heightIn(min = 36.dp).padding(horizontal = 11.dp),
        Arrangement.spacedBy(7.dp),
        Alignment.CenterVertically,
    ) {
        mark()
        Text(value, color = tone?.text ?: colors.text, style = type(14f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** What is done most on a task: its timer, its hours, and that it is finished. */
@Composable
private fun Acts(data: TaskData) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val colors = LoomisTheme.colors
    val task = data.task
    val home by actions.loomis.home.collectAsStateWithLifecycle()
    val timer = home?.timer?.takeIf { it.task == task.id }
    val wasDone = task.state.category == StatusCategory.Done
    val done = actions.finishing[task.id] ?: wasDone
    SignGrid(
        listOfNotNull(
            if (!task.canTrack) null else if (timer != null) {
                GridSign(Icons.Stop, clock(elapsedSeconds(timer.startedMs)), tint = colors.bad.mark, said = "Stop the timer") { actions.stopTimer(timer) }
            } else {
                GridSign(Icons.Play, "Start timer", tint = colors.ok.mark) { actions.startTimer(task.id) }
            },
            if (task.canTrack) GridSign(Icons.Clock, "Log time") { go.logTime(task.id) } else null,
            if (task.canEdit) GridSign(Icons.Link, "Link") { go.open(Over.Link(task, data.parent)) } else null,
            if (task.canEdit) GridSign(if (done) Icons.Refresh else Icons.Check, if (done) "Reopen" else "Done", tint = if (done) colors.text else colors.ok.mark) { actions.toggleDone(task, wasDone) } else null,
        ),
    )
}

/** What is known about the task. What few tasks have waits behind a press until it is set. */
@Composable
private fun Facts(data: TaskData) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val here = LocalHere.current
    val task = data.task
    val edit = { field: Field -> if (task.canEdit) ({ go.open(Over.Edit(task, field)) }) else null }
    val dates = { field: Field -> if (task.canPlan) edit(field) else null }
    val plan = { kind: PlanKind -> if (task.canEdit) ({ go.open(Over.PlanOf(task, kind)) }) else null }
    val (due, tint) = task.dueWord(data.today, false)
    val late = task.dueGroup == DueGroup.Overdue
    val day = task.due?.let { dueAt(it, task.dueMinute, here) }
    var all by rememberSaveable { mutableStateOf(false) }
    Panel("Details", Modifier.padding(top = 24.dp)) {
        FactRow("Assignee", task.assignee?.name ?: "Nobody", edit(Field.Assignee)) { Avatar(task.assignee, size = 24.dp) }
        FactRow("Due", if (late && day != null) "Overdue, ${day.inside}" else day ?: due, dates(Field.Due), if (tint == colors.quiet) colors.text else tint) { FactSign(Icons.Calendar, tint) }
        FactRow("Labels", task.labels.joinToString { it.name }.ifEmpty { "None" }, edit(Field.Labels)) { FactSign(Icons.Tag) }
        FactRow("Time logged", hm(data.loggedMinutes), if (task.canTrack) ({ go.logTime(task.id) }) else null) { FactSign(Icons.Clock) }
        FactRow("Project", task.project.name, { go.open(Over.Facts(task.project)) }) { ProjectMark(task.project) }
        if (all || data.start != null) FactRow("Starts", data.start?.let { dueDay(it, data.today) } ?: "No date", dates(Field.Start)) { FactSign(Icons.Timeline) }
        if (all || task.estimate != null) FactRow("Estimate", points(task.estimate), edit(Field.Points)) { FactSign(Icons.Estimate) }
        if (all || data.sprint != null) FactRow("Sprint", data.sprint?.name ?: "None", if (task.canEdit) ({ go.open(Over.SprintOf(task)) }) else null) { FactSign(Icons.Sprint) }
        if (all || data.milestone != null) FactRow("Milestone", data.milestone?.name ?: "None", plan(PlanKind.Milestone)) { FactSign(Icons.Milestone) }
        if (all || data.release != null) FactRow("Release", data.release?.name ?: "None", plan(PlanKind.Release)) { FactSign(Icons.Release) }
        if (all) FactRow("Type", data.kind.name, edit(Field.Kind)) { FactSign(Icons.Tasks) }
        SheetRow(if (all) "Show less" else "Start, estimate, sprint and more", color = colors.link) { all = !all }
    }
}

/** A step is a task of its own: the box finishes it, its words open it. */
@Composable
private fun StepRow(step: Task, modifier: Modifier) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val colors = LoomisTheme.colors
    val wasDone = step.state.category == StatusCategory.Done
    val done = actions.finishing[step.id] ?: wasDone
    Row(modifier.fillMaxWidth().shakes(actions.refused[step.id]).height(IntrinsicSize.Min), verticalAlignment = Alignment.CenterVertically) {
        Box(
            Modifier.press({ actions.toggleDone(step, wasDone) }, enabled = step.canEdit, role = Role.Checkbox).semantics {
                contentDescription = "Mark ${step.title} done"
                toggleableState = ToggleableState(done)
            }.width(WORDS).fillMaxHeight().heightIn(min = 50.dp),
            Alignment.Center,
        ) { Tick(done) }
        Box(
            Modifier.weight(1f).tap({ go.task(step.id) }, label = "Open", onHold = { go.open(Over.Menu(step)) }).heightIn(min = 50.dp).padding(top = 8.dp, end = 14.dp, bottom = 8.dp),
            Alignment.CenterStart,
        ) { Text(step.title, color = if (done) colors.quiet else colors.text, style = type(15.5f), textDecoration = if (done) TextDecoration.LineThrough else null) }
    }
}

/** Writes the next step where it will stand; the field stays open for the one after. */
@Composable
private fun AddStep(task: Task, modifier: Modifier) {
    val colors = LoomisTheme.colors
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    var text by rememberSaveable { mutableStateOf("") }
    Row(modifier.fillMaxWidth().heightIn(min = 50.dp).padding(end = 14.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.width(WORDS), Alignment.Center) { Icon(Icons.Plus, null, Modifier.size(20.dp), tint = colors.quiet) }
        Plain(text, { text = it }, "Add a subtask", type(15f), Modifier.weight(1f).padding(vertical = 12.dp), onDone = {
            val step = text.trim()
            if (step.isNotEmpty() && !sending.busy) {
                text = ""
                sending.send(Call.CreateTask(task.project.id, step, parent = task.id), failed = { if (text.isEmpty()) text = step }) { haptics.confirm() }
            }
        })
    }
}

/** Reads as finished text; a tap turns it into the text as typed. */
@Composable
private fun Description(value: String, hint: String, canEdit: Boolean, onSave: (Edit, String) -> Unit) {
    val edit = rememberEdit(value)
    val save = { text: String -> onSave(edit, text) }
    var editing by rememberSaveable { mutableStateOf(false) }
    val colors = LoomisTheme.colors
    val style = type(15.5f, line = 1.55f)
    Column(Modifier.fillMaxWidth().card().padding(horizontal = 16.dp, vertical = 4.dp)) {
        if (editing) {
            val focus = remember { FocusRequester() }
            LaunchedEffect(Unit) { focus.requestFocus() }
            Editable(edit, value, hint, true, style, Modifier.focusRequester(focus), onLeft = { editing = false }, onSave = save)
        } else {
            val shown = edit.typed
            Text(
                if (shown.isBlank()) AnnotatedString(hint) else marked(shown),
                Modifier.fillMaxWidth().then(if (canEdit) Modifier.tap({ editing = true }, Corners.Small, label = "Edit description") else Modifier).heightIn(min = 48.dp).padding(vertical = 10.dp),
                if (shown.isBlank()) colors.quiet else colors.text2,
                style = style,
            )
            NotSaved(edit, value, save)
        }
    }
}

/** A refused edit keeps its words, says so, and offers both ways out. */
@Composable
private fun NotSaved(edit: Edit, value: String, onSave: (String) -> Unit) {
    var asking by rememberSaveable { mutableStateOf(false) }
    if (!edit.refused) return
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text("Not saved", Modifier.weight(1f), LoomisTheme.colors.bad.text, style = type(14f, Medium))
        TextAction("Discard", { asking = true })
        TextAction("Try again", { onSave(edit.typed.trim()) })
    }
    if (asking) Confirm("Discard what you wrote?", "It was not saved, and it cannot be brought back.", "Discard", { edit.discard(value) }, { asking = false })
}

/** Text that is edited where it stands; it saves when the person leaves it. */
@Composable
private fun Editable(
    edit: Edit,
    value: String,
    hint: String,
    enabled: Boolean,
    style: TextStyle,
    modifier: Modifier = Modifier,
    oneLine: Boolean = false,
    onLeft: () -> Unit = {},
    onSave: (String) -> Unit,
) {
    val focus = LocalFocusManager.current
    val colors = LoomisTheme.colors
    var editing by remember { mutableStateOf(false) }
    val leave by rememberUpdatedState { edit.left(value, needs = oneLine)?.let(onSave) }
    // Also when the app goes to the back, where Android may end it.
    LifecycleStartEffect(Unit) { onStopOrDispose { if (editing) leave() } }
    BasicTextField(
        edit.words,
        modifier.fillMaxWidth().heightIn(min = if (enabled) 48.dp else 0.dp).onFocusChanged {
            if (editing && !it.isFocused) {
                leave()
                onLeft()
            }
            editing = it.isFocused
        }.onPreviewKeyEvent {
            val done = oneLine && it.key == Key.Enter
            if (done && it.type == KeyEventType.KeyDown) focus.clearFocus()
            done
        }.semantics { contentDescription = hint }.padding(vertical = 4.dp),
        enabled = enabled,
        inputTransformation = if (oneLine) NoBreaks else null,
        textStyle = style.copy(color = colors.text),
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, imeAction = if (oneLine) ImeAction.Done else ImeAction.Default),
        onKeyboardAction = if (oneLine) KeyboardActionHandler { focus.clearFocus() } else null,
        cursorBrush = SolidColor(colors.accent),
        decorator = { field ->
            Box(contentAlignment = Alignment.CenterStart) {
                if (edit.typed.isEmpty()) Text(hint, color = colors.quiet, style = style)
                field()
            }
        },
    )
}

/** A title may wrap but holds no line breaks. */
private val NoBreaks = InputTransformation {
    val text = asCharSequence()
    if ('\n' in text) replace(0, length, text.toString().replace('\n', ' '))
}

@Composable
private fun CommentRow(comment: Comment, canComment: Boolean, onAbout: () -> Unit, modifier: Modifier) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    Row(
        modifier.fillMaxWidth().padding(start = if (comment.parent != null) 40.dp else 0.dp)
            .then(if (canComment && !comment.deleted) Modifier.tap(onAbout, Corners.Control, label = "Reply or react", onHold = onAbout) else Modifier)
            .padding(vertical = 9.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Avatar(comment.author, size = 34.dp)
        Column(Modifier.weight(1f)) {
            Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                Text(comment.author?.first ?: "Former member", Modifier.weight(1f, fill = false).alignByBaseline(), maxLines = 1, overflow = TextOverflow.Ellipsis, style = type(14f, Strong))
                Quiet(moment(comment.createdMs, LocalHere.current) + if (comment.edited && !comment.deleted) ", edited" else "", Modifier.alignByBaseline(), 12.5f)
            }
            Text(
                if (comment.deleted) AnnotatedString("This comment was removed") else marked(comment.body),
                Modifier.padding(top = 2.dp),
                if (comment.deleted) colors.quiet else colors.text2,
                style = type(15f),
            )
            if (comment.reactions.isNotEmpty() && !comment.deleted) {
                FlowRow(Modifier.padding(top = 6.dp), Arrangement.spacedBy(5.dp), Arrangement.spacedBy(5.dp)) {
                    comment.reactions.forEach { seen ->
                        key(seen.reaction) {
                            EmojiPill(seen.emoji, seen.count, seen.mine, canComment) {
                                haptics.toggle(!seen.mine)
                                actions.send(Call.React(comment.id, seen.reaction, !seen.mine))
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun CommentSheet(comment: Comment, onReply: () -> Unit, onEdit: () -> Unit, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val phone = LocalPhone.current
    var asking by rememberSaveable { mutableStateOf(false) }
    if (asking) return Confirm("Delete this comment?", "Nobody can read it any more.", "Delete", { actions.send(Call.DeleteComment(comment.id), "Comment deleted") }, onClosed)
    Sheet("${comment.author?.first ?: "Former member"}, ${moment(comment.createdMs, LocalHere.current).inside}", onClosed) { close ->
        val mine = Reaction.entries.associateWith { reaction -> comment.reactions.any { it.reaction == reaction && it.mine } }
        EmojiRow(mine.map { (reaction, on) -> reaction.emoji to on }) { emoji ->
            val reaction = Reaction.entries.first { it.emoji == emoji }
            val on = mine[reaction] != true
            haptics.toggle(on)
            actions.send(Call.React(comment.id, reaction, on))
            close()
        }
        SheetRows {
            SheetRow("Reply") { close(); onReply() }
            SheetRow("Copy text") {
                close()
                phone.copy(comment.body)
                actions.say("Copied")
            }
            if (comment.canEdit) SheetRow("Edit") { close(); onEdit() }
            if (comment.canDelete) SheetRow("Delete", color = LoomisTheme.colors.bad.text) { asking = true }
        }
    }
}
