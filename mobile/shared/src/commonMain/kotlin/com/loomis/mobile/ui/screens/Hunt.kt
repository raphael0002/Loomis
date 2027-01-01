package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Extra
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.FoundMessage
import com.loomis.mobile.ui.model.FoundMessages
import com.loomis.mobile.ui.model.Piece
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.jsonSaver
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.msAt
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.soft
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import kotlinx.serialization.Serializable

/** How long nothing is typed before the server is asked. */
private const val TYPING_MS = 220L

/** Chats that are found by their name stand above the messages, but do not hide them. */
private const val CHATS_SHOWN = 5

/** What narrows a search besides its words. */
@Serializable
internal data class Narrow(val from: String? = null, val channel: String? = null, val files: Boolean = false, val before: Int? = null) {
    val any get() = this != Narrow()

    fun asks(text: String, here: Here, skip: Int = 0) = Extra.SearchMessages(text, channel, from, files, before?.let { msAt(it, 0, here) }, skip)
}

internal enum class Sieve { From, In, Files, Before }

/** What [text] asks for beside its words once such a word is whole, as "from:" or "has:file"; and the text without it. */
internal fun askedBy(text: String): Pair<Sieve, String>? {
    val kept = text.trimEnd()
    val word = kept.takeLastWhile { !it.isWhitespace() }
    val sieve = when (word.lowercase()) {
        "from:" -> Sieve.From
        "in:" -> Sieve.In
        "before:" -> Sieve.Before
        "has:file", "has:files" -> Sieve.Files
        else -> return null
    }
    return sieve to kept.dropLast(word.length)
}

/** What stands above the results. */
internal fun FoundMessages?.note(asking: Boolean): String? = when {
    asking -> "Looking through every message…"
    this == null -> null
    idle -> "Type a little more to look through every message."
    offline -> "No connection. These are the messages on this phone."
    items.isEmpty() -> "Nothing found."
    else -> null
}

/** The way to the search on the list of chats, which looks like the field it leads to. */
@Composable
internal fun HuntField(onClick: () -> Unit, modifier: Modifier = Modifier) = Row(
    modifier.fillMaxWidth().press(onClick, Corners.Card).semantics { contentDescription = "Search messages" }.soft(),
    Arrangement.spacedBy(10.dp),
    Alignment.CenterVertically,
) {
    Icon(Icons.Search, null, Modifier.size(18.dp), tint = LoomisTheme.colors.quiet)
    Text("Search messages", color = LoomisTheme.colors.quiet, style = type(16f), maxLines = 1)
}

/** Looks through messages, at first only those of [channel] if there is one. */
@Composable
internal fun HuntPage(channel: String?) {
    Watch(Screen.Chats)
    val go = LocalGo.current
    val loomis = LocalActions.current.loomis
    val here = LocalHere.current
    val focus = remember { FocusRequester() }
    val words = rememberTextFieldState()
    var narrow by rememberSaveable(stateSaver = jsonSaver(Narrow.serializer())) { mutableStateOf(Narrow(channel = channel)) }
    var found by remember { mutableStateOf<FoundMessages?>(null) }
    var asking by remember { mutableStateOf(false) }
    // Another number asks for the next part of the same search.
    var parts by remember(words.text.toString(), narrow) { mutableIntStateOf(1) }
    val sheets = remember { Sheets<Sieve>() }
    val text = words.text.trim().toString()
    LaunchedEffect(Unit) { if (words.text.isEmpty()) focus.requestFocus() }
    LaunchedEffect(Unit) {
        snapshotFlow { words.text.toString() }.drop(1).collect { typed ->
            val (sieve, rest) = askedBy(typed) ?: return@collect
            words.setTextAndPlaceCursorAtEnd(rest)
            if (sieve == Sieve.Files) narrow = narrow.copy(files = true) else sheets.show(sieve)
        }
    }
    LaunchedEffect(text, narrow, parts) {
        val before = found?.takeIf { parts > 1 }
        delay(if (before == null) TYPING_MS else 0)
        asking = true
        val got = loomis.call(narrow.asks(text, here, before?.items?.size ?: 0)).read(FoundMessages.serializer())
        asking = false
        found = when {
            before == null || got == null -> got
            // Without an answer there is nothing more to add.
            got.offline -> before.copy(more = false, offline = true)
            else -> got.copy(items = (before.items + got.items).distinctBy { it.place.message })
        }
    }
    val chats by loomis.chats.collectAsStateWithLifecycle()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground).statusBarsPadding().imePadding()) {
        Row(Modifier.padding(start = 16.dp, end = 8.dp, bottom = 10.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            SoftField(words, "Search messages", Modifier.weight(1f).focusRequester(focus), one = true, keyboard = KeyboardOptions(imeAction = ImeAction.Search))
            TextAction("Cancel", go::back, color = LoomisTheme.colors.text, size = 15f)
        }
        Sieves(narrow, { narrow = it }, sheets::show)
        val named = if (narrow.any || text.isEmpty()) emptyList() else chats?.chats.orEmpty().filter { it.name.contains(text, ignoreCase = true) }.take(CHATS_SHOWN)
        val note = found.note(asking && parts == 1)
        val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = 30.dp + under)) {
            items(named, key = { "chat ${it.id}" }) { chat -> LinkRow(chat.name, null, { go.chat(chat.id) }, height = 58.dp) { ChatMark(chat, 36.dp) } }
            if (note != null) item("note") { Quiet(note, Modifier.padding(horizontal = 16.dp, vertical = 14.dp).semantics { liveRegion = LiveRegionMode.Polite }, 15f) }
            val items = found?.items.orEmpty()
            if (items.isNotEmpty()) {
                item("messages") { Quiet("Messages", Modifier.padding(start = 16.dp, top = 10.dp, bottom = 4.dp).semantics { heading() }) }
            }
            items(items, key = { it.place.message.orEmpty() }) { one -> FoundRow(one, here) { go.chat(one.place.channel, one.place.thread, one.place.message) } }
            if (found?.more == true) item("more") { TextAction(if (asking) "Looking…" else "Show older messages", { if (!asking) parts++ }, Modifier.padding(horizontal = 8.dp)) }
        }
    }
    key(sheets.open) { SieveSheet(sheets.open, narrow, { narrow = it }, sheets::closed) }
}

/** What narrows the search. A press on one that is set takes it off. */
@Composable
private fun Sieves(narrow: Narrow, onChange: (Narrow) -> Unit, onAsk: (Sieve) -> Unit) {
    val here = LocalHere.current
    val me = LocalSession.current.me
    val chats by LocalActions.current.loomis.chats.collectAsStateWithLifecycle()
    val from = narrow.from?.let { id -> if (id == me.id) "you" else chats?.people?.find { it.person.id == id }?.person?.first ?: "someone" }
    val place = narrow.channel?.let { id -> chats?.chats?.find { it.id == id }?.name ?: "one chat" }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp).padding(bottom = 8.dp), Arrangement.spacedBy(8.dp)) {
        ChipButton(if (from == null) "From" else "From $from", from != null, { if (from == null) onAsk(Sieve.From) else onChange(narrow.copy(from = null)) })
        ChipButton(if (place == null) "In" else "In $place", place != null, { if (place == null) onAsk(Sieve.In) else onChange(narrow.copy(channel = null)) })
        ChipButton("Has files", narrow.files, { onChange(narrow.copy(files = !narrow.files)) })
        val before = narrow.before
        ChipButton(if (before == null) "Before" else "Before ${shortDay(before, here.today)}", before != null, { if (before == null) onAsk(Sieve.Before) else onChange(narrow.copy(before = null)) })
    }
}

@Composable
private fun SieveSheet(sieve: Sieve?, narrow: Narrow, onChange: (Narrow) -> Unit, onClosed: () -> Unit) {
    val me = LocalSession.current.me
    val chats by LocalActions.current.loomis.chats.collectAsStateWithLifecycle()
    when (sieve) {
        Sieve.From -> {
            val people = listOf(Option(me.id, "You") { Avatar(me, size = 36.dp) }) + chats?.people.orEmpty().map { Option(it.person.id, it.person.name) { Avatar(it.person, size = 36.dp) } }
            Picker("Written by", people, setOfNotNull(narrow.from), { onChange(narrow.copy(from = it)) }, onClosed)
        }
        Sieve.In -> Picker("Search in", chats?.chats.orEmpty().map { Option(it.id, it.name) { ChatMark(it, 36.dp) } }, setOfNotNull(narrow.channel), { onChange(narrow.copy(channel = it)) }, onClosed)
        Sieve.Before -> DaySheet("Written before", narrow.before, LocalHere.current.today, { onChange(narrow.copy(before = it)) }, onClosed, past = true)
        Sieve.Files, null -> Unit
    }
}

@Composable
private fun FoundRow(one: FoundMessage, here: Here, onOpen: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(Modifier.fillMaxWidth().tap(onOpen, label = "Go to the message").heightIn(min = 64.dp).padding(horizontal = 16.dp, vertical = 9.dp), Arrangement.spacedBy(12.dp)) {
        Avatar(one.author, size = 36.dp)
        Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(one.author?.first ?: "Former member", Modifier.alignByBaseline(), style = type(14.5f, Strong), maxLines = 1)
                val where = one.place.name + if (one.place.thread != null) ", in a thread" else ""
                Text(where, Modifier.weight(1f).alignByBaseline(), colors.quiet, style = type(12.5f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Quiet(moment(one.createdMs, here), Modifier.alignByBaseline(), 12.5f)
            }
            Text(one.text.marked(), color = colors.text2, style = type(14.5f), maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** A found text with the words that were looked for marked. */
@Composable
internal fun List<Piece>.marked(): AnnotatedString {
    val style = SpanStyle(LoomisTheme.colors.info.text, fontWeight = Medium)
    return buildAnnotatedString { forEach { if (it.hit) withStyle(style) { append(it.text) } else append(it.text) } }
}
