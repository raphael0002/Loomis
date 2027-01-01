package com.loomis.mobile.ui.screens

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Extra
import com.loomis.mobile.ui.model.Poll
import com.loomis.mobile.ui.model.PollChoice
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.nowMs
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.Glide
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay

private val Sentences = KeyboardOptions(KeyboardCapitalization.Sentences)

/** As many answers as a poll can have (crates/domain/src/poll.rs). */
private const val OPTIONS_MAX = 10

/** "3 people voted · Names are hidden · Ends tomorrow at 9:00 am". */
internal fun Poll.line(open: Boolean, here: Here): String = listOfNotNull(
    when (voters) {
        0 -> "No votes yet"
        1 -> "1 person voted"
        else -> "$voters people voted"
    },
    "Choose as many as you like".takeIf { many && open },
    "Names are hidden".takeIf { secret },
    if (!open) "Ended" else endsMs?.let { "Ends ${atText(it, here)}" },
).joinToString(" · ")

/** "You, Ada and 2 more". */
internal fun namesOf(names: List<String>): String = when {
    names.size <= 1 -> names.joinToString()
    names.size <= 3 -> "${names.dropLast(1).joinToString()} and ${names.last()}"
    else -> "${names.take(2).joinToString()} and ${names.size - 2} more"
}

/** The answers while they are written: an empty one waits at the end until there are as many as there can be. */
internal fun List<String>.withRoom(): List<String> = (dropLastWhile { it.isEmpty() } + "").take(OPTIONS_MAX).let { if (it.size < 2) it + "" else it }

/** The answers under a question, how they stand, and a press to choose. */
@Composable
internal fun PollCard(id: String, poll: Poll, own: Boolean) {
    // It ends by itself while one looks at it.
    val over by produceState(poll.over(), poll) {
        val ends = poll.endsMs ?: return@produceState
        while (!value) {
            delay((ends - nowMs()).coerceIn(1, LONGEST_WAIT_MS))
            value = poll.over()
        }
    }
    val open = poll.open && !over
    val most = poll.choices.maxOf { it.votes }
    var ending by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(7.dp)) {
        poll.choices.forEachIndexed { at, choice -> Answer(id, at, choice, poll, poll.canVote && open, !open && choice.votes == most && most > 0, own) }
        Text(poll.line(open, LocalHere.current), Modifier.padding(horizontal = 3.dp), if (own) Color.White.copy(alpha = 0.85f) else LoomisTheme.colors.quiet, style = type(12.5f))
        if (poll.canEnd && open) TextAction("End poll", { ending = true }, Modifier.offset(x = (-9).dp), color = if (own) Color.White else LoomisTheme.colors.link)
    }
    if (ending) {
        val actions = LocalActions.current
        Confirm(
            "End this poll?",
            "Nobody can vote any more. The result stays. This cannot be undone.",
            "End poll",
            { actions.send(Extra.ClosePoll(id), "Poll ended") },
            { ending = false },
        )
    }
}

/** A clock that was set, or a phone that slept, is noticed after this long. */
private const val LONGEST_WAIT_MS = 60_000L

private fun Poll.over() = endsMs != null && endsMs <= nowMs()

/** One answer, filled as far as people chose it. */
@Composable
private fun Answer(id: String, at: Int, choice: PollChoice, poll: Poll, votes: Boolean, won: Boolean, own: Boolean) {
    val colors = LoomisTheme.colors
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val still = LocalReducedMotion.current
    val share = animateFloatAsState(if (poll.voters == 0) 0f else choice.votes.toFloat() / poll.voters, if (still) snap() else tween(500, easing = Glide))
    val names = namesOf(choice.names)
    val ink = if (own) Color.White else colors.text
    val fill = if (own) ink.copy(alpha = 0.22f) else colors.info.fill
    val vote = {
        haptics.toggle(!choice.mine)
        actions.send(Extra.Vote(id, at))
    }
    val press = if (!votes) Modifier else {
        Modifier.press(vote, Corners.Small, label = if (choice.mine) "Take back" else "Choose", role = if (poll.many) Role.Checkbox else Role.RadioButton)
            .semantics { toggleableState = ToggleableState(choice.mine) }
    }
    Column(
        Modifier.fillMaxWidth().then(press).semantics(mergeDescendants = true) {
            contentDescription = listOfNotNull(choice.text, count(choice.votes, "vote"), "your choice".takeIf { choice.mine }, "most votes".takeIf { won }, names.ifEmpty { null }).joinToString()
        }.clip(Corners.Small).background(inset(own)).drawBehind { drawRect(fill, size = Size(size.width * share.value, size.height)) }
            .then(if (choice.mine) Modifier.border(1.5.dp, if (own) ink else colors.accent, Corners.Small) else Modifier)
            .heightIn(min = 48.dp).padding(horizontal = 12.dp, vertical = 8.dp),
        Arrangement.Center,
    ) {
        Row(Modifier.clearAndSetSemantics { }, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Text(choice.text, Modifier.weight(1f), ink, style = type(14.5f, if (won || choice.mine) Strong else Medium))
            if (choice.mine) Icon(Icons.Check, null, Modifier.size(15.dp), tint = ink)
            Text("${choice.votes}", color = ink, fontFamily = mono, style = type(13f, Medium, figures = true))
        }
        if (names.isNotEmpty()) Text(names, Modifier.clearAndSetSemantics { }, if (own) ink.copy(alpha = 0.85f) else colors.quiet, style = type(12.5f))
    }
}

/** Whether an answer is chosen: round when one can be, square when several can. */
@Composable
private fun Tick(on: Boolean, many: Boolean) {
    val colors = LoomisTheme.colors
    val shape = if (many) round(6) else CircleShape
    val look = if (on) Modifier.background(colors.accent, shape) else Modifier.border(1.5.dp, colors.faint, shape)
    Box(look.size(20.dp), Alignment.Center) { if (on) Icon(Icons.Check, null, Modifier.size(14.dp), tint = Color.White) }
}

/** Asks everyone in a chat to choose. */
@Composable
internal fun PollSheet(channel: String, thread: String?, onClosed: () -> Unit) {
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var question by rememberSaveable { mutableStateOf("") }
    var options by rememberSaveable { mutableStateOf(listOf("", "")) }
    var many by rememberSaveable { mutableStateOf(false) }
    var secret by rememberSaveable { mutableStateOf(false) }
    var ends by rememberSaveable { mutableStateOf<Long?>(null) }
    var timing by rememberSaveable { mutableStateOf(false) }
    var sent by remember { mutableStateOf(false) }
    Written({ !sent && (question.isNotBlank() || options.any { it.isNotBlank() }) }, onClosed) { closed ->
        Sheet("New poll", closed) { close ->
            fun ask() = sending.send(Extra.PostPoll(channel, thread, question, options, many, secret, ends)) {
                haptics.confirm()
                sent = true
                close()
            }
            LaunchedEffect(Unit) { focus.requestFocus() }
            Form({ MainButton("Send poll", ::ask, enabled = !sending.busy) }) {
                Box(Modifier.focusRequester(focus)) { Typed("Question", question, { question = it }, "When do we meet?", keyboard = Sentences) }
                options.forEachIndexed { at, option ->
                    val hint = if (at < 2) "Needed" else "If you need one more"
                    Typed("Answer ${at + 1}", option, { typed -> options = options.toMutableList().also { it[at] = typed }.withRoom() }, hint, keyboard = Sentences)
                }
                Column {
                    SheetRow("Several answers", "People can choose more than one option.", turned = many) {
                        haptics.toggle(!many)
                        many = !many
                    }
                    SheetRow("Hide names", "Everyone sees the numbers, nobody sees who chose what.", turned = secret) {
                        haptics.toggle(!secret)
                        secret = !secret
                    }
                }
                MomentTile("Ends", ends, "When I end it") { timing = true }
            }
        }
        if (timing) MomentSheet("When does it end?", ends, { ends = it }, { timing = false })
    }
}
