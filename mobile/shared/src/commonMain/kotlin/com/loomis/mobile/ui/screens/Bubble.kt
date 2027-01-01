package com.loomis.mobile.ui.screens

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.Block
import com.loomis.mobile.ui.model.CallLine
import com.loomis.mobile.ui.model.CallWent
import com.loomis.mobile.ui.model.File
import com.loomis.mobile.ui.model.FileKind
import com.loomis.mobile.ui.model.Message
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Quote
import com.loomis.mobile.ui.model.Replied
import com.loomis.mobile.ui.model.RepliedState
import com.loomis.mobile.ui.model.Span
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Clear
import com.loomis.mobile.ui.parts.EmojiPill
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalOwnEmoji
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.PicturedText
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.StatusMark
import com.loomis.mobile.ui.parts.Swipe
import com.loomis.mobile.ui.parts.Swiped
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.fileSize
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.ownPictures
import com.loomis.mobile.ui.parts.pictured
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.timeOf
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.Tone
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.type

private val TheirShape = RoundedCornerShape(19.dp, 19.dp, 19.dp, 7.dp)
private val OwnShape = RoundedCornerShape(19.dp, 19.dp, 7.dp, 19.dp)

/** How wide a message is that carries more than words, and the most any is where there is room. */
private val CARRIES = 290.dp
private val WIDEST = 520.dp

internal fun replies(n: Int) = if (n == 1) "1 reply" else "$n replies"

/** What can be done with a message where it stands. */
internal interface Talk {
    fun about(message: Message)
    fun reply(message: Message)
    fun jump(id: String)
    fun react(message: Message)
    fun who(message: Message)
    fun follow(link: Follow)

    /** Joins the call of this line, or calls back. */
    fun call(message: Message)
}

/** What a press on some words leads to. */
internal sealed interface Follow {
    data class Task(val id: String) : Follow
    data class Message(val id: String) : Follow

    /** [words] are what stands for [address] in the text. */
    data class Address(val address: String, val words: String) : Follow {
        /** The words say something else than where they lead. */
        val asks get() = words.trim().removeSuffix("/") != address.removeSuffix("/").removePrefix("mailto:")
    }
}

/**
 * One message with what hangs on it. The first of a group says who and when; one that is [lit] was
 * just jumped to. It is drawn again only when one of these changes, not with every change to its chat.
 */
@Composable
internal fun Bubble(message: Message, first: Boolean, channel: String, inThread: Boolean, lit: Boolean, talk: Talk) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val here = LocalHere.current
    val mine = message.mine
    val side = if (mine) Alignment.End else Alignment.Start
    val glow by animateColorAsState(if (lit) colors.info.fill else colors.ground, tween(if (lit) 0 else 600))
    if (message.call != null) return Called(message, message.call, channel, talk)
    if (message.event != null) return Happened(message, glow, talk)
    val author = message.author?.let { Modifier.press({ go.open(Over.Someone(it.id, channel)) }, CircleShape, label = "Open ${it.name}") } ?: Modifier
    val answer = if (message.canAnswer) Swipe("Reply", colors.ownBubble, Icons.Reply) { talk.reply(message) } else null
    Swiped(right = null, left = answer) {
        Column(
            Modifier.fillMaxWidth().background(glow, Corners.Small).padding(top = if (first) 15.dp else 3.dp, bottom = 1.dp).alpha(if (message.sending) 0.55f else 1f),
            horizontalAlignment = side,
        ) {
            if (first && !mine) {
                Row(Modifier.padding(start = 42.dp, bottom = 4.dp), Arrangement.spacedBy(5.dp)) {
                    Text(message.author?.first ?: "Former member", color = colors.text2, style = type(12.5f, Strong))
                    Quiet(timeOf(message.createdMs, here), size = 12.5f)
                }
            } else if (first) {
                Quiet(timeOf(message.createdMs, here), Modifier.padding(end = 4.dp, bottom = 4.dp), 12.5f)
            }
            Row(Modifier.fillMaxWidth(0.88f).align(side), Arrangement.spacedBy(8.dp, side)) {
                if (!mine) if (first) Avatar(message.author, author.align(Alignment.Bottom), 32.dp) else Spacer(Modifier.width(32.dp))
                Column(Modifier.weight(1f, fill = false).widthIn(max = WIDEST), Arrangement.spacedBy(5.dp), side) {
                    if (message.deleted) {
                        Quiet("This message was deleted", Modifier.border(1.dp, colors.edge, if (mine) OwnShape else TheirShape).padding(horizontal = 13.dp, vertical = 9.dp), 14.5f)
                    } else {
                        Said(message, talk)
                    }
                    if (message.replies > 0 && !inThread) {
                        TextAction(replies(message.replies), { go.chat(channel, message.id) }, Modifier.offset(x = if (mine) 12.dp else (-12).dp))
                    }
                }
            }
        }
    }
}

/** The words of a message with all that it carries, and the marks on it. */
@Composable
private fun Said(message: Message, talk: Talk) {
    val colors = LoomisTheme.colors
    val own = message.mine
    val touch = remember(message.body, message.shared) { Touch() }
    val bare = message.large && message.shared == null
    val (pictures, others) = message.files.partition { it.shows }
    val carries = message.task != null || message.poll != null || others.isNotEmpty()
    val hold = { talk.about(message) }
    if (carries || message.reply != null || message.shared != null || (message.text.isNotEmpty() && !bare)) {
        val ink = if (own) Color.White else colors.text
        Column(
            Modifier.message(message, talk, touch).then(if (carries) Modifier.width(CARRIES) else Modifier).then(ground(own))
                // The way to a message passed on is as tall as a finger, and brings its own room.
                .padding(start = 10.dp, end = 10.dp, top = 9.dp, bottom = if (message.shared?.place == null) 9.dp else 0.dp),
            Arrangement.spacedBy(7.dp),
        ) {
            val inside = Modifier.padding(horizontal = 3.dp)
            message.reply?.let { Quoted(it, own, talk) }
            if (message.text.isNotEmpty() && !bare) Column(inside, Arrangement.spacedBy(6.dp)) { Words(message.body, ink, own, touch, talk::follow) }
            message.shared?.let { Box(inside) { Passed(it, ink, own, talk, touch) } }
            message.task?.let { TaskTile(it, hold) }
            message.poll?.let { PollCard(message.id, it, own) }
            others.forEach { if (it.voice != null) VoiceTile(it, own, hold) else FileTile(it, message.files, hold) }
        }
    }
    if (bare) Box(Modifier.message(message, talk, touch)) { PicturedText(message.text, style = type(38f, line = 1.25f)) }
    pictures.forEach { PictureTile(it, message.files, hold) }
    if (message.edited) Quiet("Edited", Modifier.padding(horizontal = 3.dp), 12f)
    if (message.decided) Mark(Icons.Decision, "Decision", colors.ok)
    if (message.pinned) Mark(Icons.Pin, "Pinned", colors.neutral)
    if (message.reactions.isNotEmpty()) Reactions(message, talk)
}

/** What a message stands on: one's own on the colour of this app, all others on a card. */
@Composable
private fun ground(own: Boolean): Modifier {
    val colors = LoomisTheme.colors
    return if (own) Modifier.background(colors.ownBubble, OwnShape) else Modifier.background(colors.card, TheirShape).border(1.dp, colors.line, TheirShape)
}

/** What lies within a message: a little darker on a card, a little lighter on one's own colour. */
@Composable
internal fun inset(own: Boolean): Color = if (own) Color.White.copy(alpha = 0.14f) else LoomisTheme.colors.soft

/** Pressed or held, a message shows what can be done with it. A press on a link in it opens that. */
@Composable
private fun Modifier.message(message: Message, talk: Talk, touch: Touch): Modifier {
    val haptics = LocalHaptics.current
    val shape = if (message.mine) OwnShape else TheirShape
    // A screen reader has no finger on the words: what they lead to stands among its actions.
    val more = remember(message, talk, touch) {
        val bodies = listOf(message.body, message.shared?.body.orEmpty())
        buildList {
            if (message.canAnswer) add(CustomAccessibilityAction("Reply") { talk.reply(message); true })
            bodies.flatMap { it.leads() }.forEach { (words, link) -> add(CustomAccessibilityAction("Open $words") { talk.follow(link); true }) }
            if (bodies.any { body -> body.lines().flatten().any { it.hidden } }) add(CustomAccessibilityAction("Show hidden text") { touch.all = true; true })
        }
    }
    return press({ touch.under()?.invoke() ?: talk.about(message) }, shape, label = "What you can do", holdLabel = "What you can do") {
        haptics.dragStart()
        talk.about(message)
    }.semantics { customActions = more }.onGloballyPositioned { touch.ground = it }.pointerInput(touch) {
        awaitEachGesture {
            touch.at = awaitFirstDown(requireUnconsumed = false, PointerEventPass.Initial).position
            // The press is told of its end before this is, and the next one may come without a finger.
            do { val event = awaitPointerEvent(PointerEventPass.Final) } while (event.changes.any { it.pressed })
            touch.at = null
        }
    }
}

/** A finger on a message, and the words there that lead somewhere. The message itself is pressed and held all the same. */
@Stable
internal class Touch {
    /** Hidden words that were opened, by where they stand. */
    var opened by mutableStateOf(emptySet<String>())

    /** All of them were. */
    var all by mutableStateOf(false)
    var ground: LayoutCoordinates? = null
    var at: Offset? = null
    val lines = mutableSetOf<Line>()

    /** What a press where the finger is leads to. */
    fun under(): (() -> Unit)? {
        val (ground, at) = (ground?.takeIf { it.isAttached } ?: return null) to (at ?: return null)
        return lines.firstNotNullOfOrNull { it.under(ground, at) }
    }
}

/** A run of words, and the parts of it that a press [does][Lead.act] something with. */
internal class Line {
    var place: LayoutCoordinates? = null
    var layout: TextLayoutResult? = null
    var leads = emptyList<Lead>()

    fun under(ground: LayoutCoordinates, at: Offset): (() -> Unit)? {
        val layout = layout ?: return null
        val here = (place?.takeIf { it.isAttached } ?: return null).localPositionOf(ground, at)
        val end = layout.layoutInput.text.length
        return leads.find { lead -> (lead.from until minOf(lead.to, end)).any { here in layout.getBoundingBox(it) } }?.act
    }
}

internal class Lead(val from: Int, val to: Int, val act: () -> Unit)

/** Its runs of words, without code. */
private fun List<Block>.lines(): List<List<Span>> = flatMap {
    when (it) {
        is Block.Text -> listOf(it.spans)
        is Block.Quote -> listOf(it.spans)
        is Block.Items -> it.items
        is Block.Code -> emptyList()
    }
}

/** All the words of the link that the words at [at] belong to: a mark within them does not end it. */
internal fun List<Span>.label(at: Int): String {
    val link = this[at].link
    val from = (at downTo 0).takeWhile { this[it].link == link }.last()
    return drop(from).takeWhile { it.link == link }.joinToString("") { it.text }
}

private fun List<Span>.lead(at: Int): Follow? {
    val span = this[at]
    return when {
        span.task != null -> Follow.Task(span.task)
        span.message != null -> Follow.Message(span.message)
        span.link != null -> Follow.Address(span.link, label(at))
        else -> null
    }
}

/** What the words lead to, each once and with its own words. Hidden ones do not tell. */
internal fun List<Block>.leads(): List<Pair<String, Follow>> = lines().flatMap { spans ->
    spans.indices.mapNotNull { at ->
        val lead = if (spans[at].hidden) null else spans.lead(at)
        lead?.let { (if (it is Follow.Address) it.words else spans[at].text) to it }
    }
}.distinct()

@Composable
private fun Mark(icon: ImageVector, text: String, tone: Tone) = Row(
    Modifier.background(tone.fill, round(8)).padding(horizontal = 8.dp, vertical = 3.dp),
    Arrangement.spacedBy(5.dp),
    Alignment.CenterVertically,
) {
    Icon(icon, null, Modifier.size(14.dp), tint = tone.text)
    Text(text, color = tone.text, style = type(12f, Strong))
}

/** "Ravi pinned a message", which leads there. All one may do with it is delete it. */
@Composable
private fun Happened(message: Message, glow: Color, talk: Talk) {
    val to = message.reply?.takeIf { it.state == RepliedState.Here }
    val about = { talk.about(message) }.takeIf { message.canDelete }
    Box(
        Modifier.fillMaxWidth().background(glow, Corners.Small)
            .press(
                { if (to != null) talk.jump(to.id) else about?.invoke() },
                Corners.Small,
                enabled = to != null || about != null,
                label = if (to != null) "Go to the message" else null,
                holdLabel = "What you can do".takeIf { about != null },
                onHold = about,
            )
            .heightIn(min = 48.dp).padding(horizontal = 20.dp, vertical = 5.dp),
        Alignment.Center,
    ) { Aside { Icon(Icons.Pin, null, Modifier.size(16.dp), tint = LoomisTheme.colors.quiet); Quiet("${message.event}, ${timeOf(message.createdMs, LocalHere.current)}", size = 13f) } }
}

/** What happened in a chat, told in its middle. */
@Composable
private fun Aside(content: @Composable RowScope.() -> Unit) = Row(
    Modifier.background(LoomisTheme.colors.neutral.fill, round(11)).heightIn(min = 34.dp).padding(horizontal = 12.dp),
    Arrangement.spacedBy(8.dp),
    Alignment.CenterVertically,
    content,
)

/** "24 minutes", for as long as a call was. */
internal fun lasted(ms: Long): String {
    val minutes = (ms.coerceAtLeast(0) / 60_000).toInt()
    return when {
        minutes == 0 -> "less than a minute"
        minutes < 60 -> count(minutes, "minute")
        minutes % 60 == 0 -> "${minutes / 60} h"
        else -> "${minutes / 60} h ${minutes % 60} min"
    }
}

/** How it is, or was, with a call. [here] is how many are in it now; who was in it is told where it is not clear anyway. */
internal fun CallLine.said(by: Person?, mine: Boolean, here: Int, named: Boolean = true): String {
    val who = by?.first ?: "Former member"
    return when (went) {
        CallWent.Runs -> "${if (mine) "You" else who} started a call${if (here > 1) " · $here people" else ""}"
        CallWent.Over -> {
            val from = metMs ?: beganMs
            val more = people.size - NAMED
            val length = "Call · ${lasted((endedMs ?: from) - from)}"
            if (!named) length else "$length · ${people.take(NAMED).joinToString { it.first }}${if (more > 0) " and $more more" else ""}"
        }
        CallWent.Missed -> if (mine) "Nobody answered your call" else "Missed call from $who"
    }
}

private const val NAMED = 3

/** The line of a call, with the way into it or back to whoever called. */
@Composable
private fun Called(message: Message, call: CallLine, channel: String, talk: Talk) {
    val colors = LoomisTheme.colors
    val own by LocalCalling.current.own.collectAsStateWithLifecycle()
    val chats by LocalActions.current.loomis.chats.collectAsStateWithLifecycle()
    val chat = chats?.chats?.find { it.id == channel }
    val missed = call.went == CallWent.Missed && !message.mine
    val act = when {
        chats?.voice != true -> null
        call.went == CallWent.Runs -> "Join".takeIf { own?.channel != channel }
        missed && message.author != null -> "Call back"
        else -> null
    }
    Box(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 5.dp), Alignment.Center) { Aside {
        if (call.went == CallWent.Missed) HangUp(Modifier.size(15.dp), if (missed) colors.bad.text else colors.quiet) else Icon(Icons.Phone, null, Modifier.size(15.dp), tint = colors.quiet)
        Quiet("${call.said(message.author, message.mine, chat?.inCall?.size ?: 0, named = chat?.person == null)}, ${timeOf(message.createdMs, LocalHere.current)}", Modifier.weight(1f, fill = false), 13f, if (missed) colors.bad.text else colors.quiet)
        if (act != null) TextAction(act, { talk.call(message) })
    } }
}

/** What a message replies to, within it. It is as tall while that is still on its way. */
@Composable
private fun Quoted(to: Replied, own: Boolean, talk: Talk) {
    val ink = if (own) Color.White else LoomisTheme.colors.text
    val second = if (own) ink.copy(alpha = 0.85f) else LoomisTheme.colors.quiet
    Column(
        Modifier.then(if (to.state == RepliedState.Here) Modifier.press({ talk.jump(to.id) }, Corners.Small, label = "Go to the message") else Modifier)
            .background(inset(own), Corners.Small).heightIn(min = 48.dp).padding(horizontal = 11.dp, vertical = 6.dp),
        Arrangement.Center,
    ) {
        when (to.state) {
            RepliedState.Here -> {
                Text(to.author?.first ?: "Former member", color = ink, style = type(13f, Strong), maxLines = 1)
                Text(to.text.replace('\n', ' '), color = second, style = type(13f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            RepliedState.Deleted -> Text("This message was deleted", color = second, style = type(13f))
            RepliedState.Loading -> Box(Modifier.size(150.dp, 12.dp).background(second.copy(alpha = 0.25f), CircleShape).semantics { contentDescription = "Loading" })
        }
    }
}

/** A message passed on, behind a line: who said it, what, its files, and a way there for whoever may read it. */
@Composable
private fun Passed(quote: Quote, ink: Color, own: Boolean, talk: Talk, touch: Touch) {
    val colors = LoomisTheme.colors
    val second = if (own) ink.copy(alpha = 0.85f) else colors.text2
    Column {
        Column(
            Modifier.drawBehind { drawLine(ink.copy(alpha = 0.35f), Offset(1.5.dp.toPx(), 0f), Offset(1.5.dp.toPx(), size.height), 3.dp.toPx(), StrokeCap.Round) }.padding(start = 13.dp),
            Arrangement.spacedBy(4.dp),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Forward, "Forwarded", Modifier.size(14.dp), tint = second)
                val at = quote.createdMs?.let { " · ${moment(it, LocalHere.current)}" }.orEmpty()
                Text(quote.author + at, color = second, style = type(13f, Strong))
            }
            if (quote.body.isNotEmpty()) Words(quote.body, ink, own, touch, talk::follow, "shared ")
            quote.files.forEach { if (it.shows) PictureTile(it, quote.files, null) else FileTile(it, quote.files, null) }
        }
        if (quote.place != null) {
            Row(
                Modifier.press({ talk.follow(Follow.Message(quote.id)) }, Corners.Small).heightIn(min = 48.dp),
                Arrangement.spacedBy(5.dp),
                Alignment.CenterVertically,
            ) {
                val lead = if (own) ink else colors.info.text
                Text("Open in ${quote.place.name}", Modifier.weight(1f, fill = false), lead, style = type(14f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Icon(Icons.Move, null, Modifier.size(14.dp), tint = lead)
            }
        }
    }
}

/** A message's text with its formatting, in [ink]. */
@Composable
private fun Words(body: List<Block>, ink: Color, own: Boolean, touch: Touch, onFollow: (Follow) -> Unit, name: String = "") {
    val style = type(15.5f).copy(textDirection = TextDirection.Content)
    val look = look(ink, own)
    val faces = LocalOwnEmoji.current
    val pictures = ownPictures()
    val line: @Composable (List<Span>, String, Modifier) -> Unit = { spans, at, modifier ->
        val run = remember { Line() }
        val (text, leads) = look.text(spans, name + at, touch, onFollow, faces)
        run.leads = leads
        DisposableEffect(touch, run) {
            touch.lines += run
            onDispose { touch.lines -= run }
        }
        Text(text, modifier.onGloballyPositioned { run.place = it }, ink, style = style, inlineContent = pictures, onTextLayout = { run.layout = it })
    }
    body.forEachIndexed { i, block ->
        when (block) {
            is Block.Text -> line(block.spans, "$i", Modifier)
            is Block.Quote -> line(
                block.spans,
                "$i",
                Modifier.drawBehind {
                    val x = 1.5.dp.toPx()
                    drawLine(ink.copy(alpha = 0.45f), Offset(x, 0f), Offset(x, size.height), 3.dp.toPx())
                }.padding(start = 12.dp),
            )
            is Block.Items -> Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                block.items.forEachIndexed { n, item ->
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(if (block.from == null) "•" else "${block.from.toLong() + n}.", color = ink, style = style)
                        line(item, "$i.$n", Modifier.weight(1f, fill = false))
                    }
                }
            }
            is Block.Code -> CodeBlock(block)
        }
    }
}

/** How what stands out in a text looks on its ground. */
private class Look(val ink: Color, val link: Color, val code: Color, val meGround: Color, val meInk: Color, val mono: FontFamily)

@Composable
private fun look(ink: Color, own: Boolean): Look {
    val colors = LoomisTheme.colors
    return if (own) {
        Look(ink, ink, Color.White.copy(alpha = 0.18f), Clear, ink, mono)
    } else {
        Look(ink, colors.info.text, colors.edge.copy(alpha = 0.5f), colors.warn.fill, colors.warn.text, mono)
    }
}

private fun Look.text(spans: List<Span>, at: String, touch: Touch, onFollow: (Follow) -> Unit, faces: Map<String, String>): Pair<AnnotatedString, List<Lead>> {
    val all = mutableListOf<Lead>()
    val text = buildAnnotatedString { put(this@text, spans, at, touch, onFollow, all, faces) }
    return text to all
}

private fun AnnotatedString.Builder.put(look: Look, spans: List<Span>, at: String, touch: Touch, onFollow: (Follow) -> Unit, all: MutableList<Lead>, faces: Map<String, String>) = with(look) {
    spans.forEachIndexed { i, span ->
        val place = "$at/$i"
        val from = length
        if (span.hidden && !touch.all && place !in touch.opened) {
            withStyle(SpanStyle(link, background = code, fontWeight = Medium)) { append(" Hidden text ") }
            all += Lead(from, length) { touch.opened += place }
            return@forEachIndexed
        }
        val leads = spans.lead(i)
        val lines = listOfNotNull(TextDecoration.LineThrough.takeIf { span.struck }, TextDecoration.Underline.takeIf { leads != null })
        val style = SpanStyle(
            color = if (span.me) meInk else if (leads != null) link else ink,
            background = if (span.code) code else if (span.me) meGround else Color.Unspecified,
            fontWeight = if (span.bold || span.person) Strong else null,
            fontStyle = if (span.italic) FontStyle.Italic else null,
            fontFamily = if (span.code) mono else null,
            fontSize = if (span.code) 14.sp else androidx.compose.ui.unit.TextUnit.Unspecified,
            textDecoration = if (lines.isEmpty()) null else TextDecoration.combine(lines),
        )
        withStyle(style) { if (span.code) append(span.text) else pictured(span.text, faces) }
        if (leads != null) all += Lead(from, length) { onFollow(leads) }
    }
}

/** Code keeps its lines, and goes along whole with Copy. */
@Composable
private fun CodeBlock(code: Block.Code) {
    val colors = LoomisTheme.colors
    val phone = LocalPhone.current
    val actions = LocalActions.current
    Column(Modifier.widthIn(min = 180.dp).background(colors.card, Corners.Small).border(1.5.dp, colors.line, Corners.Small)) {
        Row(Modifier.padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Quiet(code.language.ifEmpty { "Code" }, Modifier.weight(1f), 12.5f)
            TextAction("Copy", {
                phone.copy(code.text)
                actions.say("Copied")
            })
        }
        Text(
            code.text,
            Modifier.horizontalScroll(rememberScrollState()).padding(start = 12.dp, end = 12.dp, bottom = 11.dp),
            colors.text,
            fontFamily = mono,
            style = TextStyle(fontSize = 13.sp, lineHeight = 19.sp),
            softWrap = false,
        )
    }
}

/** A task that a message is about: how it stands, its name and key, and whose it is. */
@Composable
private fun TaskTile(task: Task, onHold: () -> Unit) {
    val go = LocalGo.current
    Carried({ go.task(task.id) }, onHold, { StatusMark(task.state, size = 21.dp) }, end = { task.assignee?.let { Avatar(it, size = 24.dp) } }) {
        Text(task.title, color = LoomisTheme.colors.text, style = type(14.5f, Medium), maxLines = 2, overflow = TextOverflow.Ellipsis)
        Quiet("${task.key}, ${task.state.name}", size = 12.5f)
    }
}

/** Something a message carries, which opens when it is pressed. */
@Composable
private fun Carried(onOpen: () -> Unit, onHold: (() -> Unit)?, mark: @Composable () -> Unit, end: @Composable () -> Unit = {}, words: @Composable ColumnScope.() -> Unit) = Row(
    Modifier.fillMaxWidth().press(onOpen, Corners.Small, label = "Open", holdLabel = "What you can do".takeIf { onHold != null }, onHold = onHold)
        .background(LoomisTheme.colors.soft, Corners.Small).heightIn(min = 56.dp).padding(horizontal = 11.dp, vertical = 9.dp),
    Arrangement.spacedBy(11.dp),
    Alignment.CenterVertically,
) {
    mark()
    Column(Modifier.weight(1f), content = words)
    end()
}

private val File.shows get() = kind == FileKind.Picture && pictured

/** A picture shows itself. */
@Composable
private fun PictureTile(file: File, beside: List<File>, onHold: (() -> Unit)?) {
    val colors = LoomisTheme.colors
    val go = LocalGo.current
    Box(
        Modifier.press({ go.files(beside, file.id) }, Corners.Card, label = "Open", holdLabel = "What you can do".takeIf { onHold != null }, onHold = onHold)
            .semantics { contentDescription = "Picture ${file.name}" }.clip(Corners.Card).background(colors.soft).border(1.dp, colors.line, Corners.Card).size(232.dp, 174.dp),
        Alignment.Center,
    ) {
        val shot = shot(file, small = true)
        if (shot.picture != null) Image(shot.picture, null, Modifier.matchParentSize(), contentScale = ContentScale.Crop)
        else if (shot.error != null) Quiet(file.name, Modifier.padding(14.dp), 13.5f)
    }
}

/** Any other file says its name. */
@Composable
private fun FileTile(file: File, beside: List<File>, onHold: (() -> Unit)?) {
    val go = LocalGo.current
    Carried({ go.files(beside, file.id) }, onHold, { FileMark(file, 32.dp) }) {
        Text(file.name, color = LoomisTheme.colors.text, style = type(14.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Quiet(fileSize(file.size), size = 12.5f)
    }
}

@Composable
private fun Reactions(message: Message, talk: Talk) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        message.reactions.forEach { seen ->
            key(seen.emoji) {
                EmojiPill(seen.emoji, seen.count, seen.mine, message.canAnswer, { talk.who(message) }) {
                    haptics.toggle(!seen.mine)
                    actions.send(Call.ReactMessage(message.id, seen.emoji, !seen.mine))
                }
            }
        }
        if (message.canAnswer) {
            Box(
                Modifier.press({ talk.react(message) }, CircleShape).semantics { contentDescription = "React with another emoji" }.size(48.dp),
                Alignment.Center,
            ) {
                Box(Modifier.background(colors.neutral.fill, round(10)).size(42.dp, 32.dp), Alignment.Center) { Icon(Icons.Smile, null, Modifier.size(17.dp), tint = colors.quiet) }
            }
        }
    }
}
