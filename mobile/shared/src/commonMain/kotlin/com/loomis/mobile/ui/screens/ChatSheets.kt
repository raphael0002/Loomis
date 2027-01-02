package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Extra
import com.loomis.mobile.core.Reply
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.ChannelKind
import com.loomis.mobile.ui.model.Chat
import com.loomis.mobile.ui.model.ChatData
import com.loomis.mobile.ui.model.Kept
import com.loomis.mobile.ui.model.Message
import com.loomis.mobile.ui.model.Notify
import com.loomis.mobile.ui.model.Reacted
import com.loomis.mobile.ui.model.Unsent
import com.loomis.mobile.ui.model.WhoWrites
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DAY_MS
import com.loomis.mobile.ui.parts.EmojiRow
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message as Empty
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.PicturedText
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Trouble
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.endOf
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.nowMs
import com.loomis.mobile.ui.parts.oftenUsed
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.underline
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer

/** How many places a message goes to at once; the core checks it too. */
private const val FORWARD_MAX = 5

internal const val HOUR_MS = 3_600_000L

/** Eight in the morning of the next day, on this phone's clock. */
internal fun tomorrowMs(now: Long, local: (Long) -> Long): Long {
    val here = local(now)
    return now + (here.floorDiv(DAY_MS) + 1) * DAY_MS + 8 * HOUR_MS - here
}

@Composable
private fun Sign(icon: ImageVector, tint: Color = LoomisTheme.colors.text2) = Icon(icon, null, Modifier.size(21.dp), tint = tint)

/** What a person may do with a message. */
internal interface Deeds {
    fun reply(message: Message)
    fun edit(message: Message)
    fun more(message: Message)
    fun forward(message: Message)
    fun task(message: Message)
    fun remind(message: Message)
    fun unread(message: Message)
    fun follow(link: Follow)
}

/** Held, a message shows this: a quick reaction on top, below it what else this person may do. */
@Composable
internal fun MessageSheet(message: Message, data: ChatData, deeds: Deeds, onClosed: () -> Unit) {
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val phone = LocalPhone.current
    val often = oftenUsed()
    val who = if (message.mine) "You" else message.author?.first ?: "Former member"
    val title = message.event ?: "$who, ${moment(message.createdMs, LocalHere.current).inside}"
    var asking by rememberSaveable { mutableStateOf(false) }
    if (asking) {
        return Confirm(
            "Delete this message?",
            "It goes away for everyone in this chat.",
            "Delete",
            { actions.send(Call.DeleteMessage(message.id), "Message deleted") },
            onClosed,
        )
    }
    Sheet(title, onClosed) { close ->
        val after = { act: () -> Unit -> { close(); act() } }
        if (message.canAnswer) {
            EmojiRow(often.take(5).map { emoji -> emoji to message.reactions.any { it.emoji == emoji && it.mine } }, after { deeds.more(message) }) { emoji ->
                val on = message.reactions.none { it.emoji == emoji && it.mine }
                haptics.toggle(on)
                actions.send(Call.ReactMessage(message.id, emoji, on))
                close()
            }
        }
        val copy = { text: String, said: String ->
            after {
                phone.copy(text)
                actions.say(said)
            }
        }
        SheetRows {
            val real = message.event == null && !message.deleted
            if (message.canAnswer) SheetRow("Reply", mark = { Sign(Icons.Reply) }, onClick = after { deeds.reply(message) })
            if (message.canForward) SheetRow("Forward", mark = { Sign(Icons.Forward) }, onClick = after { deeds.forward(message) })
            if (message.canAnswer && data.thread == null) SheetRow("Reply in thread", mark = { Sign(Icons.Threads) }, onClick = after { go.chat(data.chat.id, message.id) })
            if (real && message.text.isNotEmpty()) SheetRow("Copy text", mark = { Sign(Icons.Copy) }, onClick = copy(message.text, "Copied"))
            if (real) SheetRow("Copy link", mark = { Sign(Icons.Link) }, onClick = copy("loomis://message/${message.id}", "Link copied"))
            // Within the text only a finger finds them.
            message.body.leads().forEach { (words, link) -> SheetRow("Open $words", mark = { Sign(Icons.Link) }, onClick = after { deeds.follow(link) }) }
            if (message.canMark) {
                SheetRow(if (message.pinned) "Unpin" else "Pin", mark = { Sign(Icons.Pin) }, onClick = after {
                    actions.send(Call.PinMessage(message.id, !message.pinned), if (message.pinned) "Unpinned" else "Pinned for everyone here")
                })
            }
            if (real && data.thread == null && data.chat.joined) SheetRow("Mark unread from here", mark = { Sign(Icons.Unread) }, onClick = after { deeds.unread(message) })
            if (real) {
                SheetRow(if (message.saved) "Remove from saved" else "Save for later", mark = { Sign(Icons.Keep) }, onClick = after {
                    actions.send(Call.SaveMessage(message.id, !message.saved), if (message.saved) "Removed from saved" else "Saved. Find it at the top of Chat")
                })
            }
            if (real) {
                SheetRow(if (message.remindMs == null) "Remind me" else "Change the reminder", message.remindMs?.let { atText(it, LocalHere.current).replaceFirstChar(Char::uppercase) }, mark = { Sign(Icons.Clock) }, onClick = after { deeds.remind(message) })
                if (message.remindMs != null) SheetRow("Remove the reminder", mark = { Sign(Icons.Clock) }, onClick = after { actions.send(Extra.Remind(message.id), "Reminder removed") })
            }
            if (message.canMark) {
                if (message.task == null) SheetRow("Make a task", mark = { Sign(Icons.Tasks) }, onClick = after { deeds.task(message) })
                SheetRow(if (message.decided) "No longer a decision" else "Mark as decision", mark = { Sign(Icons.Check) }, onClick = after {
                    actions.send(Call.DecideMessage(message.id, !message.decided), if (message.decided) "Taken off the decision log" else "Added to the decision log")
                })
            }
            if (message.canEdit) SheetRow("Edit", mark = { Sign(Icons.Pencil) }, onClick = after { deeds.edit(message) })
            if (message.canDelete) {
                val bad = LoomisTheme.colors.bad.text
                SheetRow("Delete", color = bad, mark = { Sign(Icons.Bin, bad) }, onClick = { asking = true })
            }
        }
    }
}

/** Who answered a message with which emoji. */
@Composable
internal fun WhoSheet(message: Message, onClosed: () -> Unit) {
    val loomis = LocalActions.current.loomis
    // Asked again when someone reacts meanwhile.
    val reply by produceState<Reply?>(null, message.reactions) { value = loomis.call(Call.WhoReacted(message.id)) }
    Sheet("Reactions", onClosed) {
        val error = reply?.error
        if (error != null) return@Sheet Trouble(error, Modifier.padding(20.dp))
        val all = reply?.read(ListSerializer(Reacted.serializer())) ?: return@Sheet Loading()
        LazyColumn(Modifier.weight(1f, fill = false), contentPadding = PaddingValues(start = 10.dp, end = 10.dp, bottom = 22.dp)) {
            all.forEach { one ->
                item(one.emoji) {
                    PicturedText("${one.emoji} ${one.people.size}", Modifier.padding(start = 12.dp, top = 8.dp, bottom = 2.dp).semantics { heading() }, style = type(17f, Strong))
                }
                items(one.people, key = { one.emoji + it.id }) { person -> SheetRow(person.name, mark = { Avatar(person, size = 34.dp) }, onClick = null) }
            }
        }
    }
}

/** Which project the new task goes to. */
@Composable
internal fun ToTaskSheet(message: Message, onClosed: () -> Unit) {
    Watch(Screen.Compose)
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val offer by actions.loomis.compose.collectAsStateWithLifecycle()
    val projects = offer?.projects.orEmpty().map { it.project }
    Picker("Make a task in", projects.map { Option(it.id, it.name) { ProjectMark(it) } }, emptySet(), { id ->
        actions.send(Call.TaskFromMessage(message.id, id), "Task added to ${projects.find { it.id == id }?.name}") { reply ->
            haptics.confirm()
            reply.read(String.serializer())?.let(go::task)
        }
    }, onClosed)
}

/** Somewhere a message can go: a chat, or a person without one yet. */
private class Goal(val id: String, val name: String, val detail: String?, val client: Boolean, val person: Boolean, val mark: @Composable () -> Unit)

/** Sends a message on to a few chats and people, with a note. A client's channel is asked about first. */
@Composable
internal fun ForwardSheet(message: Message, onClosed: () -> Unit) {
    Watch(Screen.Chats)
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val data by actions.loomis.chats.collectAsStateWithLifecycle()
    val query = rememberTextFieldState()
    val note = rememberTextFieldState()
    var chosen by remember { mutableStateOf(emptySet<String>()) }
    var asking by remember { mutableStateOf(false) }
    val sending = rememberOnce()
    val here = LocalHere.current
    val goals = remember(data, here) {
        val chats = data?.chats.orEmpty().filter { it.canPost }
        val met = chats.mapNotNullTo(HashSet()) { it.person?.id }
        chats.map { Goal(it.id, it.name, if (it.kind == ChannelKind.Client) "A client can see this" else null, it.kind == ChannelKind.Client, false) { ChatMark(it, 36.dp) } } +
            data?.people.orEmpty().filter { it.person.id !in met }.map { Goal(it.person.id, it.person.name, it.about(here), client = false, person = true) { Avatar(it.person, size = 36.dp) } }
    }
    val picked = goals.filter { it.id in chosen }
    Sheet(if (asking) "Send it to a client?" else "Forward to", onClosed) { close ->
        fun send() = sending.send(
            Call.ForwardMessage(message.id, picked.filter { !it.person }.map { it.id }, picked.filter { it.person }.map { it.id }, note.text.trim().toString()),
            if (picked.size == 1) "Forwarded to ${picked[0].name}" else "Forwarded to ${picked.size} chats",
        ) {
            haptics.confirm()
            close()
        }
        if (asking) {
            Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(10.dp)) {
                val names = picked.filter { it.client }.joinToString(" and ") { it.name }
                val files = message.files.size + (message.shared?.files?.size ?: 0)
                Text(
                    "People outside your company read $names. They will see this message" + if (files > 0) " and ${if (files == 1) "its file" else "its $files files"}." else ".",
                    Modifier.padding(start = 2.dp, bottom = 8.dp),
                    LoomisTheme.colors.text2,
                    style = type(15.5f, line = 1.5f),
                )
                MainButton("Send it", ::send, enabled = !sending.busy)
                WideButton("Go back", { asking = false })
            }
            return@Sheet
        }
        SoftField(query, "Search chats and people", Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 6.dp), one = true)
        val words = query.text.trim().toString()
        val shown = goals.filter { it.name.contains(words, ignoreCase = true) }
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(horizontal = 10.dp)) {
            items(shown, key = { it.id }) { goal ->
                val on = goal.id in chosen
                SheetRow(goal.name, goal.detail, chosen = on, mark = goal.mark) {
                    if (!on && chosen.size >= FORWARD_MAX) {
                        actions.refuse("You can choose up to $FORWARD_MAX at once")
                    } else {
                        haptics.tick()
                        chosen = if (on) chosen - goal.id else chosen + goal.id
                    }
                }
            }
            if (data == null) item { Loading() } else if (shown.isEmpty()) item { Quiet("Nothing matches “$words”.", Modifier.padding(12.dp), 15f) }
        }
        Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 22.dp), Arrangement.spacedBy(10.dp)) {
            val by = message.shared?.author?.takeIf { message.text.isEmpty() } ?: if (message.mine) "You" else message.author?.first ?: "Former member"
            Quiet("$by: ${message.said}", Modifier.fillMaxWidth(), 13.5f)
            SoftField(note, "Add a note", Modifier.fillMaxWidth())
            MainButton(
                if (chosen.size < 2) "Send" else "Send to ${chosen.size}",
                { if (picked.any { it.client }) asking = true else send() },
                enabled = picked.isNotEmpty() && !sending.busy,
            )
        }
    }
}

/** The pinned messages of [channel], or without one what this person keeps for later. [onJump] stays on the page that is open. */
@Composable
internal fun KeptSheet(channel: String?, onJump: ((String) -> Unit)?, onClosed: () -> Unit) {
    Watch(if (channel == null) Screen.Saved else Screen.Pins(channel))
    val go = LocalGo.current
    val actions = LocalActions.current
    val all by actions.loomis.kept.collectAsStateWithLifecycle()
    val data = all[channel]
    val items = data?.items
    Sheet(if (channel == null) "Saved for later" else "Pinned messages", onClosed) { close ->
        if (items == null) return@Sheet Loading()
        if (items.isEmpty() && data.waiting.isEmpty() && data.reminders.isEmpty()) {
            return@Sheet if (channel == null) {
                Empty(Icons.Keep, "Nothing saved", "Hold a message and choose Save for later.")
            } else {
                Empty(Icons.Pin, "Nothing pinned", "Hold a message and choose Pin to keep it at hand for everyone here.")
            }
        }
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 22.dp)) {
            if (data.waiting.isNotEmpty()) item("waiting") { Quiet("To be sent", Modifier.padding(top = 6.dp).semantics { heading() }, 13.5f) }
            items(data.waiting, key = { "waiting ${it.id}" }) { one ->
                WaitingRow(one, where = true) {
                    actions.takeBack(one) { old ->
                        close()
                        // It goes on where it was written, under what stands there.
                        actions.send(Call.Draft(one.place.channel, one.place.thread)) { reply ->
                            val draft = reply.read(Unsent.serializer()) ?: Unsent()
                            val text = listOf(draft.text, old.text).filter { it.isNotBlank() }.joinToString("\n")
                            actions.send(Call.SaveDraft(one.place.channel, one.place.thread, draft.copy(text = text, mentions = draft.mentions + old.mentions))) { go.chat(one.place.channel, one.place.thread) }
                        }
                    }
                }
            }
            if (data.reminders.isNotEmpty()) item("reminders") { Quiet("Reminders", Modifier.padding(top = 14.dp).semantics { heading() }, 13.5f) }
            items(data.reminders, key = { "reminder ${it.message.id}" }) { kept ->
                KeptRow(kept, true, {
                    close()
                    go.chat(kept.place.channel, kept.place.thread, kept.message.id)
                }, kept.message.remindMs) { actions.send(Extra.Remind(kept.message.id), "Reminder removed") }
            }
            if (items.isNotEmpty() && (data.waiting.isNotEmpty() || data.reminders.isNotEmpty())) item("saved") { Quiet("Saved", Modifier.padding(top = 14.dp).semantics { heading() }, 13.5f) }
            items(items, key = { it.message.id }) { kept ->
                KeptRow(kept, channel == null, {
                    close()
                    // An answer stands in its own thread, not among the channel's messages.
                    if (onJump != null && kept.place.thread == null) onJump(kept.message.id) else go.chat(kept.place.channel, kept.place.thread, kept.message.id)
                }) {
                    if (channel == null) {
                        actions.send(Call.SaveMessage(kept.message.id, false), "Removed from saved")
                    } else {
                        actions.send(Call.PinMessage(kept.message.id, false), "Unpinned")
                    }
                }
            }
        }
    }
}

@Composable
private fun KeptRow(kept: Kept, saved: Boolean, onJump: () -> Unit, told: Long? = null, onDrop: () -> Unit) {
    val colors = LoomisTheme.colors
    val message = kept.message
    Row(Modifier.fillMaxWidth().underline().padding(vertical = 12.dp), Arrangement.spacedBy(12.dp)) {
        Avatar(message.author, size = 34.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            val where = if (saved) ", ${kept.place.name}" else ""
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(message.author?.first ?: "Former member", style = type(14f, Strong), maxLines = 1)
                Quiet((told?.let { atText(it, LocalHere.current).replaceFirstChar(Char::uppercase) } ?: moment(message.createdMs, LocalHere.current)) + where, size = 12.5f)
            }
            Text(message.said, color = colors.text2, style = type(14.5f), maxLines = 4, overflow = TextOverflow.Ellipsis)
            Row(Modifier.offset(x = (-12).dp)) {
                TextAction("Jump", onJump)
                if (saved) TextAction("Remove", onDrop, color = colors.quiet) else if (message.canMark) TextAction("Unpin", onDrop, color = colors.quiet)
            }
        }
    }
}

/** The menu of a chat: a way to search it, what this person hears about it, and who writes in it for whoever may say so. */
@Composable
internal fun BellSheet(chat: Chat, writers: WhoWrites?, onlyChosen: Boolean, onWriters: () -> Unit, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val here = LocalHere.current
    val go = LocalGo.current
    var grouping by rememberSaveable { mutableStateOf(false) }
    if (grouping) return GroupPicker(chat, onClosed)
    Sheet(chat.name, onClosed) { close ->
        SheetRows {
            SheetRow("Search in this chat", mark = { Sign(Icons.Search) }) {
                close()
                go.hunt(chat.id)
            }
            if (chat.joined) {
                PlaceRows(chat, close) { grouping = true }
                Part("Notify me about")
                listOf(Notify.All to "Every message", Notify.Mentions to "Mentions and replies", Notify.Nothing to "Nothing").forEach { (notify, text) ->
                    SheetRow(text, chosen = chat.notify == notify) {
                        haptics.tick()
                        if (chat.notify != notify) actions.send(Call.NotifyChat(chat.id, notify), if (notify == Notify.Nothing) "Muted" else "Saved")
                        close()
                    }
                }
                if (chat.notify != Notify.Nothing) {
                    Part("Mute for a while")
                    val mute = { until: Long? ->
                        haptics.tick()
                        actions.send(Call.MuteChat(chat.id, until), if (until == null) "You hear about it again" else "Muted until ${endOf(until, here)}")
                        close()
                    }
                    if (chat.mutedUntil != null) SheetRow("Unmute now", "Muted until ${endOf(chat.mutedUntil, here)}") { mute(null) }
                    SheetRow("For 1 hour") { mute(nowMs() + HOUR_MS) }
                    SheetRow("For 8 hours") { mute(nowMs() + 8 * HOUR_MS) }
                    SheetRow("Until tomorrow") { mute(tomorrowMs(nowMs(), here.local)) }
                }
            }
            if (chat.calls && chat.joined) {
                Part("Calls")
                SheetRow("Calls ring", if (chat.quiet) "Not while this is muted" else null, turned = chat.rings) {
                    haptics.toggle(!chat.rings)
                    actions.send(Call.SetChatRings(chat.id, !chat.rings))
                }
            }
            if (writers != null) {
                Part("Who can write")
                SheetRow(if (writers.everyone) "Everyone" else count(writers.people.size, "chosen member"), "Change who writes here") {
                    close()
                    onWriters()
                }
            } else if (onlyChosen) {
                Part("Who can write")
                SheetRow("Only chosen people", onClick = null)
            }
            if (!chat.joined && writers == null && !onlyChosen) Quiet("You are not in this channel, so you hear nothing about it.", Modifier.padding(12.dp), 15f)
        }
    }
}

@Composable
private fun Part(name: String) = Quiet(name, Modifier.padding(start = 12.dp, top = 10.dp, bottom = 2.dp).semantics { heading() }, 13.5f)

/** Everyone, or the people chosen here. Who made the channel or runs the workspace always writes. */
@Composable
internal fun WritersSheet(channel: String, writers: WhoWrites, onClosed: () -> Unit) {
    val haptics = LocalHaptics.current
    var everyone by remember { mutableStateOf(writers.everyone) }
    var people by remember { mutableStateOf(writers.people.toSet()) }
    val sending = rememberOnce()
    Sheet("Who can write", onClosed) { close ->
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(horizontal = 10.dp)) {
            item("everyone") {
                SheetRow("Everyone in the channel", chosen = everyone) { haptics.tick(); everyone = true }
                SheetRow("Only people you choose", "Others can still read it", chosen = !everyone) { haptics.tick(); everyone = false }
            }
            if (!everyone) {
                item("people") { Part("Who made the channel and who runs the workspace can always write") }
                items(writers.members, key = { it.id }) { person ->
                    val on = person.id in people
                    SheetRow(person.name, chosen = on, mark = { Avatar(person, size = 34.dp) }) {
                        haptics.tick()
                        people = if (on) people - person.id else people + person.id
                    }
                }
            }
        }
        MainButton(
            "Save",
            { sending.send(Call.SetWriters(channel, everyone, if (everyone) emptyList() else people.toList()), "Saved") { close() } },
            Modifier.padding(start = 16.dp, end = 16.dp, top = 10.dp, bottom = 22.dp),
            enabled = !sending.busy,
        )
    }
}

/** Where a link leads that says something else. */
@Composable
internal fun LinkSheet(link: Follow.Address, onClosed: () -> Unit) {
    val browser = LocalUriHandler.current
    val phone = LocalPhone.current
    val actions = LocalActions.current
    Sheet("Open this link?", onClosed) { close ->
        Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(10.dp)) {
            Text("“${link.words}” leads to:", Modifier.padding(start = 2.dp), LoomisTheme.colors.text2, style = type(15f))
            Text(link.address, Modifier.padding(start = 2.dp, bottom = 8.dp), style = type(15.5f, Strong, line = 1.5f), maxLines = 6, overflow = TextOverflow.Ellipsis)
            MainButton("Open it", { close(); openLink(link.address, browser, actions) })
            WideButton("Copy the address", {
                close()
                phone.copy(link.address)
                actions.say("Copied")
            })
        }
    }
}
