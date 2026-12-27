package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.placeCursorAtEnd
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.max
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.ChannelKind
import com.loomis.mobile.ui.model.Chat
import com.loomis.mobile.ui.model.ChatData
import com.loomis.mobile.ui.model.File
import com.loomis.mobile.ui.model.Message
import com.loomis.mobile.ui.model.Notify
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.SearchHits
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.parts.AboutBar
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Clear
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.FocusOnce
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Letters
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picked
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Waiting
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WriteBar
import com.loomis.mobile.ui.parts.among
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.emoji
import com.loomis.mobile.ui.parts.fileSize
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.nowMs
import com.loomis.mobile.ui.parts.pops
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.pulses
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.parts.underline
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import kotlinx.serialization.builtins.serializer

/** The reactions the desktop offers for messages. */
private val emojis = listOf("👍", "✅", "🎉", "❤️", "😄", "👀")

private const val PAUSE_MS = 30 * 60_000L

/** Whether [message] opens a new group: another person, or the same one after a pause. */
internal fun begins(message: Message, before: Message?): Boolean =
    before == null || before.author?.id != message.author?.id || message.createdMs - before.createdMs > PAUSE_MS

/** The word being typed after an @ or a #, when the cursor is in one. */
internal fun tagAt(before: String): String? = Regex("""(?:^|\s)([@#][\p{L}\p{N}_-]*)$""").find(before)?.groupValues?.get(1)

/** Whom a text names, once for each time: those [picked] from the suggestions in turn, and first names typed by hand that only one person has. */
internal fun mentioned(text: String, people: List<Person>, picked: List<String>): List<String> {
    val met = HashMap<String, Int>()
    return Regex("""@([\p{L}\p{N}_-]+)""").findAll(text).mapNotNull { found ->
        val name = found.groupValues[1].lowercase()
        val all = people.filter { it.first.lowercase() == name }
        val chosen = picked.filter { id -> all.any { it.id == id } }
        val turn = met[name] ?: 0
        met[name] = turn + 1
        chosen.getOrNull(turn) ?: chosen.lastOrNull() ?: all.singleOrNull()?.id
    }.toList()
}

private fun replies(n: Int) = if (n == 1) "1 reply" else "$n replies"

private sealed interface ChatOver {
    data class About(val message: Message) : ChatOver
    data class ToTask(val message: Message) : ChatOver
    data class Remove(val message: Message) : ChatOver
    data object Attach : ChatOver
    data object Bell : ChatOver
}

/** A channel or a person, or the answers to one message. */
@Composable
internal fun ChatPage(channel: String, thread: String?) {
    val screen = Screen.Chat(channel, thread)
    Watch(screen)
    val go = LocalGo.current
    val actions = LocalActions.current
    val loomis = actions.loomis
    val haptics = LocalHaptics.current
    val phone = LocalPhone.current
    val open by loomis.openChats.collectAsStateWithLifecycle()
    val data = open[screen]
    val sheets = remember { Sheets<ChatOver>() }
    val list = rememberLazyListState()
    val words = rememberTextFieldState()
    val focus = remember { FocusRequester() }
    // What the words being written are for: the message they answer or change, whom they name, the task they link by id and key.
    var about by rememberSaveable { mutableStateOf<String?>(null) }
    var edits by rememberSaveable { mutableStateOf(false) }
    // What was half written when changing a message began; it comes back afterwards.
    var aside by rememberSaveable { mutableStateOf("") }
    var picked by rememberSaveable { mutableStateOf(emptyList<String>()) }
    var linked by rememberSaveable { mutableStateOf<Pair<String, String>?>(null) }
    var seen by rememberSaveable { mutableStateOf<String?>(null) }
    val write = remember { mutableStateOf(false) }
    val uploads = remember { mutableStateListOf<Picked>() }
    val sending = rememberOnce()

    LaunchedEffect(data?.chat?.unread) { if (thread == null && (data?.chat?.unread ?: 0) > 0) loomis.call(Call.ReadChat(channel)) }
    val newest = data?.messages?.lastOrNull()
    LaunchedEffect(newest?.id) {
        if (newest == null || newest.id == seen) return@LaunchedEffect
        val first = seen == null
        seen = newest.id
        if (!first && (newest.mine || list.firstVisibleItemIndex <= 2)) list.animateScrollToItem(0)
    }
    FocusOnce(write, sheets.open != null, focus)
    LaunchedEffect(Unit) {
        var told = 0L
        snapshotFlow { words.text.toString() }.drop(1).collect {
            if (it.isBlank() || nowMs() - told < 3000) return@collect
            told = nowMs()
            loomis.call(Call.Typing(channel, thread))
        }
    }

    fun insert(sign: String) {
        words.edit {
            append(if (length == 0 || asCharSequence().last().isWhitespace()) sign else " $sign")
            placeCursorAtEnd()
        }
        write.value = true
    }

    fun resume() {
        words.setTextAndPlaceCursorAtEnd(aside)
        aside = ""
    }

    fun send() {
        val text = words.text.trim().toString()
        if (text.isEmpty() || data == null || sending.busy) return
        val (message, changes, named) = Triple(about, edits, picked)
        val task = linked
        val names = mentioned(text, data.people, named)
        words.clearText()
        about = null
        edits = false
        picked = emptyList()
        if (!changes) linked = null
        // Refused words come back, unless others have been started meanwhile.
        val back = {
            if (words.text.isEmpty()) {
                words.setTextAndPlaceCursorAtEnd(text)
                about = message
                edits = changes
                picked = named
                linked = task
            }
        }
        if (changes && message != null) return sending.send(Call.EditMessage(message, text, names), failed = back) { if (words.text.isEmpty()) resume() }
        val answers = thread ?: message
        sending.send(Call.SendMessage(channel, answers, text, names, task = task?.takeIf { it.second in text }?.first), failed = back) {
            haptics.confirm()
            if (thread == null && answers != null) go.chat(channel, answers)
        }
    }

    fun upload(file: Picked) {
        uploads += file
        actions.send(Call.Upload(channel, file.name, file.path), failed = { uploads -= file }) { reply ->
            uploads -= file
            reply.read(File.serializer())?.let { actions.send(Call.SendMessage(channel, thread, "", files = listOf(it.id))) }
        }
    }

    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground).imePadding()) {
        PageHead(line = true, end = { if (thread == null) IconAction(Icons.Bell, "Notifications", { sheets.show(ChatOver.Bell) }, size = 22.dp) }) {
            Column(Modifier.weight(1f).padding(start = 4.dp)) { if (data != null) Head(data.chat, thread != null) }
        }
        OfflineBanner()
        if (data == null || (!data.loaded && data.messages.isEmpty())) {
            Box(Modifier.weight(1f)) { Loading() }
        } else {
            Messages(data, list, Modifier.weight(1f)) { sheets.show(ChatOver.About(it)) }
        }
        if (data?.canPost == false) {
            Quiet("You can read this chat, but not write in it.", Modifier.navigationBarsPadding().padding(20.dp))
            return@Column
        }
        uploads.forEach { Quiet("Sending ${it.name}", Modifier.padding(horizontal = 20.dp, vertical = 6.dp).pulses(), 13.5f) }
        Suggestions(words, data?.people.orEmpty(), { picked = picked + it.id }) { linked = it.id to it.key }
        about?.let { id ->
            val message = data?.messages?.find { it.id == id }
            AboutBar(
                if (edits) "Edit your message" else "Reply to ${message?.author?.first ?: "a former member"}",
                message?.text.orEmpty(),
                if (edits) "Stop editing" else "Cancel reply",
            ) {
                if (edits) resume()
                about = null
                edits = false
            }
        }
        val name = data?.chat?.let { it.person?.first ?: it.name }.orEmpty()
        WriteBar(
            words,
            if (thread != null) "Reply" else "Message $name",
            !sending.busy,
            ::send,
            Modifier.padding(start = 10.dp, top = 8.dp, end = 10.dp),
            focus,
            gap = 6.dp,
        ) { IconAction(Icons.Attach, "Attach", { sheets.show(ChatOver.Attach) }, size = 25.dp) }
    }

    key(sheets.open) {
        when (val sheet = sheets.open) {
            null -> Unit
            is ChatOver.About -> MessageSheet(
                sheet.message,
                answers = thread == null && data?.canPost == true,
                { changes ->
                    if (changes && !edits) aside = words.text.toString()
                    if (!changes && edits) resume()
                    about = sheet.message.id
                    edits = changes
                    picked = if (changes) sheet.message.mentions else emptyList()
                    if (changes) words.setTextAndPlaceCursorAtEnd(sheet.message.text)
                    write.value = true
                },
                { sheets.show(ChatOver.ToTask(sheet.message)) },
                { sheets.show(ChatOver.Remove(sheet.message)) },
                sheets::closed,
            )
            is ChatOver.ToTask -> ToTaskSheet(sheet.message, sheets::closed)
            is ChatOver.Remove -> Confirm(
                "Delete this message?",
                "It goes for everyone, and this cannot be undone.",
                "Delete it",
                { actions.send(Call.DeleteMessage(sheet.message.id), "Message deleted") },
                sheets::closed,
            )
            ChatOver.Attach -> Sheet("Add to message", sheets::closed) { close ->
                val after = { act: () -> Unit -> { close(); act() } }
                SheetRows {
                    SheetRow("Take a photo", onClick = after { phone.photo(::upload) })
                    SheetRow("Choose a file", "Up to 25 MB", onClick = after { phone.file(::upload) })
                    SheetRow("Link a task", onClick = after { insert("#") })
                    SheetRow("Mention someone", onClick = after { insert("@") })
                }
            }
            ChatOver.Bell -> if (data != null) BellSheet(data.chat, sheets::closed)
        }
    }
}

@Composable
private fun Head(chat: Chat, answers: Boolean) {
    val about = when {
        answers -> chat.name
        chat.person != null -> if (chat.online) "Active now" else "Away"
        chat.kind == ChannelKind.Client -> "Shared with a client"
        chat.kind == ChannelKind.Private -> "${count(chat.people, "member")}, private"
        else -> count(chat.people, "member")
    }
    Text(
        if (answers) "Thread" else chat.name,
        Modifier.semantics { heading() },
        style = type(16.5f, Strong, -0.015f),
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
    Text(
        about,
        color = if (chat.kind == ChannelKind.Client) LoomisTheme.colors.warn.text else LoomisTheme.colors.quiet,
        style = type(13f),
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

/** Newest at the bottom, where the list starts. */
@Composable
private fun Messages(data: ChatData, list: LazyListState, modifier: Modifier, onAbout: (Message) -> Unit) {
    val loomis = LocalActions.current.loomis
    LazyColumn(modifier.fillMaxWidth(), list, PaddingValues(start = 14.dp, end = 14.dp, top = 14.dp, bottom = 8.dp), reverseLayout = true) {
        if (data.typing.isNotEmpty()) {
            item("typing") {
                val who = data.typing.map { it.substringBefore(' ') }
                val text = if (who.size == 1) "${who[0]} is typing" else "${who.dropLast(1).joinToString()} and ${who.last()} are typing"
                Quiet(text, Modifier.padding(start = 46.dp, top = 10.dp).pulses().semantics { liveRegion = LiveRegionMode.Polite }, 13.5f)
            }
        }
        val all = data.messages
        items(all.size, key = { all[all.lastIndex - it].id }) {
            val at = all.lastIndex - it
            Bubble(all[at], begins(all[at], all.getOrNull(at - 1)), data, onAbout, moves())
        }
        val root = data.root
        if (root != null) {
            item("answers") { Quiet(if (all.isEmpty()) "No replies yet" else replies(all.size), Modifier.padding(start = 40.dp, top = 14.dp), 13f) }
            item(root.id) { Bubble(root, true, data, onAbout, Modifier) }
        } else if (data.older) {
            item("older") {
                val ask = Call.LoadOlderMessages(data.chat.id, data.thread)
                var failed by remember(all.size) { mutableStateOf(false) }
                Box(Modifier.fillMaxWidth(), Alignment.Center) {
                    if (failed) {
                        TextAction("Show older messages", { failed = false })
                    } else {
                        LaunchedEffect(all.size) { failed = loomis.call(ask).error != null }
                        Waiting(Modifier.padding(16.dp))
                    }
                }
            }
        } else if (all.isEmpty()) {
            item("none") { Quiet("No messages yet. Say hello.", Modifier.fillMaxWidth().padding(20.dp), 14.5f) }
        }
    }
}

private val TheirShape = RoundedCornerShape(6.dp, 18.dp, 18.dp, 18.dp)
private val OwnShape = RoundedCornerShape(18.dp, 18.dp, 6.dp, 18.dp)

/** One message with what hangs on it. The first of a group says who and when. */
@Composable
private fun Bubble(message: Message, first: Boolean, data: ChatData, onAbout: (Message) -> Unit, modifier: Modifier) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val here = LocalHere.current
    val mine = message.mine
    val side = if (mine) Alignment.End else Alignment.Start
    Column(modifier.fillMaxWidth().padding(top = if (first) 15.dp else 3.dp).alpha(if (message.sending) 0.55f else 1f), horizontalAlignment = side) {
        if (first && !mine) {
            Row(Modifier.padding(start = 46.dp, bottom = 4.dp), Arrangement.spacedBy(4.dp)) {
                Text(message.author?.first ?: "Former member", color = colors.text2, style = type(12.5f, Strong))
                Quiet(moment(message.createdMs, here), size = 12.5f)
            }
        }
        Row(Modifier.fillMaxWidth(0.88f).align(side), Arrangement.spacedBy(8.dp, side)) {
            if (!mine) if (first) Avatar(message.author, size = 32.dp) else Spacer(Modifier.width(32.dp))
            Column(Modifier.weight(1f, fill = false), Arrangement.spacedBy(5.dp), side) {
                if (message.deleted) {
                    Quiet("This message was deleted", Modifier.border(1.5.dp, colors.line, if (mine) OwnShape else TheirShape).padding(horizontal = 15.dp, vertical = 10.dp), 14.5f)
                    return@Column
                }
                if (message.text.isNotEmpty() || message.shared != null) Words(message, data.people) { onAbout(message) }
                message.task?.let { TaskTile(it) { go.task(it.id) } }
                message.files.forEach { FileTile(it) }
                if (message.decided) {
                    Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Check, null, Modifier.size(14.dp), tint = colors.ok.text)
                        Text("Decision", color = colors.ok.text, style = type(12.5f, Strong))
                    }
                }
                if (message.reactions.isNotEmpty()) Reactions(message)
                if (message.replies > 0 && data.thread == null) {
                    TextAction(replies(message.replies), { go.chat(data.chat.id, message.id) }, Modifier.offset(x = if (mine) 12.dp else (-12).dp))
                }
            }
        }
    }
}

@Composable
private fun Words(message: Message, people: List<Person>, onAbout: () -> Unit) {
    val colors = LoomisTheme.colors
    val ink = if (message.mine) Color.White else colors.text
    val shape = if (message.mine) OwnShape else TheirShape
    Column(
        Modifier.press(onAbout, shape, label = "Reply or react").background(if (message.mine) colors.ownBubble else colors.track, shape).padding(horizontal = 15.dp, vertical = 10.dp),
    ) {
        message.shared?.let {
            Text(
                "${it.author}: ${it.text.replace('\n', ' ')}",
                Modifier.widthIn(max = 240.dp).padding(bottom = 5.dp).underline(if (message.mine) Color.White.copy(alpha = 0.35f) else colors.edge).padding(bottom = 6.dp),
                ink,
                style = type(13f),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        val names = remember(people) { people.mapTo(HashSet()) { it.first.lowercase() } }
        Text(
            buildAnnotatedString {
                append(message.text)
                Regex("""@([\p{L}\p{N}_-]+)""").findAll(message.text).filter { it.groupValues[1].lowercase() in names }
                    .forEach { addStyle(SpanStyle(fontWeight = Strong), it.range.first, it.range.last + 1) }
                if (message.edited) withStyle(SpanStyle(ink.copy(alpha = 0.75f), 12.sp)) { append("  edited") }
            },
            color = ink,
            style = type(15.5f),
        )
    }
}

@Composable
private fun TaskTile(task: Task, onOpen: () -> Unit) {
    val colors = LoomisTheme.colors
    Column(
        Modifier.press(onOpen, Corners.Control).width(262.dp).background(colors.card, Corners.Control).border(1.5.dp, colors.line, Corners.Control).padding(horizontal = 15.dp, vertical = 13.dp),
        Arrangement.spacedBy(3.dp),
    ) {
        Row {
            Text(task.key, Modifier.weight(1f), colors.quiet, fontFamily = mono, style = type(12.5f))
            Text(task.state.name, color = task.state.tone().text, style = type(12.5f, Strong))
        }
        Text(task.title, style = type(15f, Medium))
    }
}

@Composable
private fun FileTile(file: File) {
    val colors = LoomisTheme.colors
    val actions = LocalActions.current
    val browser = LocalUriHandler.current
    Row(
        Modifier.press(
            { actions.send(Call.FileLink(file.id)) { reply -> reply.read(String.serializer())?.let(browser::openUri) } },
            Corners.Control,
            label = "Open",
        ).background(colors.card, Corners.Control).border(1.5.dp, colors.line, Corners.Control).heightIn(min = 56.dp).padding(start = 9.dp, end = 16.dp, top = 9.dp, bottom = 9.dp),
        Arrangement.spacedBy(11.dp),
        Alignment.CenterVertically,
    ) {
        Letters(file.name.substringAfterLast('.', "file").uppercase().take(4), colors.info.fill, colors.info.text, size = 38.dp, shape = Corners.Small, scale = 0.29f)
        Column(Modifier.weight(1f, fill = false)) {
            Text(file.name, style = type(14f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Quiet(fileSize(file.size), size = 12.5f)
        }
    }
}

@Composable
private fun Reactions(message: Message) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    FlowRow(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
        message.reactions.forEach { seen ->
            key(seen.emoji) {
                EmojiPill(seen.emoji, seen.count, seen.mine) {
                    haptics.toggle(!seen.mine)
                    actions.send(Call.ReactMessage(message.id, seen.emoji, !seen.mine))
                }
            }
        }
    }
}

/** How many reacted so, and whether you did. */
@Composable
internal fun EmojiPill(emoji: String, count: Int, mine: Boolean, enabled: Boolean = true, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    Box(
        Modifier.press(onClick, CircleShape, enabled).semantics {
            contentDescription = "$emoji $count"
            selected = mine
        }.pops(true, atOnce = true).background(if (mine) colors.info.fill else Clear, CircleShape)
            .border(1.5.dp, if (mine) colors.accent else colors.line, CircleShape).heightIn(min = 32.dp).padding(horizontal = 11.dp),
        Alignment.Center,
    ) { Text("$emoji $count", Modifier.clearAndSetSemantics { }, style = type(13.5f, Medium)) }
}

/** The six reactions, at the top of the sheet of a message or comment. */
@Composable
internal fun EmojiRow(emojis: List<Pair<String, Boolean>>, onPick: (String) -> Unit) {
    val colors = LoomisTheme.colors
    Row(Modifier.fillMaxWidth().padding(start = 18.dp, end = 18.dp, bottom = 12.dp), Arrangement.SpaceBetween) {
        emojis.forEach { (emoji, mine) ->
            val letters = with(LocalDensity.current) { 23.dp.toSp() }
            Box(
                Modifier.press({ onPick(emoji) }, CircleShape).semantics {
                    contentDescription = "React with $emoji"
                    selected = mine
                }.size(50.dp).background(if (mine) colors.info.fill else colors.track, CircleShape).then(if (mine) Modifier.border(1.5.dp, colors.accent, CircleShape) else Modifier),
                Alignment.Center,
            ) { Text(emoji, Modifier.clearAndSetSemantics { }, fontSize = letters, lineHeight = letters) }
        }
    }
}

@Composable
private fun MessageSheet(message: Message, answers: Boolean, onWrite: (edits: Boolean) -> Unit, onTask: () -> Unit, onRemove: () -> Unit, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val phone = LocalPhone.current
    val who = if (message.mine) "You" else message.author?.first ?: "Former member"
    Sheet("$who, ${moment(message.createdMs, LocalHere.current).inside}", onClosed) { close ->
        EmojiRow(emojis.map { emoji -> emoji to message.reactions.any { it.emoji == emoji && it.mine } }) { emoji ->
            val on = message.reactions.none { it.emoji == emoji && it.mine }
            haptics.toggle(on)
            actions.send(Call.ReactMessage(message.id, emoji, on))
            close()
        }
        val after = { act: () -> Unit -> { close(); act() } }
        SheetRows {
            if (answers) SheetRow("Reply", onClick = after { onWrite(false) })
            SheetRow("Make it a task", onClick = after(onTask))
            SheetRow(
                if (message.decided) "No longer a decision" else "Mark as a decision",
                onClick = after { actions.send(Call.DecideMessage(message.id, !message.decided), if (message.decided) "Taken off the decision log" else "Added to the decision log") },
            )
            if (message.text.isNotEmpty()) {
                SheetRow("Copy text", onClick = after {
                    phone.copy(message.text)
                    actions.say("Copied")
                })
            }
            if (message.canEdit) SheetRow("Edit", onClick = after { onWrite(true) })
            if (message.canDelete) SheetRow("Delete", color = LoomisTheme.colors.bad.text, onClick = after(onRemove))
        }
    }
}

/** Which project the new task goes to. */
@Composable
private fun ToTaskSheet(message: Message, onClosed: () -> Unit) {
    Watch(Screen.Compose)
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val offer by actions.loomis.compose.collectAsStateWithLifecycle()
    val projects = offer?.projects.orEmpty().map { it.project }
    Picker("Make it a task in", projects.map { Option(it.id, it.name) { ProjectMark(it) } }, emptySet(), { id ->
        actions.send(Call.TaskFromMessage(message.id, id), "Task added to ${projects.find { it.id == id }?.name}") { reply ->
            haptics.confirm()
            reply.read(String.serializer())?.let(go::task)
        }
    }, onClosed)
}

@Composable
private fun BellSheet(chat: Chat, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    Sheet("Notify me about", onClosed) { close ->
        SheetRows {
            listOf(Notify.All to "Every message", Notify.Mentions to "Mentions and replies", Notify.Nothing to "Nothing").forEach { (notify, text) ->
                SheetRow(text, chosen = chat.notify == notify) {
                    haptics.tick()
                    if (chat.notify != notify) actions.send(Call.NotifyChat(chat.id, notify), if (notify == Notify.Nothing) "Muted" else "Saved")
                    close()
                }
            }
        }
    }
}

/** People after an @, tasks after a #. */
@Composable
private fun Suggestions(words: TextFieldState, people: List<Person>, onPerson: (Person) -> Unit, onTask: (Task) -> Unit) {
    val loomis = LocalActions.current.loomis
    val colors = LoomisTheme.colors
    val tag by remember { derivedStateOf { if (words.selection.collapsed) tagAt(words.text.substring(0, words.selection.start)) else null } }
    val word = tag?.drop(1).orEmpty()
    val named = if (tag?.startsWith('@') == true) people.filter { it.name.contains(word, ignoreCase = true) }.take(6) else emptyList()
    val tasks by produceState(emptyList<Task>(), tag) {
        value = if (tag?.startsWith('#') != true) {
            emptyList()
        } else if (word.isEmpty()) {
            loomis.home.value?.focus.orEmpty().take(6)
        } else {
            delay(80)
            loomis.call(Call.Search(word)).read(SearchHits.serializer())?.tasks.orEmpty().take(6)
        }
    }
    if (named.isEmpty() && tasks.isEmpty()) return

    fun put(text: String) = words.edit {
        val end = selection.start
        val from = end - (tag?.length ?: 0)
        replace(from, end, "$text ")
        placeCursorBeforeCharAt(from + text.length + 1)
    }
    LazyRow(contentPadding = PaddingValues(horizontal = 14.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        val pill: @Composable (String, () -> Unit) -> Unit = { text, act ->
            Box(Modifier.press(act, CircleShape).background(colors.info.fill, CircleShape).heightIn(min = 44.dp).widthIn(max = 280.dp).padding(horizontal = 15.dp), Alignment.Center) {
                Text(text, color = colors.info.text, style = type(14f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        items(named, key = { it.id }) { person ->
            pill(person.among(people)) {
                onPerson(person)
                put("@${person.first}")
            }
        }
        items(tasks, key = { it.id }) { task ->
            pill("${task.key} ${task.title}") {
                onTask(task)
                put(task.key)
            }
        }
    }
}
