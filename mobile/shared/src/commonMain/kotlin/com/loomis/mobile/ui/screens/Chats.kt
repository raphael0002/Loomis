package com.loomis.mobile.ui.screens

import androidx.compose.animation.core.animateFloatAsState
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
import androidx.compose.foundation.lazy.itemsIndexed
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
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
import com.loomis.mobile.ui.model.ChatsData
import com.loomis.mobile.ui.model.Colleague
import com.loomis.mobile.ui.model.InboxItem
import com.loomis.mobile.ui.model.InboxKind
import com.loomis.mobile.ui.model.Kin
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
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Letters
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Named
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.among
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.line
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.weekSpan
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.moving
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
            InboxKind.Reminded -> "Your reminder"
            InboxKind.Commented -> "$who commented on ${task?.key}"
            InboxKind.Moved -> "$who moved ${task?.key} to ${task?.state?.name}"
            InboxKind.PullOpened -> "Pull request opened for ${task?.key}"
            InboxKind.PullMerged -> "Pull request merged for ${task?.key}"
            InboxKind.PullClosed -> "Pull request closed for ${task?.key}"
            InboxKind.WeekSent -> "$who sent a week for approval"
            InboxKind.WeekApproved -> "$who approved your week"
            InboxKind.WeekReturned -> "$who sent back your week"
            InboxKind.Renewal -> renewal?.let { "${it.name} renews on ${shortDay(it.day, it.day)}" } ?: "Something renews soon"
            InboxKind.Unknown -> if (actor == null) "Something new" else "Something new from $who"
        }
    }

/** The words themselves, or else what they are about. */
internal fun InboxItem.about(today: Int): String {
    if (text.isNotEmpty()) return text
    if (renewal != null) return renewal.project.name
    if (kind == InboxKind.Unknown) return "Update Loomis to see what it is"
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
        renewal != null -> go.subscriptions(renewal.project.id)
        kind == InboxKind.Unknown -> Unit
        kind == InboxKind.WeekSent -> go.spot(Spot.Approvals)
        else -> go.spot(Spot.Timesheet, week?.monday)
    }
}

/** The channels and people one can write to. */
@Composable
internal fun ChatsScreen() {
    val go = LocalGo.current
    val actions = LocalActions.current
    val session = LocalSession.current
    val here = LocalHere.current
    val calling = LocalCalling.current
    var fresh by rememberSaveable { mutableStateOf(false) }
    // By the names of the parts and the ids of the groups.
    var folded by rememberSaveable { mutableStateOf(emptyList<String>()) }
    val sheets = remember { Sheets<ChatsOver>() }
    Watch(Screen.Chats)
    val chats by actions.loomis.chats.collectAsStateWithLifecycle()
    val news = chats?.chats.orEmpty().filter { it.unread > 0 }
    TabPage("Chat", loaded = session.loaded, end = { ChatWays(chats) }) {
        item("views") {
            Row(Modifier.arrives().padding(start = 16.dp, end = 16.dp, bottom = 8.dp), Arrangement.spacedBy(8.dp)) {
                ChipButton("All", !fresh, { fresh = false })
                ChipButton("Unread", fresh, { fresh = true }, count = news.size.takeIf { it > 0 })
            }
        }
        val data = chats
        if (data == null) {
            item("wait") { Skeleton() }
            return@TabPage
        }
        val sort = { chat: Chat -> { sheets.show(ChatsOver.Place(chat)) }.takeIf { chat.joined } }
        val open = { chat: Chat ->
            if (!chat.voice) go.chat(chat.id) else if (calling.own.value?.channel == chat.id) go.call() else go.open(Over.Join(chat.id))
        }
        if (fresh) {
            if (news.isEmpty()) item("read") { Message(Icons.Check, "All read", "New messages show up here until you read them.") }
            items(news, key = { it.id }) { chat -> ChatRow(chat, here, { open(chat) }, moves(), sort(chat)) }
            return@TabPage
        }
        if (data.chats.isEmpty()) {
            item("none") { Message(Icons.Chat, "No messages yet", "Write to someone on your team.", action = "New message") { go.open(Over.People) } }
        }
        data.groups.forEach { group ->
            val chats = group.of(data.chats)
            val key = "group ${group.id}"
            val shut = key in folded
            item(key) {
                val more = PartEnd(Icons.More, "About ${group.name}") { sheets.show(ChatsOver.Group(group)) }.takeIf { group.id != null }
                PartHead(group.name, shut, chats.sumOf { it.unread }, { folded = if (shut) folded - key else folded + key }, more, moves())
            }
            if (!shut && chats.isEmpty()) item("$key empty") { Quiet("Hold a channel to move it here.", moves().padding(horizontal = 16.dp, vertical = 8.dp), 14f) }
            if (!shut) items(chats, key = { it.id }) { chat -> ChatRow(chat, here, { open(chat) }, moves(), sort(chat)) }
        }
        Part.entries.forEach { part ->
            if (data.chats.within(part).isEmpty()) return@forEach
            val chats = data.chats.outside(data.groups).within(part)
            val shut = part.name in folded
            item(part.name) {
                val add = if (part == Part.Direct) Over.People else Over.NewChannel.takeIf { data.canCreate }
                val end = add?.let { over -> PartEnd(Icons.Plus, if (part == Part.Direct) "New message" else "New channel") { go.open(over) } }
                PartHead(part.title, shut, chats.sumOf { it.unread }, { folded = if (shut) folded - part.name else folded + part.name }, end, moves())
            }
            if (!shut) items(chats, key = { it.id }) { chat -> ChatRow(chat, here, { open(chat) }, moves(), sort(chat)) }
        }
    }
    key(sheets.open) {
        when (val sheet = sheets.open) {
            null -> Unit
            is ChatsOver.Place -> PlaceSheet(sheet.chat, sheets::closed)
            is ChatsOver.Group -> GroupSheet(sheet.group, sheets::closed)
        }
    }
}

private sealed interface ChatsOver {
    data class Place(val chat: Chat) : ChatsOver
    data class Group(val group: Kin) : ChatsOver
}

/** What is kept from the chats, beside their name: messages to look for, those saved for later, and what was decided. */
@Composable
private fun ChatWays(data: ChatsData?) {
    val go = LocalGo.current
    val kept = (data?.saved ?: 0) + (data?.waiting ?: 0)
    HeadAction(Icons.Search, "Search messages", { go.hunt() })
    HeadAction(Icons.Keep, if (kept == 0) "Saved for later" else "Saved for later, ${count(kept, "message")}", { go.open(Over.Saved) })
    HeadAction(Icons.Decision, "Decisions, from every channel", go::decisions)
}

internal fun numbered(name: String, count: Int) = if (count > 0) "$name $count" else name

/** The parts of the list, as the desktop has them. */
internal enum class Part(val title: String) { Channels("Channels"), Voice("Voice"), Direct("Direct messages") }

/** What stands in a part: channels by name, people by who wrote last. */
internal fun List<Chat>.within(part: Part): List<Chat> {
    val own = filter { it.part == part }
    return if (part == Part.Direct) own else own.sortedBy { it.name.lowercase() }
}

private val Chat.part get() = if (kind == ChannelKind.Direct) Part.Direct else if (voice) Part.Voice else Part.Channels

/** What stands beside the name of a part. */
private class PartEnd(val icon: ImageVector, val label: String, val act: () -> Unit)

/** The name of a part, which folds it, with a way to make another of its kind or to change it. */
@Composable
private fun PartHead(title: String, shut: Boolean, unread: Int, onFold: () -> Unit, end: PartEnd?, modifier: Modifier) {
    val colors = LoomisTheme.colors
    val haptics = LocalHaptics.current
    val turn by animateFloatAsState(if (shut) -90f else 0f, moving.fastSpatialSpec())
    Row(modifier.fillMaxWidth().padding(start = 8.dp, end = 8.dp, top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).tap({ haptics.tick(); onFold() }, Corners.Control, label = if (shut) "Show" else "Fold").semantics {
                heading()
                stateDescription = listOfNotNull(if (shut) "Folded" else "Open", "$unread unread".takeIf { shut && unread > 0 }).joinToString()
            }.heightIn(min = 48.dp).padding(horizontal = 12.dp),
            Arrangement.spacedBy(6.dp),
            Alignment.CenterVertically,
        ) {
            Text(title, Modifier.weight(1f, fill = false), colors.quiet, style = type(14f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(Icons.Down, null, Modifier.size(15.dp).graphicsLayer { rotationZ = turn }, tint = colors.quiet)
            if (shut && unread > 0) UnreadMark(unread)
        }
        if (end != null) IconAction(end.icon, end.label, end.act, size = 19.dp, tint = colors.quiet)
    }
}

/** A bare sign that takes the room of a face, so that all names stand in one column. */
@Composable
private fun Mark(icon: ImageVector, size: Dp, tint: Color = LoomisTheme.colors.text2) =
    Box(Modifier.size(size), Alignment.Center) { Icon(icon, null, Modifier.size(24.dp), tint = tint) }

@Composable
private fun UnreadMark(count: Int) {
    val colors = LoomisTheme.colors
    Box(
        Modifier.semantics { contentDescription = "$count unread" }.background(colors.accent, CircleShape).defaultMinSize(22.dp, 22.dp).padding(horizontal = 6.dp),
        Alignment.Center,
    ) { Text(if (count > 99) "99+" else "$count", Modifier.clearAndSetSemantics { }, colors.ground, style = type(12f, Strong), maxLines = 1) }
}

/** A person, or the sign of a channel: one to talk in, a closed one, or an open one. One that a client reads stands out. */
@Composable
internal fun ChatMark(chat: Chat, size: Dp) {
    val person = chat.person
    if (person != null) return Avatar(person, size = size)
    val icon = if (chat.voice) Icons.Sound else if (chat.kind == ChannelKind.Private) Icons.Lock else Icons.Hash
    val colors = LoomisTheme.colors
    Mark(icon, size, if (chat.kind == ChannelKind.Client) colors.warn.text else if (chat.inCall.isNotEmpty()) colors.ok.text else colors.text2)
}

@Composable
private fun ChatRow(chat: Chat, here: Here, onOpen: () -> Unit, modifier: Modifier, onHold: (() -> Unit)?) {
    val colors = LoomisTheme.colors
    val new = chat.unread > 0
    val states = listOfNotNull(chat.status?.line(here), "Muted".takeIf { chat.quiet }, "Not sent yet".takeIf { chat.draft }, "In the call: ${chat.inCall.joinToString { it.first }}".takeIf { chat.inCall.isNotEmpty() })
    Row(
        modifier.fillMaxWidth().tap(onOpen, holdLabel = "Move it in the list", onHold = onHold).semantics { if (states.isNotEmpty()) stateDescription = states.joinToString() }.heightIn(min = 64.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        ChatMark(chat, 44.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    chat.name,
                    Modifier.weight(1f).alignByBaseline(),
                    style = type(16f, if (new) Strong else Medium, -0.01f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                chat.last?.takeIf { !chat.voice }?.let { Quiet(moment(it.createdMs, here), Modifier.alignByBaseline(), 12.5f) }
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
                    when {
                        chat.voice -> chat.inCall.present()
                        last != null -> by + last.text
                        else -> chat.topic.ifEmpty { "No messages yet" }
                    },
                    Modifier.weight(1f),
                    if (new) colors.text else colors.quiet,
                    style = type(14f),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (chat.inCall.isNotEmpty() && !chat.voice) Faces(chat.inCall)
                if (chat.draft) Icon(Icons.Pencil, null, Modifier.size(16.dp), tint = colors.accent)
                if (chat.quiet) Icon(Icons.Mute, null, Modifier.size(16.dp), tint = colors.quiet)
                if (new) UnreadMark(chat.unread)
            }
        }
        if (chat.voice && chat.inCall.isNotEmpty()) WayIn(chat)
    }
}

/** Who is in a voice channel: "Rohan, Asha and 2 more". */
internal fun List<Person>.present(): String {
    val more = size - PRESENT
    return if (isEmpty()) "Nobody is in it" else take(PRESENT).joinToString { it.first } + if (more > 0) " and $more more" else ""
}

private const val PRESENT = 3

/** Says that a press leads into the call, or back to it. */
@Composable
private fun WayIn(chat: Chat) {
    val ok = LoomisTheme.colors.ok
    val own by LocalCalling.current.own.collectAsStateWithLifecycle()
    Row(
        Modifier.background(ok.fill, CircleShape).heightIn(min = 34.dp).padding(horizontal = 13.dp).clearAndSetSemantics { },
        Arrangement.spacedBy(6.dp),
        Alignment.CenterVertically,
    ) {
        Icon(Icons.Phone, null, Modifier.size(14.dp), tint = ok.text)
        Text(if (own?.channel == chat.id) "Open" else "Join", color = ok.text, style = type(13.5f, Strong), maxLines = 1)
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

/** What happened on this person's tasks, messages and weeks. Hold one to mark it read or unread. */
@Composable
internal fun NewsPage() {
    Watch(Screen.Inbox)
    val go = LocalGo.current
    val actions = LocalActions.current
    val here = LocalHere.current
    val inbox by actions.loomis.inbox.collectAsStateWithLifecycle()
    var fresh by rememberSaveable { mutableStateOf(false) }
    val data = inbox
    val unread = data?.unread ?: 0
    Floating(null, null) {
        SetupPage("Notifications", ready = data != null, end = {
            if (data != null && unread > 0) TextAction("Mark all read", { actions.send(Call.ReadInbox(data.items.filter { !it.read }.map { it.id }, true), "All read") })
        }) {
            if (data == null) return@SetupPage
            if (data.items.isEmpty()) {
                item("none") { Message(Icons.Bell, "Nothing new", "What happens on your tasks, messages and timesheets shows up here.") }
                return@SetupPage
            }
            item("views") {
                Row(Modifier.arrives().padding(bottom = 12.dp), Arrangement.spacedBy(8.dp)) {
                    ChipButton("All", !fresh, { fresh = false })
                    ChipButton("Unread", fresh, { fresh = true }, count = unread.takeIf { it > 0 })
                }
            }
            val shown = if (fresh) data.items.filter { !it.read } else data.items
            if (shown.isEmpty()) item("read") { Message(Icons.Approve, "All read", "What is new shows up here until you read it.", tone = LoomisTheme.colors.ok) }
            itemsIndexed(shown, key = { _, it -> it.id }) { at, item ->
                PanelRow(at, shown.size, moves().arrives()) {
                    ActivityRow(item, moment(item.createdMs, here), here.today, { item.open(go, actions) }, Modifier) {
                        actions.send(Call.ReadInbox(listOf(item.id), !item.read), if (item.read) "Marked as unread" else "Marked as read")
                    }
                }
            }
        }
    }
}

@Composable
private fun ActivityRow(item: InboxItem, at: String, today: Int, onOpen: () -> Unit, modifier: Modifier, onHold: () -> Unit) {
    Row(
        modifier.fillMaxWidth().tap(onOpen, holdLabel = if (item.read) "Mark as unread" else "Mark as read", onHold = onHold)
            .semantics { if (!item.read) stateDescription = "New" }
            .parted(68.dp).heightIn(min = 68.dp).padding(horizontal = 14.dp, vertical = 10.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        if (item.actor == null && item.kind.name.startsWith("Pull")) {
            val colors = LoomisTheme.colors
            Mark(Icons.GitHub, 42.dp, colors.text)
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
    }, onClosed, foot = { close ->
        if (data?.canCreate == true && data?.voice == true) {
            SheetRow("Call several people", "Rings them all at once", mark = { Mark(Icons.Phone, 36.dp) }) {
                go.open(Over.CallPeople)
                close()
            }
        }
    })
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
    var topic by rememberSaveable { mutableStateOf("") }
    var private by rememberSaveable { mutableStateOf(false) }
    var client by rememberSaveable { mutableStateOf(false) }
    var voice by rememberSaveable { mutableStateOf(false) }
    var members by remember { mutableStateOf(emptySet<String>()) }
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var made by remember { mutableStateOf(false) }
    Written({ !made && (name.isNotBlank() || topic.isNotBlank()) }, onClosed) { closed ->
        Sheet("New channel", closed) { close ->
            fun create() {
                if (name.isBlank()) return actions.refuse("Give the channel a name first")
                val welcome = data?.people.orEmpty().filter { client || !it.guest }.map { it.person.id }
                sending.send(Call.CreateChannel(name, private, members.filter { it in welcome }, voice, client, topic.trim())) { reply ->
                    haptics.confirm()
                    made = true
                    close()
                    reply.read(String.serializer())?.let { go.chat(it) }
                }
            }
            LaunchedEffect(Unit) { focus.requestFocus() }
            Form({ MainButton("Create channel", ::create, enabled = !sending.busy) }) {
                Named("Name", name, { name = channelText(it) }, "launch-week", Modifier.focusRequester(focus), onDone = ::create)
                Named("What is it for?", topic, { topic = it.replace('\n', ' ') }, "One short line", onDone = ::create)
                Panel("Who can join") {
                    @Composable
                    fun Kind(name: String, about: String, icon: ImageVector, on: Boolean, closed: Boolean, guests: Boolean) = SheetRow(name, about, chosen = on, mark = { Tile(icon) }) {
                        haptics.tick()
                        private = closed
                        client = guests
                    }
                    Kind("Public", "Everyone in the workspace", Icons.Hash, !private && !client, closed = false, guests = false)
                    Kind("Private", "Only the people in it can find and read it", Icons.Lock, private, closed = true, guests = false)
                    Kind("With a client", "Guests you add read and write here. Everyone sees that they do", Icons.People, client, closed = false, guests = true)
                }
                if (data?.voice == true) Panel(null) {
                    SheetRow("Voice channel", "For calls, with a chat beside them", turned = voice, mark = { Tile(Icons.Sound) }) {
                        haptics.toggle(!voice)
                        voice = !voice
                    }
                }
                Group("Who is in it") {
                    // Guests are only offered where they can be.
                    val people = data?.people.orEmpty().filter { client || !it.guest }.map { it.person }
                    people.forEach { person ->
                        val on = person.id in members
                        ChipButton(person.among(people), on, { members = if (on) members - person.id else members + person.id })
                    }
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
    val chats = data?.chats.orEmpty().filter { it.canPost }
    Picker(
        "Share with",
        chats.map { Option(it.id, it.name, if (it.kind == ChannelKind.Client) "A client can see this" else null) { ChatMark(it, 36.dp) } },
        emptySet(),
        { id -> actions.send(Call.SendMessage(id, text = "", task = task.id), "Shared with ${chats.find { it.id == id }?.name}") },
        onClosed,
    )
}
