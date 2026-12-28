package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.Spot
import com.loomis.mobile.ui.model.ChannelKind
import com.loomis.mobile.ui.model.Chat
import com.loomis.mobile.ui.model.Colleague
import com.loomis.mobile.ui.model.InboxItem
import com.loomis.mobile.ui.model.InboxKind
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.WeekApproval
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Dot
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Group
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Letters
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.among
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.line
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.parts.weekSpan
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.builtins.serializer

/** What one is told in activity: "Rohan mentioned you". */
internal val InboxItem.said: String
    get() {
        val who = actor?.first ?: "Someone"
        return when (kind) {
            InboxKind.Mention, InboxKind.Named -> "$who mentioned you"
            InboxKind.Assigned -> "$who assigned you a task"
            InboxKind.Answered -> "$who replied to you"
            InboxKind.Shouted -> "$who wrote to you and others"
            InboxKind.Called -> "Missed call from $who"
            InboxKind.Commented -> "$who commented on ${task?.key}"
            InboxKind.Moved -> "$who moved ${task?.key} to ${task?.state?.name}"
            InboxKind.PullOpened -> "Pull request opened for ${task?.key}"
            InboxKind.PullMerged -> "Pull request merged for ${task?.key}"
            InboxKind.PullClosed -> "Pull request closed for ${task?.key}"
            InboxKind.WeekSent -> "$who sent a week for approval"
            InboxKind.WeekApproved -> "$who approved your week"
            InboxKind.WeekReturned -> "$who sent back your week"
        }
    }

/** The words themselves, or else what they are about. */
internal fun InboxItem.about(today: Int): String {
    if (text.isNotEmpty()) return text
    if (week == null) return task?.title.orEmpty()
    val now = when (week.approval) {
        WeekApproval.Sent -> "waits for you"
        WeekApproval.Approved -> "approved"
        WeekApproval.Returned -> "sent back"
        WeekApproval.Open -> "taken back"
    }
    val span = weekSpan(week.monday, today)
    return if (kind == InboxKind.WeekSent) "$span, $now" else span
}

internal fun InboxItem.open(go: Go, actions: Actions) {
    if (!read) actions.send(Call.ReadInbox(listOf(id), true))
    when {
        message != null -> go.chat(message.channel, message.thread, message.message)
        task != null -> go.task(task.id)
        kind == InboxKind.WeekSent -> go.spot(Spot.Approvals)
        else -> go.spot(Spot.Timesheet, week?.monday)
    }
}

/** Who one can write to, and what happened meanwhile. */
@Composable
internal fun ChatsScreen(place: Place) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val session = LocalSession.current
    val here = LocalHere.current
    val calling = LocalCalling.current
    val activity = place.activity
    Watch(if (activity) Screen.Inbox else Screen.Chats)
    val chats by actions.loomis.chats.collectAsStateWithLifecycle()
    val inbox by actions.loomis.inbox.collectAsStateWithLifecycle()
    TabPage("Chat", loaded = session.loaded, fresh = activity) {
        item("views") {
            Segments(
                listOf(false to "Messages", true to if (session.unread > 0) "Activity ${session.unread}" else "Activity"),
                activity,
                { place.activity = it },
                Modifier.padding(start = 20.dp, end = 20.dp, bottom = 18.dp),
            )
        }
        if (activity) {
            val data = inbox
            if (data == null) {
                item("wait") { Skeleton() }
                return@TabPage
            }
            if (data.items.isEmpty()) item("none") { Message(Icons.Bell, "Nothing new", "What happens on your tasks, messages and timesheets shows up here.") }
            items(data.items, key = { it.id }) { item ->
                ActivityRow(item, moment(item.createdMs, here), here.today, { item.open(go, actions) }, moves()) {
                    actions.send(Call.ReadInbox(listOf(item.id), !item.read), if (item.read) "Marked as unread" else "Marked as read")
                }
            }
            if (data.unread > 0) {
                item("read") {
                    WideButton(
                        "Mark all as read",
                        { actions.send(Call.ReadInbox(data.items.filter { !it.read }.map { it.id }, true), "All read") },
                        Modifier.padding(start = 20.dp, end = 20.dp, top = 18.dp),
                    )
                }
            }
            return@TabPage
        }
        val data = chats
        if (data == null) {
            item("wait") { Skeleton() }
            return@TabPage
        }
        if (data.saved > 0) {
            item("saved") {
                val warn = LoomisTheme.colors.warn
                LinkRow("Saved for later", count(data.saved, "message"), { go.open(Over.Saved) }) {
                    Box(Modifier.size(48.dp).background(warn.fill, round(16)), Alignment.Center) { Icon(Icons.Keep, null, Modifier.size(21.dp), tint = warn.text) }
                }
            }
        }
        if (data.chats.isEmpty()) {
            item("none") { Message(Icons.Chat, "No messages yet", "Write to someone on your team.", action = "New message") { go.open(Over.People) } }
        }
        items(data.chats, key = { it.id }) { chat ->
            ChatRow(chat, here, { if (!chat.voice) go.chat(chat.id) else if (calling.own.value?.channel == chat.id) go.call() else go.open(Over.Join(chat.id)) }, moves())
        }
    }
}

/** A person, or the sign of a channel in the colour of who can read it. */
@Composable
internal fun ChatMark(chat: Chat, size: Dp) {
    val colors = LoomisTheme.colors
    val person = chat.person
    if (person == null) {
        val tone = when (chat.kind) {
            ChannelKind.Public -> colors.info
            ChannelKind.Private -> colors.warn
            ChannelKind.Client -> colors.ok
            ChannelKind.Direct -> colors.neutral
        }
        if (chat.voice) {
            Box(Modifier.size(size).background(tone.fill, round(if (size > 40.dp) 16 else 12)), Alignment.Center) { Icon(Icons.Sound, null, Modifier.size(size * 0.46f), tint = tone.text) }
            return
        }
        Letters("#", tone.fill, tone.text, size = size, shape = round(if (size > 40.dp) 16 else 12), scale = 0.44f)
        return
    }
    Avatar(person, size = size)
}

@Composable
private fun ChatRow(chat: Chat, here: Here, onOpen: () -> Unit, modifier: Modifier) {
    val colors = LoomisTheme.colors
    val new = chat.unread > 0
    val states = listOfNotNull(chat.status?.line(here), "Muted".takeIf { chat.quiet }, "Not sent yet".takeIf { chat.draft }, "In the call: ${chat.inCall.joinToString { it.first }}".takeIf { chat.inCall.isNotEmpty() })
    Row(
        modifier.fillMaxWidth().tap(onOpen).semantics { if (states.isNotEmpty()) stateDescription = states.joinToString() }.heightIn(min = 76.dp).padding(horizontal = 20.dp, vertical = 10.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        ChatMark(chat, 48.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    chat.name,
                    Modifier.weight(1f).alignByBaseline(),
                    style = type(16f, if (new) Strong else Medium, -0.01f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                chat.last?.let { Quiet(moment(it.createdMs, here), Modifier.alignByBaseline(), 12.5f) }
            }
            Row(Modifier.heightIn(min = 22.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                val last = chat.last
                val by = when {
                    last == null -> ""
                    last.mine -> "You: "
                    chat.person != null -> ""
                    else -> "${last.author.substringBefore(' ')}: "
                }
                Text(
                    by + (last?.text ?: chat.topic.ifEmpty { if (chat.voice) "Voice channel" else "No messages yet" }),
                    Modifier.weight(1f),
                    if (new) colors.text else colors.quiet,
                    style = type(14f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (chat.inCall.isNotEmpty()) Faces(chat.inCall)
                if (chat.draft) Icon(Icons.Pencil, null, Modifier.size(16.dp), tint = colors.accent)
                if (chat.quiet) Icon(Icons.Mute, null, Modifier.size(16.dp), tint = colors.quiet)
                if (new) {
                    Box(
                        Modifier.semantics { contentDescription = "${chat.unread} unread" }.background(colors.accent, CircleShape).defaultMinSize(22.dp, 22.dp).padding(horizontal = 6.dp),
                        Alignment.Center,
                    ) { Text(if (chat.unread > 99) "99+" else "${chat.unread}", Modifier.clearAndSetSemantics { }, colors.ground, style = type(12f, Strong), maxLines = 1) }
                }
            }
        }
    }
}

/** Who is in the call, as many as fit. */
@Composable
private fun Faces(people: List<Person>) {
    val ok = LoomisTheme.colors.ok
    Row(
        Modifier.background(ok.fill, CircleShape).padding(start = 7.dp, end = 3.dp, top = 3.dp, bottom = 3.dp).clearAndSetSemantics { },
        Arrangement.spacedBy(3.dp),
        Alignment.CenterVertically,
    ) {
        Icon(Icons.Phone, null, Modifier.size(12.dp), tint = ok.text)
        people.take(FACES).forEach { Avatar(it, size = 20.dp) }
        if (people.size > FACES) Text("+${people.size - FACES}", Modifier.padding(end = 4.dp), ok.text, style = type(12f, Strong), maxLines = 1)
    }
}

private const val FACES = 3

@Composable
private fun ActivityRow(item: InboxItem, at: String, today: Int, onOpen: () -> Unit, modifier: Modifier, onHold: () -> Unit) {
    Row(
        modifier.fillMaxWidth().tap(onOpen, holdLabel = if (item.read) "Mark as unread" else "Mark as read", onHold = onHold)
            .semantics { if (!item.read) stateDescription = "New" }
            .heightIn(min = 72.dp).padding(horizontal = 20.dp, vertical = 11.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        if (item.actor == null && item.kind.name.startsWith("Pull")) {
            val colors = LoomisTheme.colors
            Box(Modifier.size(42.dp).background(colors.track, CircleShape), Alignment.Center) { Icon(Icons.GitHub, null, Modifier.size(21.dp), tint = colors.text2) }
        } else {
            Avatar(item.actor, size = 42.dp)
        }
        Column(Modifier.weight(1f)) {
            Text(item.said, style = type(15f, if (item.read) Medium else Strong), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(item.about(today).replace('\n', ' '), color = LoomisTheme.colors.quiet, style = type(13.5f), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Quiet(at, size = 12.5f)
            if (!item.read) Dot(LoomisTheme.colors.accent, size = 8.dp)
        }
    }
}

/** "Designer · Away". */
internal fun Colleague.about(here: Here): String = listOf(role, status.line(here)).filter { it.isNotEmpty() }.joinToString(" · ")

/** Someone to write to, or a new channel for more than one. */
@Composable
internal fun PeopleSheet(onClosed: () -> Unit) {
    Watch(Screen.Chats)
    val go = LocalGo.current
    val actions = LocalActions.current
    val data by actions.loomis.chats.collectAsStateWithLifecycle()
    val here = LocalHere.current
    val people = data?.people.orEmpty().map { Option<String?>(it.person.id, it.person.name, it.about(here)) { Avatar(it.person, size = 36.dp) } }
    val info = LoomisTheme.colors.info
    val channel = Option<String?>(null, "New channel", "Talk with several people") { Letters("#", info.fill, info.text, shape = Corners.Small, scale = 0.44f) }
    Picker("Message someone", if (data?.canCreate == true) people + channel else people, emptySet(), { user ->
        if (user == null) go.open(Over.NewChannel) else openDirect(user, go, actions)
    }, onClosed)
}

internal fun openDirect(user: String, go: Go, actions: Actions) =
    actions.send(Call.OpenDirect(user)) { reply -> reply.read(String.serializer())?.let { go.chat(it) } }

/** What a channel's name may hold; the core says the rest. */
internal fun channelText(typed: String): String = typed.lowercase().replace(' ', '-').filter { it.isLetterOrDigit() || it == '-' || it == '_' }.take(80)

@Composable
internal fun ChannelSheet(onClosed: () -> Unit) {
    Watch(Screen.Chats)
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val data by actions.loomis.chats.collectAsStateWithLifecycle()
    var name by rememberSaveable { mutableStateOf("") }
    var private by rememberSaveable { mutableStateOf(false) }
    var voice by rememberSaveable { mutableStateOf(false) }
    var members by remember { mutableStateOf(emptySet<String>()) }
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    Sheet("New channel", onClosed) { close ->
        fun create() {
            if (name.isBlank()) return actions.refuse("Give the channel a name first")
            sending.send(Call.CreateChannel(name, private, members.toList(), voice)) { reply ->
                haptics.confirm()
                close()
                reply.read(String.serializer())?.let { go.chat(it) }
            }
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
        Form({ MainButton("Create channel", ::create, enabled = !sending.busy) }) {
            Plain(name, { name = channelText(it) }, "What is it about?", type(22f, Medium, -0.02f), Modifier.focusRequester(focus), onDone = ::create)
            Group("Who is in it") {
                val people = data?.people.orEmpty().map { it.person }
                people.forEach { person ->
                    val on = person.id in members
                    ChipButton(person.among(people), on, { members = if (on) members - person.id else members + person.id })
                }
            }
            Column(Modifier.layoutOut(12.dp)) {
                if (data?.voice == true) {
                    SheetRow("Voice channel", "For calls, with a chat beside them", turned = voice) {
                        haptics.toggle(!voice)
                        voice = !voice
                    }
                }
                SheetRow("Private", "Only the people in it can find and read it", turned = private) {
                    haptics.toggle(!private)
                    private = !private
                }
            }
        }
    }
}

/** Sends a task where people talk. */
@Composable
internal fun ShareSheet(task: Task, onClosed: () -> Unit) {
    Watch(Screen.Chats)
    val actions = LocalActions.current
    val data by actions.loomis.chats.collectAsStateWithLifecycle()
    val chats = data?.chats.orEmpty()
    Picker(
        "Share with",
        chats.map { Option(it.id, it.name, if (it.kind == ChannelKind.Client) "A client can see this" else null) { ChatMark(it, 36.dp) } },
        emptySet(),
        { id -> actions.send(Call.SendMessage(id, text = "", task = task.id), "Shared with ${chats.find { it.id == id }?.name}") },
        onClosed,
    )
}
