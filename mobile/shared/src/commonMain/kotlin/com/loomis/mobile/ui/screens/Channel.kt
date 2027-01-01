package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Banned
import com.loomis.mobile.ui.model.ChannelData
import com.loomis.mobile.ui.model.ChannelKind
import com.loomis.mobile.ui.model.Chat
import com.loomis.mobile.ui.model.Decision
import com.loomis.mobile.ui.model.Keep
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Seated
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.GridSign
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Message as Empty
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SignGrid
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.StatusMark
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.fileSize
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.line
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.underline
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** How much of each part shows before one asks for all of it. */
private const val FEW = 4

private sealed interface ChannelOver {
    data object Edit : ChannelOver
    data object Bell : ChannelOver
    data object Writers : ChannelOver
    data object Pins : ChannelOver
    data object Add : ChannelOver
    data class LetIn(val who: Banned) : ChannelOver
    data object Leave : ChannelOver
    data object Archive : ChannelOver
}

private val Chat.what: String
    get() = when {
        voice && kind == ChannelKind.Private -> "Voice channel, private"
        voice -> "Voice channel"
        kind == ChannelKind.Client -> "Shared with a client"
        kind == ChannelKind.Private -> "Private channel"
        else -> "Public channel"
    }

private val ChannelKind.readers: String
    get() = when (this) {
        ChannelKind.Public -> "Everyone but guests can read this channel."
        ChannelKind.Private -> "Only the people in it can find and read this channel."
        else -> "A client reads this channel. Keep internal talk out of it."
    }

/** What the lower part of the page shows. */
private enum class Side(val title: String) { People("Members"), Kept("Kept"), Files("Files") }

/** Everything about a channel: what it is for, what is kept in it, and who is there. */
@Composable
internal fun ChannelPage(channel: String) {
    Watch(Screen.Channel(channel))
    val open by LocalActions.current.loomis.openChannels.collectAsStateWithLifecycle()
    val data = open[channel]
    val sheets = remember { Sheets<ChannelOver>() }
    var all by rememberSaveable { mutableStateOf(emptyList<String>()) }
    var side by rememberSaveable { mutableStateOf(Side.People) }
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead(end = { if (data?.canManage == true) TextAction("Edit", { sheets.show(ChannelOver.Edit) }, size = 15f) }) { Box(Modifier.weight(1f)) }
        OfflineBanner()
        if (data == null) return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = under + 28.dp)) {
                item("head") { ChannelHead(data, sheets) }
                val part = { name: String, title: String, size: Int -> part(name, title, size, name in all) { all = all + name } }
                item("sides") { Segments(Side.entries.map { it to it.title }, side, { side = it }, moves().padding(top = 18.dp)) }
                when (side) {
                    Side.People -> people(data, sheets, name = "people" in all, part)
                    Side.Kept -> kept(data, sheets, all, part)
                    Side.Files -> files(data)
                }
                item("end") { Ends(data, sheets) }
            }
        }
    }
    if (data != null) ChannelSheets(data, sheets)
}

/** The heading of a part of the page, with the way to all of it. */
private fun LazyListScope.part(name: String, title: String, size: Int, whole: Boolean, onAll: () -> Unit) = item("part $name") {
    Row(moves().padding(top = 24.dp, bottom = 4.dp).heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically) {
        Heading(title, Modifier.weight(1f), count = size)
        if (size > FEW && !whole) TextAction("Show all", onAll, Modifier.offset(x = 12.dp).semantics { contentDescription = "Show all ${title.lowercase()}" })
    }
}

private fun <T> List<T>.few(whole: Boolean): List<T> = if (whole) this else take(FEW)

@Composable
private fun ChannelHead(data: ChannelData, sheets: Sheets<ChannelOver>) {
    val chat = data.chat
    val colors = LoomisTheme.colors
    val go = LocalGo.current
    val phone = LocalPhone.current
    val actions = LocalActions.current
    val calling = LocalCalling.current
    val session = LocalSession.current
    val me = session.me.id
    Column {
        Text(chat.name, Modifier.semantics { heading() }, style = type(28f, Strong, -0.035f, 1.15f))
        Text(chat.what, Modifier.padding(top = 2.dp, bottom = 10.dp), if (chat.kind == ChannelKind.Client) colors.warn.text else colors.quiet, style = type(14f))
        if (chat.topic.isNotEmpty()) Text(chat.topic, Modifier.padding(bottom = 6.dp), style = type(15.5f, line = 1.45f))
        else if (data.canManage) TextAction("Say what it is for", { sheets.show(ChannelOver.Edit) }, Modifier.offset(x = (-12).dp))
        val places = if (chat.voice && data.places != null) " Up to ${data.places} people fit in its call." else ""
        Quiet(chat.kind.readers + places)
        Quiet(listOfNotNull("Made", data.madeBy?.let { "by ${it.name}," }, moment(data.madeMs, LocalHere.current).inside).joinToString(" "), Modifier.padding(top = 2.dp))
        SignGrid(
            listOfNotNull(
                GridSign(Icons.Phone, "Call") { if (calling.own.value?.channel == chat.id) go.call() else go.open(Over.Join(chat.id)) }.takeIf { chat.voice },
                GridSign(Icons.Search, "Search") { go.hunt(chat.id) },
                if (chat.joined) GridSign(if (chat.quiet) Icons.Mute else Icons.Bell, if (chat.quiet) "Muted" else "Alerts") { sheets.show(ChannelOver.Bell) }
                else GridSign(Icons.Plus, "Join") { actions.send(Call.SetChannelMember(chat.id, me, true), "You are in ${chat.name}") },
                GridSign(Icons.Invite, "Add") { sheets.show(ChannelOver.Add) }.takeIf { data.others.isNotEmpty() },
                GridSign(Icons.Link, "Copy link") {
                    phone.copy("loomis://open/${session.workspace}/channel-${chat.id}")
                    actions.say("Link copied")
                },
            ),
            Modifier.padding(top = 14.dp),
        )
    }
}

/** Pinned messages, decisions and tasks. */
private fun LazyListScope.kept(data: ChannelData, sheets: Sheets<ChannelOver>, all: List<String>, part: (String, String, Int) -> Unit) {
    if (data.pins > 0) {
        item("pins") {
            Panel(null, Modifier.padding(top = 14.dp)) { SheetRow("Pinned messages", count(data.pins, "message"), mark = { Tile(Icons.Pin) }) { sheets.show(ChannelOver.Pins) } }
        }
    }
    if (data.decisions.isNotEmpty()) {
        part("decisions", "Decisions", data.decisions.size)
        items(data.decisions.few("decisions" in all), { "decision ${it.message.id}" }) { DecisionRow(it, places = false, moves()) }
    }
    if (data.tasks.isNotEmpty()) {
        part("tasks", "Tasks", data.tasks.size)
        val tasks = data.tasks.few("tasks" in all)
        itemsIndexed(tasks, { _, one -> "task ${one.id}" }) { at, task ->
            val go = LocalGo.current
            PanelRow(at, tasks.size, moves()) {
                LinkRow(task.title, listOfNotNull(task.key, task.state.name, task.assignee?.first).joinToString(", "), { go.task(task.id) }) {
                    Box(Modifier.size(40.dp), Alignment.Center) { StatusMark(task.state, size = 22.dp) }
                }
            }
        }
    }
    if (data.pins == 0 && data.decisions.isEmpty() && data.tasks.isEmpty()) item("none") { Empty(Icons.Pin, "Nothing kept yet", "Hold a message to pin it, to make it a task or to mark it as a decision.") }
}

private fun LazyListScope.files(data: ChannelData) {
    if (data.files.isEmpty()) return item("none") { Empty(Icons.File, "No files yet", "What is sent in this channel stands here.") }
    itemsIndexed(data.files, { _, one -> "file ${one.id}" }) { at, file ->
        val go = LocalGo.current
        val about = listOfNotNull(fileSize(file.size), file.by?.first, file.createdMs?.let { moment(it, LocalHere.current).inside }).joinToString(", ")
        PanelRow(at, data.files.size, (if (at == 0) moves().padding(top = 14.dp) else moves())) { LinkRow(file.name, about, { go.files(data.files, file.id) }) { FileMark(file, 40.dp) } }
    }
}

/** Who is there, and who may not come back. */
private fun LazyListScope.people(data: ChannelData, sheets: Sheets<ChannelOver>, name: Boolean, part: (String, String, Int) -> Unit) {
    part("people", "People", data.people.size)
    val people = data.people.few(name)
    itemsIndexed(people, { _, one -> "person ${one.person.id}" }) { at, one ->
        val go = LocalGo.current
        PanelRow(at, people.size, moves()) { LinkRow(one.person.name, one.about(), { go.open(Over.Someone(one.person.id, data.chat.id)) }) { Avatar(one.person, size = 40.dp) } }
    }
    if (data.banned.isEmpty()) return
    item("banned") { Heading("Banned", moves().padding(top = 24.dp, bottom = 10.dp), count = data.banned.size) }
    itemsIndexed(data.banned, { _, one -> "banned ${one.user}" }) { row, ban ->
        val name = ban.person?.name ?: "Former member"
        val at = moment(ban.atMs, LocalHere.current)
        val about = if (ban.reason.isEmpty()) listOfNotNull(ban.by?.let { "By ${it.first}" }, at.inside).joinToString(", ") else "${ban.reason}, ${at.inside}"
        PanelRow(row, data.banned.size, moves()) { LinkRow(name, about, { sheets.show(ChannelOver.LetIn(ban)) }) { Avatar(ban.person, size = 40.dp) } }
    }
}

@Composable
private fun Seated.about(): String = listOf(role, if (moderates) "Moderator" else "", status.line(LocalHere.current)).filter { it.isNotEmpty() }.joinToString(", ")

@Composable
private fun Ends(data: ChannelData, sheets: Sheets<ChannelOver>) {
    if (!data.canLeave && !data.canManage) return
    Column(Modifier.padding(top = 28.dp), Arrangement.spacedBy(10.dp)) {
        if (data.canLeave) WideButton("Leave channel", { sheets.show(ChannelOver.Leave) }, outline = true)
        if (data.canManage) WideButton("Archive channel", { sheets.show(ChannelOver.Archive) }, outline = true)
    }
}

@Composable
private fun ChannelSheets(data: ChannelData, sheets: Sheets<ChannelOver>) {
    val chat = data.chat
    val actions = LocalActions.current
    val go = LocalGo.current
    when (val sheet = sheets.open) {
        null -> {}
        ChannelOver.Edit -> EditChannelSheet(data, { sheets.show(ChannelOver.Writers) }, sheets::closed)
        ChannelOver.Bell -> BellSheet(chat, data.writers, data.chosen, { sheets.show(ChannelOver.Writers) }, sheets::closed)
        ChannelOver.Writers -> data.writers?.let { WritersSheet(chat.id, it, sheets::closed) }
        ChannelOver.Pins -> KeptSheet(chat.id, null, sheets::closed)
        ChannelOver.Add -> ChoosePeople("Add people", data.others, "Add", sheets::closed) { ids, close ->
            // Not that they are in: the server has the last word, and a refusal is told after this.
            actions.say(if (ids.size == 1) "Adding ${data.others.find { it.id == ids.single() }?.first} to ${chat.name}" else "Adding ${ids.size} people to ${chat.name}")
            ids.forEach { actions.send(Call.SetChannelMember(chat.id, it, true)) }
            close()
        }
        is ChannelOver.LetIn -> {
            val name = sheet.who.person?.first ?: "this person"
            Confirm("Let $name back in?", "They are not added by this, but they can join or be added again.", "Lift the ban", {
                actions.send(Call.LetIn(sheet.who.user, Keep.Channel(chat.id)), "The ban is lifted")
            }, sheets::closed, needs = true)
        }
        ChannelOver.Leave -> Confirm(
            "Leave ${chat.name}?",
            if (chat.kind == ChannelKind.Public) "You stop hearing what is new there. You can join again." else "You stop seeing it. Someone in the channel has to add you again.",
            "Leave",
            { actions.send(Call.LeaveChannel(chat.id), "You left ${chat.name}") { if (chat.kind != ChannelKind.Public) go.tab(Tab.Chat) } },
            sheets::closed,
        )
        ChannelOver.Archive -> Confirm(
            "Archive ${chat.name}?",
            "It leaves everyone’s list and nobody can write in it. Its messages are kept.",
            "Archive",
            { actions.send(Call.ArchiveChannel(chat.id), "${chat.name} is archived") { go.tab(Tab.Chat) } },
            sheets::closed,
        )
    }
}

/** What a channel is called and for, and how many fit in its call. */
@Composable
private fun EditChannelSheet(data: ChannelData, onWriters: () -> Unit, onClosed: () -> Unit) {
    val chat = data.chat
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    var name by rememberSaveable { mutableStateOf(chat.name) }
    var topic by rememberSaveable { mutableStateOf(chat.topic) }
    var places by rememberSaveable { mutableStateOf(data.places?.toString().orEmpty()) }
    var saved by remember { mutableStateOf(false) }
    Written({ !saved && (name != chat.name || topic != chat.topic || places != data.places?.toString().orEmpty()) }, onClosed) { closed ->
        Sheet("Edit channel", closed) { close ->
            fun save() = sending.send(Call.EditChannel(chat.id, name, topic.trim(), places.toIntOrNull()), "Saved") {
                haptics.confirm()
                saved = true
                close()
            }
            Form({ MainButton("Save", ::save, enabled = !sending.busy) }) {
                Labelled("Name") { Plain(name, { name = channelText(it) }, "What is it about?", type(20f, Medium, -0.02f), Modifier.fillMaxWidth()) }
                Labelled("Topic") { Plain(topic, { topic = it.replace('\n', ' ') }, "What is this channel for?", type(16f), Modifier.fillMaxWidth()) }
                if (chat.voice) {
                    Labelled("Most people in the call") {
                        Plain(places, { typed -> places = typed.filter { it.isDigit() }.take(2) }, "Up to ${data.placesMax}", type(16f), Modifier.fillMaxWidth(), KeyboardOptions(keyboardType = KeyboardType.Number))
                    }
                }
                val writers = data.writers
                if (writers != null) {
                    Column(Modifier.layoutOut(12.dp)) {
                        SheetRow("Who can write", if (writers.everyone) "Everyone in it" else count(writers.people.size, "chosen member")) { onWriters(); close() }
                    }
                }
            }
        }
    }
}

@Composable
private fun Labelled(name: String, content: @Composable () -> Unit) = Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp)) {
    Text(name, color = LoomisTheme.colors.quiet, style = type(14f, Medium))
    content()
}

/** Some of [people], found by name; [head] stands over them. [verb] says what happens to them. */
@Composable
internal fun ChoosePeople(
    title: String,
    people: List<Person>,
    verb: String,
    onClosed: () -> Unit,
    most: Int = Int.MAX_VALUE,
    head: (@Composable () -> Unit)? = null,
    onChosen: (List<String>, close: () -> Unit) -> Unit,
) {
    val haptics = LocalHaptics.current
    val actions = LocalActions.current
    val query = rememberTextFieldState()
    var chosen by rememberSaveable { mutableStateOf(emptyList<String>()) }
    Written({ chosen.isNotEmpty() }, onClosed) { closed ->
        Sheet(title, closed) { close ->
            if (head != null) Box(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 12.dp)) { head() }
            if (people.size > 8) SoftField(query, "Find people", Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp), one = true)
            val words = query.text.trim().toString()
            val shown = people.filter { it.name.contains(words, ignoreCase = true) }
            LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(start = 10.dp, end = 10.dp, bottom = 8.dp)) {
                items(shown, { it.id }) { person ->
                    val on = person.id in chosen
                    SheetRow(person.name, chosen = on, mark = { Avatar(person, size = 36.dp) }) {
                        if (!on && chosen.size >= most) return@SheetRow actions.refuse("At most $most people at once")
                        haptics.tick()
                        chosen = if (on) chosen - person.id else chosen + person.id
                    }
                }
                if (shown.isEmpty()) item { Quiet(if (words.isEmpty()) "Nobody is left to add." else "Nobody is called “$words”.", Modifier.padding(12.dp), 15f) }
            }
            MainButton(
                if (chosen.isEmpty()) verb else "$verb ${count(chosen.size, "person", "people")}",
                {
                    val ids = chosen
                    chosen = emptyList()
                    onChosen(ids, close)
                },
                Modifier.padding(start = 16.dp, end = 16.dp, top = 6.dp, bottom = 22.dp),
                enabled = chosen.isNotEmpty(),
            )
        }
    }
}

/** Rings several people at once, into a private channel made for their call. */
@Composable
internal fun CallPeopleSheet(onClosed: () -> Unit) {
    Watch(Screen.Chats)
    val go = LocalGo.current
    val data by LocalActions.current.loomis.chats.collectAsStateWithLifecycle()
    var name by rememberSaveable { mutableStateOf("") }
    ChoosePeople("Call people", data?.people.orEmpty().map { it.person }, "Call", onClosed, RINGS_AT_ONCE, {
        Plain(name, { name = channelText(it) }, "Name of the call, optional", type(18f, Medium, -0.015f), Modifier.fillMaxWidth())
    }) { ids, close ->
        close()
        go.callPeople(name, ids)
    }
}

/** The server rings no more people than this at once. */
private const val RINGS_AT_ONCE = 24

/** What was decided, with who said so and when; [places] names the channel too. */
@Composable
private fun DecisionRow(decision: Decision, places: Boolean, modifier: Modifier = Modifier) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val here = LocalHere.current
    val message = decision.message
    Row(
        modifier.fillMaxWidth().press({ go.chat(decision.place.channel, decision.place.thread, message.id) }, Corners.Small, label = "Go to the message").underline().padding(vertical = 12.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Avatar(message.author, size = 34.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(3.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(message.author?.first ?: "Former member", style = type(14f, Strong), maxLines = 1)
                Quiet(moment(message.createdMs, here) + if (places) ", ${decision.place.name}" else "", size = 12.5f)
            }
            Text(message.said, style = type(15f, line = 1.4f), maxLines = 4, overflow = TextOverflow.Ellipsis)
            Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Check, null, Modifier.size(14.dp), tint = colors.ok.text)
                Quiet("Decided by ${decision.by?.first ?: "a former member"}, ${moment(decision.atMs, here).inside}", size = 12.5f)
            }
        }
    }
}

/** Whether a decision, its channel or its author has these [words]. */
internal fun Decision.says(words: String): Boolean =
    listOfNotNull(message.said, place.name, message.author?.name).any { it.contains(words, ignoreCase = true) }

/** Everything that was decided, in every channel this person sees. */
@Composable
internal fun DecisionsPage() {
    Watch(Screen.Decisions)
    val data by LocalActions.current.loomis.decisions.collectAsStateWithLifecycle()
    val query = rememberTextFieldState()
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead { Text("Decisions", Modifier.weight(1f).padding(start = 4.dp).semantics { heading() }, style = type(18f, Strong, -0.02f)) }
        OfflineBanner()
        val log = data ?: return@Column Skeleton()
        if (log.items.isEmpty() && !log.loaded) return@Column Skeleton()
        if (log.items.isEmpty()) return@Column Message(Icons.Check, "No decisions yet", "Hold a message and mark it as a decision. Everyone in its channel finds it here.")
        SoftField(query, "Search decisions", Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp), one = true)
        val words = query.text.trim().toString()
        val found = log.items.filter { it.says(words) }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = under + 28.dp)) {
            items(found, { it.message.id }) { DecisionRow(it, places = true, moves()) }
            if (found.isEmpty()) item("none") { Quiet("No decision says “$words”.", Modifier.padding(vertical = 16.dp), 15f) }
            val more = if (!log.loaded) "Older decisions are on their way." else if (log.older) "These are the latest ${log.items.size} decisions." else null
            if (more != null) item("more") { Quiet(more, Modifier.padding(vertical = 14.dp)) }
        }
    }
}
