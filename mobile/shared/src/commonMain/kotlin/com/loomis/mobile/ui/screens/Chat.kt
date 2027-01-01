package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.placeCursorAtEnd
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.UriHandler
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Extra
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.CallWent
import com.loomis.mobile.ui.model.ChannelKind
import com.loomis.mobile.ui.model.Chat
import com.loomis.mobile.ui.model.ChatData
import com.loomis.mobile.ui.model.Emoji
import com.loomis.mobile.ui.model.Going
import com.loomis.mobile.ui.model.Message
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Place
import com.loomis.mobile.ui.model.SearchHits
import com.loomis.mobile.ui.model.Shout
import com.loomis.mobile.ui.model.Status
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.model.Unsent
import com.loomis.mobile.ui.parts.AboutBar
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.EmojiSheet
import com.loomis.mobile.ui.parts.FocusOnce
import com.loomis.mobile.ui.parts.GridSign
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.LocalPrefs
import com.loomis.mobile.ui.parts.Picked
import com.loomis.mobile.ui.parts.PicturedText
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SignGrid
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Waiting
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WriteBar
import com.loomis.mobile.ui.parts.among
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.dayOf
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.floats
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.jsonSaver
import com.loomis.mobile.ui.parts.line
import com.loomis.mobile.ui.parts.mark
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.nowMs
import com.loomis.mobile.ui.parts.overline
import com.loomis.mobile.ui.parts.pastDay
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.pulses
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.underline
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlin.math.max
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.nullable

/** The same person within this time stands under one name. */
private const val GROUPED_MS = 7 * 60_000L

/** The furthest a jump loads back, in pages, and how long it waits for one. */
private const val PAGES = 40
private const val PAGE_MS = 6_000L

/** How long a message one jumped to stays lit. */
private const val LIT_MS = 1_800L

/** How often a message that is not here yet is asked for, and how long between. */
private const val LOOKS = 12
private const val LOOK_MS = 250L

/** Whether [message] opens a new group: another person, or the same one after a pause. */
internal fun begins(message: Message, before: Message?): Boolean =
    before == null || before.event != null || before.author?.id != message.author?.id || message.createdMs - before.createdMs > GROUPED_MS

/** The word being typed after an @ or a #, or two letters into a :name of an emoji, when the cursor is in one. */
internal fun tagAt(before: String): String? = Regex("""(?:^|\s)([@#][\p{L}\p{N}_-]*|:[\p{L}\p{N}_+-]{2,})$""").find(before)?.groupValues?.get(1)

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

/** Whether a text tells everyone, or everyone who is here now. */
internal fun shoutIn(text: String): Shout? {
    val told = Regex("""(?:^|[^\p{L}\p{N}_])@(everyone|here)(?![\p{L}\p{N}_-])""").findAll(text).map { it.groupValues[1] }.toSet()
    return if ("everyone" in told) Shout.Everyone else if ("here" in told) Shout.Here else null
}

/** Where a message stands in the list, which begins with the newest. */
internal fun ChatData.placeOf(id: String): Int? {
    val under = if (typing.isEmpty()) 0 else 1
    val at = messages.indexOfFirst { it.id == id }
    return when {
        at >= 0 -> under + messages.lastIndex - at
        root?.id == id -> under + messages.size + (if (older) 1 else 0) + 1
        else -> null
    }
}

private sealed interface ChatOver {
    data class About(val message: Message) : ChatOver
    data class ToTask(val message: Message) : ChatOver
    data class React(val message: Message) : ChatOver
    data class Who(val message: Message) : ChatOver
    data class Forward(val message: Message) : ChatOver
    data class Leads(val link: Follow.Address) : ChatOver

    /** So many people would be told. */
    data class Tell(val people: Int) : ChatOver
    data class DropFile(val file: Going) : ChatOver

    /** The change to a message is lost, [then] comes what was asked for. */
    class StopEdit(val then: () -> Unit) : ChatOver
    data object Attach : ChatOver
    data object Smile : ChatOver
    data object Bell : ChatOver
    data object Writers : ChatOver
    data object Pins : ChatOver
    data object Poll : ChatOver
    data class Remind(val message: Message) : ChatOver

    /** When the words are sent. */
    data object Later : ChatOver
    data object Waiting : ChatOver
}

/** Goes to a message wherever it is, and remembers the way back. */
@Stable
private class Finder(private val screen: Screen.Chat, val list: LazyListState, private val actions: Actions) {
    /** The message one just jumped to. */
    var lit by mutableStateOf<String?>(null)

    /** What was on screen before. */
    var back by mutableStateOf<String?>(null)
    var looking by mutableStateOf(false)
        private set

    private val data get() = actions.loomis.openChats.value[screen]

    suspend fun to(id: String, returns: Boolean = true) {
        if (looking) return
        val from = list.layoutInfo.visibleItemsInfo.firstOrNull { it.key != "typing" }?.key as? String
        looking = true
        val found = try {
            load(id)
        } finally {
            looking = false
        }
        if (!found) return actions.refuse("That message is too far back, or no longer here")
        show(id)
        lit = id
        if (returns) back = from
    }

    /** Loads older messages until [id] is among them. */
    private suspend fun load(id: String): Boolean {
        repeat(PAGES) {
            val now = data ?: return false
            if (now.placeOf(id) != null) return true
            if (!now.older || actions.loomis.call(Call.LoadOlderMessages(screen.channel, screen.thread)).error != null) return false
            withTimeoutOrNull(PAGE_MS) {
                actions.loomis.openChats.first { all -> all[screen].let { it == null || !it.older || it.messages.size != now.messages.size } }
            } ?: return false
        }
        return data?.placeOf(id) != null
    }

    private suspend fun show(id: String) {
        // The list draws what was just loaded with its next frame.
        withFrameMillis { }
        val at = data?.placeOf(id) ?: return
        list.scrollToItem(at, -list.layoutInfo.viewportSize.height / 3)
    }

    suspend fun goBack() {
        val id = back ?: return
        back = null
        show(id)
    }
}

/** What was new when this person came: the line goes above [id]. */
@Serializable
private data class News(val id: String, val count: Int, val sinceMs: Long)

/** A channel or a person, or the answers to one message. [at] is the message to begin at. */
@Composable
internal fun ChatPage(channel: String, thread: String?, at: String?, jump: String?, onJumped: () -> Unit) {
    val screen = Screen.Chat(channel, thread)
    Watch(screen)
    val go = LocalGo.current
    val actions = LocalActions.current
    val loomis = actions.loomis
    val haptics = LocalHaptics.current
    val phone = LocalPhone.current
    val here = LocalHere.current
    val prefs = LocalPrefs.current
    val calling = LocalCalling.current
    val browser = LocalUriHandler.current
    val still = LocalReducedMotion.current
    val scope = rememberCoroutineScope()
    val open by loomis.openChats.collectAsStateWithLifecycle()
    val data = open[screen]
    val sheets = remember { Sheets<ChatOver>() }
    val list = rememberLazyListState()
    val finder = remember(screen, list, actions) { Finder(screen, list, actions) }
    val words = rememberTextFieldState()
    val focus = remember { FocusRequester() }
    // What the words being written are for: the message they reply to or change, whom they name, the task they link by id and key.
    var about by rememberSaveable { mutableStateOf<String?>(null) }
    var edits by rememberSaveable { mutableStateOf(false) }
    var quiet by rememberSaveable { mutableStateOf(prefs.quiet) }
    // What the message being changed said before.
    var edited by rememberSaveable { mutableStateOf("") }
    // What was half written when changing a message began; it comes back afterwards.
    var aside by rememberSaveable(stateSaver = jsonSaver(Unsent.serializer())) { mutableStateOf(Unsent()) }
    var picked by rememberSaveable { mutableStateOf(emptyList<String>()) }
    var linked by rememberSaveable { mutableStateOf<Pair<String, String>?>(null) }
    var seen by rememberSaveable { mutableStateOf<String?>(null) }
    var news by rememberSaveable(stateSaver = jsonSaver(News.serializer().nullable)) { mutableStateOf<News?>(null) }
    var opened by rememberSaveable { mutableStateOf(false) }
    // Marked unread by hand: it stays so while the page is open.
    var held by rememberSaveable { mutableStateOf(false) }
    var went by rememberSaveable { mutableStateOf(false) }
    val write = remember { mutableStateOf(false) }
    var marks by rememberSaveable { mutableStateOf(false) }
    val sending = rememberOnce()
    val tape = LocalVoices.current.tape(channel, thread)
    val grip = remember { Hold() }
    // A recording ends when its chat goes, and waits there.
    DisposableEffect(tape) { onDispose { tape.finish() } }
    val people by rememberUpdatedState(data?.people.orEmpty())
    val low by remember { derivedStateOf { list.firstVisibleItemIndex <= 2 } }

    val firstNew = data?.firstNew
    LaunchedEffect(firstNew, data?.loaded, low, held) {
        if (thread != null || data?.loaded != true) return@LaunchedEffect
        // What comes while its end is on screen is read as it comes.
        if (firstNew != null && (!opened || !low || held)) {
            news = News(firstNew, data.news, data.messages.find { it.id == firstNew }?.createdMs ?: nowMs())
        }
        opened = true
        if (firstNew != null && low && !held) loomis.call(Call.ReadChat(channel))
    }
    // Reading a channel does not read the answers in its threads.
    val told = if (thread != null && data?.loaded == true) data.news else 0
    LaunchedEffect(told, low) {
        if (told > 0 && low) loomis.call(Call.ReadChat(channel, thread))
    }
    val newest = data?.messages?.lastOrNull()
    LaunchedEffect(newest?.id) {
        if (newest == null || newest.id == seen) return@LaunchedEffect
        val first = seen == null
        seen = newest.id
        if (!first && (newest.mine || list.firstVisibleItemIndex <= 2)) if (still) list.scrollToItem(0) else list.animateScrollToItem(0)
    }
    LaunchedEffect(at, data?.loaded) {
        if (at == null || went || data?.loaded != true) return@LaunchedEffect
        went = true
        finder.to(at, returns = false)
    }
    LaunchedEffect(jump, data?.loaded) {
        if (jump == null || data?.loaded != true) return@LaunchedEffect
        // Not in this effect: it ends as soon as the message is no longer asked for.
        scope.launch { finder.to(jump) }
        onJumped()
    }
    LaunchedEffect(finder.lit) {
        if (finder.lit == null) return@LaunchedEffect
        delay(LIT_MS)
        finder.lit = null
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

    fun unsent(): Unsent {
        if (edits) return aside
        val text = words.text.toString()
        return Unsent(text, mentioned(text, people, picked), about, quiet)
    }

    // What is not sent is kept as it is typed, and at the latest when the page goes.
    var kept by remember { mutableStateOf<Unsent?>(null) }
    LaunchedEffect(Unit) {
        val draft = if (words.text.isEmpty() && !edits) loomis.call(Call.Draft(channel, thread)).read(Unsent.serializer()) else null
        if (draft != null && words.text.isEmpty()) {
            words.setTextAndPlaceCursorAtEnd(draft.text)
            picked = draft.mentions
            about = draft.replyTo
            quiet = draft.quiet
        }
        kept = unsent()
        snapshotFlow { unsent() }.collectLatest {
            if (it == kept) return@collectLatest
            delay(400)
            loomis.call(Call.SaveDraft(channel, thread, it))
            kept = it
        }
    }
    DisposableEffect(Unit) {
        onDispose { if (kept != null && kept != unsent()) actions.send(Call.SaveDraft(channel, thread, unsent())) }
    }

    fun insert(sign: String) {
        words.edit {
            append(if (length == 0 || asCharSequence().last().isWhitespace()) sign else " $sign")
            placeCursorAtEnd()
        }
        write.value = true
    }

    fun resume() {
        words.setTextAndPlaceCursorAtEnd(aside.text)
        picked = aside.mentions
        about = aside.replyTo
        quiet = aside.quiet
        edits = false
        aside = Unsent()
    }

    fun changed() = edits && words.text.trim().toString() != edited

    /** Leaves the message that is being edited, and asks first when it was changed. */
    fun stopEdit(then: () -> Unit = {}) {
        if (changed()) return sheets.show(ChatOver.StopEdit(then))
        if (edits) resume()
        then()
    }

    fun send(asked: Boolean = false) {
        val text = words.text.trim().toString()
        if (text.isEmpty() || data == null || sending.busy) return
        val names = mentioned(text, data.people, picked)
        val message = about
        // Refused words come back, unless others have been started meanwhile.
        val back = {
            if (words.text.isEmpty()) {
                words.setTextAndPlaceCursorAtEnd(text)
                about = message
                picked = names
            }
        }
        if (edits && message != null) {
            val waits = aside
            resume()
            return sending.send(Call.EditMessage(message, text, names), failed = {
                if (words.text.toString() == waits.text) {
                    aside = waits
                    edits = true
                    about = message
                    picked = names
                    words.setTextAndPlaceCursorAtEnd(text)
                }
            }) { haptics.confirm() }
        }
        val shout = data.shout?.let { shoutIn(text) }
        val told = data.shout?.let { if (shout == Shout.Here) it.here else it.everyone }
        if (shout != null && told != null && !asked && told > data.shout.asksAbove) return sheets.show(ChatOver.Tell(told))
        val task = linked
        words.clearText()
        about = null
        picked = emptyList()
        linked = null
        held = false
        val call = Call.SendMessage(channel, thread, text, names, task = task?.takeIf { it.second in text }?.first, replyTo = message, quiet = message != null && quiet, shout = shout)
        sending.send(call, failed = { back(); linked = task }) {
            haptics.confirm()
            news = null
        }
    }

    /** Asks when to send what is written: only words can wait. */
    fun askLater() {
        if (words.text.isBlank()) return actions.refuse("Write something first. Then choose when it goes.")
        if (data?.shout != null && shoutIn(words.text.toString()) != null) return actions.refuse("@everyone and @here only work in a message sent now.")
        if (about != null || linked?.let { it.second in words.text } == true) return actions.refuse("Only words can wait. Take off the task or the reply first.")
        haptics.dragStart()
        sheets.show(ChatOver.Later)
    }

    fun later(ms: Long) {
        val text = words.text.trim().toString()
        val names = mentioned(text, people, picked)
        if (text.isEmpty() || sending.busy) return
        words.clearText()
        picked = emptyList()
        val back = {
            if (words.text.isEmpty()) {
                words.setTextAndPlaceCursorAtEnd(text)
                picked = names
            }
        }
        sending.send(Extra.SendLater(channel, thread, text, names, ms), "It is sent ${atText(ms, here)}", back) { haptics.confirm() }
    }

    /** Puts words back into the field, under what stands there. */
    fun rewrite(old: Unsent) {
        words.setTextAndPlaceCursorAtEnd(listOf(words.text.toString(), old.text).filter { it.isNotBlank() }.joinToString("\n"))
        picked = picked + old.mentions
        write.value = true
    }

    /** Brings back what a file replied to, unless another reply has begun. Behind a message being changed it waits. */
    fun answer(message: String?, silent: Boolean) {
        if (message == null) return
        if (edits) {
            if (aside.replyTo == null) aside = aside.copy(replyTo = message, quiet = silent)
        } else if (about == null) {
            about = message
            quiet = silent
        }
    }

    /** Sends a file as a message of its own, which carries the reply that is begun. */
    fun upload(file: Picked) {
        val message = about.takeUnless { edits }
        val silent = message != null && quiet
        if (message != null) about = null
        actions.send(Call.SendFile(channel, thread, file.name, file.path, message, silent), failed = { answer(message, silent) })
    }

    /** The newest message that says something. */
    fun last() = data?.messages?.lastOrNull { !it.deleted && !it.sending && it.event == null && it.call == null }

    fun means(slash: Slash) = when (slash) {
        Slash.Task, Slash.Poll -> true
        Slash.Remind -> last() != null
        Slash.Call -> thread == null && data?.chat?.calls == true && !calling.runs
    }

    fun slash(slash: Slash) {
        haptics.tick()
        words.clearText()
        when (slash) {
            Slash.Task -> go.open(Over.Make(time = false))
            Slash.Remind -> last()?.let { sheets.show(ChatOver.Remind(it)) }
            Slash.Call -> data?.chat?.let(go::ring)
            Slash.Poll -> sheets.show(ChatOver.Poll)
        }
    }

    fun read() {
        held = false
        news = null
        actions.send(Call.ReadChat(channel))
    }

    /** Opens a message that a text links to, wherever it stands. */
    suspend fun find(id: String) {
        repeat(LOOKS) {
            val reply = loomis.call(Call.FindMessage(id))
            if (reply.error != null) return actions.refuse(reply.error)
            val place = reply.read(Place.serializer())
            if (place != null) return if (place.channel == channel && place.thread == thread) finder.to(id) else go.chat(place.channel, place.thread, id)
            delay(LOOK_MS)
        }
        actions.refuse("That message is not on this phone yet. Check your connection and try again")
    }

    // One for as long as the page is open: with a new one every message would be drawn again.
    val deeds = remember(finder, go, actions, browser) { object : Deeds, Talk {
        override fun about(message: Message) = sheets.show(ChatOver.About(message))
        override fun reply(message: Message) {
            stopEdit {
                about = message.id
                quiet = prefs.quiet
                write.value = true
            }
        }

        override fun edit(message: Message) {
            stopEdit {
                tape.finish()
                aside = unsent()
                about = message.id
                edits = true
                edited = message.text.trim()
                picked = message.mentions
                words.setTextAndPlaceCursorAtEnd(message.text)
                write.value = true
            }
        }

        override fun jump(id: String) {
            scope.launch { finder.to(id) }
        }

        override fun react(message: Message) = sheets.show(ChatOver.React(message))
        override fun more(message: Message) = sheets.show(ChatOver.React(message))
        override fun who(message: Message) = sheets.show(ChatOver.Who(message))
        override fun forward(message: Message) = sheets.show(ChatOver.Forward(message))
        override fun task(message: Message) = sheets.show(ChatOver.ToTask(message))
        override fun remind(message: Message) = sheets.show(ChatOver.Remind(message))
        override fun unread(message: Message) {
            held = true
            actions.send(Call.UnreadFrom(message.id), "Unread from here")
        }

        override fun call(message: Message) {
            val author = message.author
            if (message.call?.went == CallWent.Runs) go.open(Over.Join(channel))
            else if (author != null) go.dial(author, loomis.chats.value?.people?.find { it.person.id == author.id }?.status ?: Status(author.presence))
        }

        override fun follow(link: Follow) {
            when (link) {
                is Follow.Task -> go.task(link.id)
                is Follow.Message -> scope.launch { find(link.id) }
                is Follow.Address -> if (link.asks) sheets.show(ChatOver.Leads(link)) else openLink(link.address, browser, actions)
            }
        }
    } }

    NavigationBackHandler(rememberNavigationEventState(NavigationEventInfo.None), isBackEnabled = changed()) { stopEdit(go::back) }
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground).imePadding()) {
        PageHead(line = true, onBack = { stopEdit(go::back) }, end = {
            if (thread == null && data != null) {
                if (data.chat.calls) CallButton(data.chat)
                IconAction(if (data.chat.quiet) Icons.Mute else Icons.More, if (data.chat.quiet) "More about this chat, muted" else "More about this chat", { sheets.show(ChatOver.Bell) }, size = 22.dp)
            }
        }) {
            if (data != null) Head(data.chat, thread != null, Modifier.weight(1f)) else Spacer(Modifier.weight(1f))
        }
        OfflineBanner()
        if (thread == null && data != null && data.pins > 0) PinBar(data) { sheets.show(ChatOver.Pins) }
        Box(Modifier.weight(1f)) {
            if (data == null || (!data.loaded && data.messages.isEmpty())) {
                Loading()
            } else {
                Messages(data, finder, news, deeds, Modifier.fillMaxSize())
                if (thread == null) NewBar(data, list, news, { scope.launch { finder.to(it) } }, ::read, Modifier.align(Alignment.TopCenter))
                Ways(data, finder, Modifier.align(Alignment.BottomCenter))
            }
        }
        data?.going?.forEach { file ->
            key(file.id) {
                GoingRow(file, Modifier.padding(start = 16.dp, end = 10.dp), { actions.send(Call.RetryFile(file.id)) }) { sheets.show(ChatOver.DropFile(file)) }
            }
        }
        if (data?.canPost == false) {
            val why = if (data.chosen) "Only chosen people can write here. You can read it." else "You can read this chat, but not write in it."
            Quiet(why, Modifier.navigationBarsPadding().padding(20.dp))
            return@Column
        }
        Column(Modifier.background(LoomisTheme.colors.bar).overline()) {
            Suggestions(words, data, { picked = picked + it.id }) { linked = it.id to it.key }
            if (!edits) Slashes(words, ::means, ::slash)
            about?.let { id ->
                val message = data?.messages?.find { it.id == id } ?: data?.root?.takeIf { it.id == id }
                val who = message?.author?.first
                AboutBar(
                    if (edits) "Edit your message" else if (message?.mine == true) "Replying to yourself" else if (who != null) "Replying to $who" else "Replying to a message",
                    message?.said.orEmpty(),
                    if (edits) "Stop editing" else "Cancel reply",
                    end = {
                        if (!edits && message?.mine == false) {
                            TellSwitch(who ?: "them", !quiet) {
                                quiet = !quiet
                                prefs.quiet = quiet
                                haptics.toggle(!quiet)
                            }
                        }
                    },
                ) { if (edits) stopEdit() else about = null }
            }
            if (data != null && data.waiting > 0) WaitingLine(data.waiting) { sheets.show(ChatOver.Waiting) }
            if (marks) Marks(words, { insert("@") }, { sheets.show(ChatOver.Smile) }, if (edits) null else ::askLater)
            val name = data?.chat?.let { it.person?.first ?: it.name }.orEmpty()
            WriteBar(
                words,
                if (thread != null) "Reply in the thread" else "Message $name",
                !sending.busy,
                { send() },
                Modifier.padding(start = 6.dp, top = 8.dp, end = 10.dp),
                focus,
                gap = 2.dp,
                onLater = if (edits) null else ::askLater,
                // Behind a message being changed a recording waits.
                instead = if (tape.on && !edits) {
                    { TapeBar(tape, grip) }
                } else {
                    null
                },
                end = if (edits) {
                    null
                } else {
                    {
                        TapeButton(tape, grip) { sent ->
                            val message = about
                            tape.send(channel, thread, message, message != null && quiet) {
                                if (about == message) about = null
                                sent()
                            }
                        }
                    }
                },
                inside = {
                    IconAction(Icons.Letter, if (marks) "Hide text formatting" else "Text formatting", { marks = !marks }, size = 18.dp, tint = if (marks) LoomisTheme.colors.link else LoomisTheme.colors.quiet)
                },
            ) { IconAction(Icons.Attach, "Add a file, poll, task or more", { sheets.show(ChatOver.Attach) }, size = 25.dp) }
        }
    }

    key(sheets.open) {
        when (val sheet = sheets.open) {
            null -> Unit
            is ChatOver.About -> if (data != null) MessageSheet(sheet.message, data, deeds, sheets::closed)
            is ChatOver.ToTask -> ToTaskSheet(sheet.message, sheets::closed)
            is ChatOver.Who -> WhoSheet(data?.messages?.find { it.id == sheet.message.id } ?: sheet.message, sheets::closed)
            is ChatOver.Forward -> ForwardSheet(sheet.message, sheets::closed)
            is ChatOver.Leads -> LinkSheet(sheet.link, sheets::closed)
            is ChatOver.React -> EmojiSheet("React", { emoji ->
                val on = sheet.message.reactions.none { it.emoji == emoji && it.mine }
                actions.send(Call.ReactMessage(sheet.message.id, emoji, on))
            }, own = true, sheets::closed)
            ChatOver.Smile -> EmojiSheet("Emoji", { emoji ->
                words.put(emoji)
                write.value = true
                scope.launch { loomis.call(Call.UsedEmoji(emoji)) }
            }, own = true, sheets::closed)
            is ChatOver.Tell -> Confirm(
                "This tells ${sheet.people} people",
                "Everyone it names gets a notification, also those who only hear about mentions.",
                "Send it",
                { send(asked = true) },
                sheets::closed,
                needs = true,
            )
            is ChatOver.DropFile -> Confirm(
                if (sheet.file.voice != null) "Remove this voice message?" else "Do not send this file?",
                if (sheet.file.voice != null) "It has not gone out yet, and is lost." else "“${sheet.file.name}” has not gone out yet. To send it later, choose it again.",
                "Do not send",
                { actions.send(Call.CancelFile(sheet.file.id)) { reply -> reply.read(Unsent.serializer())?.let { answer(it.replyTo, it.quiet) } } },
                sheets::closed,
            )
            is ChatOver.StopEdit -> Confirm("Discard your change?", "The message stays as it was, and what you wrote is lost.", "Discard", { resume(); sheet.then() }, sheets::closed, no = "Keep writing")
            ChatOver.Attach -> Sheet("Add to the message", sheets::closed) { close ->
                val sign = { icon: ImageVector, name: String, act: () -> Unit -> GridSign(icon, name) { close(); act() } }
                SignGrid(
                    listOf(
                        sign(Icons.Photo, "Camera") { phone.photo(::upload) },
                        sign(Icons.Picture, "Photos") { phone.media(::upload) },
                        sign(Icons.File, "Files") { phone.files(::upload) },
                        sign(Icons.Poll, "Poll") { sheets.show(ChatOver.Poll) },
                        sign(Icons.Tasks, "Link a task") { insert("#") },
                        sign(Icons.AddStep, "New task") { go.open(Over.Make(time = false)) },
                        sign(Icons.At, "Mention") { insert("@") },
                    ),
                    Modifier.padding(horizontal = 16.dp).padding(bottom = 12.dp),
                )
            }
            ChatOver.Bell -> if (data != null) BellSheet(data.chat, data.writers, data.chosen, { sheets.show(ChatOver.Writers) }, sheets::closed)
            ChatOver.Writers -> data?.writers?.let { WritersSheet(channel, it, sheets::closed) }
            ChatOver.Poll -> PollSheet(channel, thread, sheets::closed)
            is ChatOver.Remind -> RemindSheet(sheet.message, sheets::closed)
            ChatOver.Later -> WhenSheet("Send later", "Send it then", null, ::later, sheets::closed)
            ChatOver.Waiting -> WaitingSheet(channel, thread, { one -> stopEdit { actions.takeBack(one, ::rewrite) } }, sheets::closed)
            ChatOver.Pins -> KeptSheet(channel, deeds::jump, sheets::closed)
        }
    }
}

/** Opens an address, or says that nothing on this phone can. */
internal fun openLink(address: String, browser: UriHandler, actions: Actions) = try {
    browser.openUri(address)
} catch (_: IllegalArgumentException) {
    actions.refuse("No app on this phone opens that")
}

/** Puts [text] where the cursor is. */
internal fun TextFieldState.put(text: String) = edit {
    val from = selection.min
    replace(from, selection.max, text)
    placeCursorBeforeCharAt(from + text.length)
}

/** A file that is not sent yet. What went wrong stands here until it is tried again or taken back. */
@Composable
internal fun GoingRow(file: Going, modifier: Modifier = Modifier, onRetry: () -> Unit, onCancel: () -> Unit) = Row(
    modifier.fillMaxWidth().heightIn(min = 48.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    val name = file.voice?.let { "your voice message, ${voiceClock(it)}" } ?: file.name
    val words = Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }
    if (file.error == null) {
        Quiet("Sending $name", words.pulses(), 13.5f)
        file.percent?.let { Quiet("$it%", Modifier.clearAndSetSemantics { }, 13.5f) }
    } else {
        Text(file.error, words, LoomisTheme.colors.bad.text, style = type(13.5f))
        TextAction("Try again", onRetry)
    }
    IconAction(Icons.Close, "Do not send $name", onCancel, size = 18.dp, tint = LoomisTheme.colors.quiet)
}

/** Whether the person a reply is to hears of it. */
@Composable
private fun TellSwitch(who: String, on: Boolean, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    Box(
        Modifier.press(onClick, CircleShape, role = Role.Switch).semantics {
            contentDescription = "Notify $who"
            toggleableState = ToggleableState(on)
        }.background(if (on) colors.info.fill else colors.track, CircleShape).heightIn(min = 48.dp).padding(horizontal = 14.dp),
        Alignment.Center,
    ) { Text(if (on) "@ On" else "@ Off", Modifier.clearAndSetSemantics { }, if (on) colors.info.text else colors.quiet, style = type(13.5f, Strong), maxLines = 1) }
}

/** What was pinned last, and the way to all of it. */
@Composable
private fun PinBar(data: ChatData, onClick: () -> Unit) = Row(
    Modifier.fillMaxWidth().tap(onClick).semantics { contentDescription = count(data.pins, "pinned message") }.underline().heightIn(min = 48.dp).padding(horizontal = 16.dp),
    Arrangement.spacedBy(10.dp),
    Alignment.CenterVertically,
) {
    Icon(Icons.Pin, null, Modifier.size(17.dp), tint = LoomisTheme.colors.link)
    val last = data.messages.lastOrNull { it.pinned }?.said?.ifBlank { null } ?: "Pinned messages"
    Text(last, Modifier.weight(1f).clearAndSetSemantics { }, style = type(14f), maxLines = 1, overflow = TextOverflow.Ellipsis)
    if (data.pins > 1) Quiet("${data.pins}", Modifier.clearAndSetSemantics { }, 13f)
}

/** Above the first message: whose chat it is, or what the channel is for. */
@Composable
private fun Start(chat: Chat) = Column(Modifier.fillMaxWidth().padding(start = 6.dp, end = 6.dp, top = 28.dp, bottom = 10.dp)) {
    if (chat.kind == ChannelKind.Direct) Box(Modifier.padding(bottom = 14.dp)) { ChatMark(chat, 76.dp) }
    Text(chat.name, style = type(25f, Strong, -0.03f, 1.2f))
    val about = when {
        chat.topic.isNotEmpty() -> chat.topic
        chat.person != null -> "This is the start of your messages with ${chat.person.first}."
        else -> "This is the start of ${chat.name}."
    }
    Quiet(about, Modifier.padding(top = 4.dp), 15f)
}

/** What can be done to the words being written, and what goes between them. */
@Composable
private fun Marks(words: TextFieldState, onMention: () -> Unit, onEmoji: () -> Unit, onLater: (() -> Unit)?) = Row(Modifier.arrives().horizontalScroll(rememberScrollState()).padding(horizontal = 6.dp)) {
    val sign = @Composable { icon: ImageVector, name: String, act: () -> Unit -> IconAction(icon, name, act, size = 19.dp, tint = LoomisTheme.colors.text2) }
    sign(Icons.Bold, "Bold") { words.mark("**") }
    sign(Icons.Italic, "Italic") { words.mark("*") }
    sign(Icons.Struck, "Strike through") { words.mark("~~") }
    sign(Icons.Code, "Code") { words.mark("`") }
    sign(Icons.Hidden, "Hide until pressed") { words.mark("||") }
    sign(Icons.At, "Mention someone", onMention)
    sign(Icons.Smile, "Emoji", onEmoji)
    if (onLater != null) sign(Icons.Clock, "Send later", onLater)
}

/** Calls the person, or shows who is in the call and the way in. */
@Composable
private fun CallButton(chat: Chat) {
    val go = LocalGo.current
    val own by LocalCalling.current.own.collectAsStateWithLifecycle()
    val runs = chat.inCall.isNotEmpty()
    val person = chat.person
    val label = if (own?.channel == chat.id) "Open the call" else if (runs || person == null) "Join the call" else "Call ${person.name}"
    IconAction(Icons.Phone, label, { if (own?.channel == chat.id) go.call() else go.ring(chat) }, size = 21.dp, tint = if (runs) LoomisTheme.colors.ok.text else LoomisTheme.colors.text)
}

/** Calls the person of a chat, or leads into the call of a channel or one that runs. */
private fun Go.ring(chat: Chat) {
    val person = chat.person
    if (person == null || chat.inCall.isNotEmpty()) open(Over.Join(chat.id)) else dial(person, chat.status ?: Status(person.presence))
}

/** Whose chat this is. A press on a person opens what one can do with them, on a channel its page. */
@Composable
private fun Head(chat: Chat, answers: Boolean, modifier: Modifier) {
    val go = LocalGo.current
    val person = chat.person?.takeIf { !answers }
    val opens: (() -> Unit)? = when {
        person != null -> ({ go.open(Over.Someone(person.id, chat.id)) })
        !answers && chat.kind != ChannelKind.Direct -> ({ go.channel(chat.id) })
        else -> null
    }
    val about = when {
        answers -> "in ${chat.name}"
        chat.status != null -> chat.status.line(LocalHere.current)
        chat.kind == ChannelKind.Client -> "Shared with a client"
        chat.kind == ChannelKind.Private -> "${count(chat.people, "member")}, private"
        else -> count(chat.people, "member")
    }
    Row(
        modifier.then(if (opens == null) Modifier else Modifier.press(opens, Corners.Small, label = "About ${chat.name}"))
            .heightIn(min = 48.dp).padding(horizontal = 4.dp),
        Arrangement.spacedBy(11.dp),
        Alignment.CenterVertically,
    ) {
        if (!answers && chat.kind == ChannelKind.Direct) ChatMark(chat, 36.dp)
        Column {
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
    }
}

/** Newest at the bottom, where the list starts. */
@Composable
private fun Messages(data: ChatData, finder: Finder, news: News?, talk: Talk, modifier: Modifier) {
    val loomis = LocalActions.current.loomis
    val here = LocalHere.current
    LazyColumn(modifier, finder.list, PaddingValues(start = 14.dp, end = 14.dp, top = 14.dp, bottom = 8.dp), reverseLayout = true) {
        if (data.typing.isNotEmpty()) {
            item("typing") {
                val who = data.typing.map { it.substringBefore(' ') }
                val text = if (who.size == 1) "${who[0]} is typing" else "${who.dropLast(1).joinToString()} and ${who.last()} are typing"
                Row(
                    Modifier.padding(start = 42.dp, top = 10.dp).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
                    Arrangement.spacedBy(9.dp),
                    Alignment.CenterVertically,
                ) {
                    Waiting(Modifier.clearAndSetSemantics { }, 6.dp)
                    Quiet(text, size = 13.5f)
                }
            }
        }
        val all = data.messages
        val root = data.root
        items(all.size, key = { all[all.lastIndex - it].id }) {
            val at = all.lastIndex - it
            val message = all[at]
            val new = message.id == news?.id
            val before = all.getOrNull(at - 1) ?: root
            val day = dayOf(message.createdMs, here)
            // Of the first one here it is only known once nothing older can come.
            val turns = if (before == null) !data.older else dayOf(before.createdMs, here) != day
            Column(moves()) {
                if (turns) DayLine(day, here)
                if (new) NewLine()
                Bubble(message, turns || new || begins(message, all.getOrNull(at - 1)), data.chat.id, data.thread != null, message.id == finder.lit, talk)
            }
        }
        if (data.older) {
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
        }
        if (root != null) {
            item("answers") { Quiet(if (all.isEmpty()) "No replies yet" else replies(max(all.size, root.replies)), Modifier.padding(start = 40.dp, top = 14.dp), 13f) }
            item(root.id) {
                Column {
                    DayLine(dayOf(root.createdMs, here), here)
                    Bubble(root, true, data.chat.id, true, root.id == finder.lit, talk)
                }
            }
        } else if (!data.older) {
            item("start") { Start(data.chat) }
        }
    }
}

/** The day on which what stands below it was written. */
@Composable
private fun DayLine(day: Int, here: Here) = Box(Modifier.fillMaxWidth().padding(top = 18.dp, bottom = 2.dp), Alignment.Center) {
    val colors = LoomisTheme.colors
    Text(
        pastDay(day, dayOf(nowMs(), here)),
        Modifier.semantics { heading() },
        colors.quiet,
        style = type(12.5f, Medium),
    )
}

/** What stands below this was not read yet. */
@Composable
private fun NewLine() {
    val red = LoomisTheme.colors.bad
    Row(Modifier.fillMaxWidth().padding(top = 14.dp, bottom = 2.dp).semantics(mergeDescendants = true) { heading() }, Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
        val line = Modifier.weight(1f).height(1.dp).background(red.mark.copy(alpha = 0.4f))
        Box(line)
        Text("New", color = red.text, style = type(12.5f, Strong))
        Box(line)
    }
}

/** Says what is new above, leads there, and marks it read. */
@Composable
private fun NewBar(data: ChatData, list: LazyListState, news: News?, onJump: (String) -> Unit, onRead: () -> Unit, modifier: Modifier) {
    val colors = LoomisTheme.colors
    val above by remember(data, news) {
        derivedStateOf {
            val at = news?.let { data.placeOf(it.id) }
            val top = list.layoutInfo.visibleItemsInfo.lastOrNull()?.index
            // One that is not even loaded lies further up still.
            if (news == null || top == null) null else at == null || at > top
        }
    }
    // Once the line has been on screen the bar has done its work.
    var met by rememberSaveable(news?.id) { mutableStateOf(false) }
    LaunchedEffect(above) { if (above == false) met = true }
    if (news == null || met || above != true) return
    Row(
        modifier.padding(horizontal = 12.dp, vertical = 8.dp).fillMaxWidth().floats(CircleShape).background(colors.info.fill, CircleShape).padding(horizontal = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.weight(1f).press({ onJump(news.id) }, CircleShape, label = "Go to the first new message").heightIn(min = 48.dp).padding(horizontal = 12.dp), Alignment.CenterStart) {
            val count = if (data.firstNew == news.id) data.news else news.count
            Text("$count new since ${moment(news.sinceMs, LocalHere.current).inside}", color = colors.info.text, style = type(14f, Strong), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        TextAction("Mark read", onRead, color = colors.info.text)
    }
}

/** The ways out of older messages: back to where one was, and down to the newest. */
@Composable
private fun Ways(data: ChatData, finder: Finder, modifier: Modifier) {
    val scope = rememberCoroutineScope()
    val still = LocalReducedMotion.current
    val up by remember { derivedStateOf { finder.list.firstVisibleItemIndex > 4 } }
    LaunchedEffect(up) { if (!up && finder.lit == null) finder.back = null }
    Column(modifier.padding(bottom = 10.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
        if (finder.looking) Way(null, "Looking for the message") { }
        if (finder.back != null) Way(Icons.Back, "Back to where I was") { scope.launch { finder.goBack() } }
        if (up) {
            Way(Icons.Down, if (data.news > 0) "Jump to newest, ${data.news} new" else "Jump to newest") {
                finder.back = null
                scope.launch { if (still || finder.list.firstVisibleItemIndex > 30) finder.list.scrollToItem(0) else finder.list.animateScrollToItem(0) }
            }
        }
    }
}

@Composable
private fun Way(icon: ImageVector?, text: String, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.press(onClick, CircleShape, enabled = icon != null).floats(CircleShape).background(colors.card, CircleShape).border(1.5.dp, colors.line, CircleShape)
            .heightIn(min = 48.dp).padding(horizontal = 17.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        if (icon == null) Waiting(Modifier.clearAndSetSemantics { }, 6.dp) else Icon(icon, null, Modifier.size(17.dp))
        Text(text, style = type(14f, Medium), maxLines = 1)
    }
}

/** Something to put into a message, or to open from its field. */
@Composable
internal fun Pill(text: String, onClick: () -> Unit) {
    val info = LoomisTheme.colors.info
    Box(Modifier.press(onClick, CircleShape).background(info.fill, CircleShape).heightIn(min = 48.dp).widthIn(max = 280.dp).padding(horizontal = 15.dp), Alignment.Center) {
        PicturedText(text, color = info.text, style = type(14f, Medium), maxLines = 1)
    }
}

/** People after an @, tasks after a #, emoji after a colon. */
@Composable
private fun Suggestions(words: TextFieldState, data: ChatData?, onPerson: (Person) -> Unit, onTask: (Task) -> Unit) {
    val loomis = LocalActions.current.loomis
    val colors = LoomisTheme.colors
    val scope = rememberCoroutineScope()
    val people = data?.people.orEmpty()
    val tag by remember { derivedStateOf { if (words.selection.collapsed) tagAt(words.text.substring(0, words.selection.start)) else null } }
    val word = tag?.drop(1).orEmpty()
    val named = if (tag?.startsWith('@') == true) people.filter { it.name.contains(word, ignoreCase = true) }.take(6) else emptyList()
    val size = data?.shout?.takeIf { tag?.startsWith('@') == true }
    val told = if (size == null) emptyList() else listOf("everyone" to size.everyone, "here" to size.here).filter { it.first.startsWith(word, ignoreCase = true) }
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
    val emoji by produceState(emptyList<Emoji>(), tag) {
        value = if (tag?.startsWith(':') != true) emptyList() else loomis.call(Call.FindEmoji(word)).read(ListSerializer(Emoji.serializer())).orEmpty().take(12)
    }
    if (named.isEmpty() && told.isEmpty() && tasks.isEmpty() && emoji.isEmpty()) return

    fun put(text: String) = words.edit {
        val end = selection.start
        val from = end - (tag?.length ?: 0)
        replace(from, end, "$text ")
        placeCursorBeforeCharAt(from + text.length + 1)
    }
    LazyRow(contentPadding = PaddingValues(horizontal = 14.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(named, key = { it.id }) { person ->
            Pill(person.among(people)) {
                onPerson(person)
                put("@${person.first}")
            }
        }
        items(told, key = { it.first }) { (name, size) -> Pill("@$name, tells $size") { put("@$name") } }
        items(tasks, key = { it.id }) { task ->
            Pill("${task.key} ${task.title}") {
                onTask(task)
                put(task.key)
            }
        }
        items(emoji, key = { it.glyph }) { one ->
            Pill("${one.glyph} ${one.name}") {
                put(one.glyph)
                scope.launch { loomis.call(Call.UsedEmoji(one.glyph)) }
            }
        }
    }
}
