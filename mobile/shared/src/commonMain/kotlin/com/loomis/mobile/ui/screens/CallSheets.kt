package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.rememberSliderState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.CallChoices
import com.loomis.mobile.core.OutputKind
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.CallAction
import com.loomis.mobile.ui.model.InCallNow
import com.loomis.mobile.ui.model.Keep
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.PersonData
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.model.RingsFrom
import com.loomis.mobile.ui.model.Status
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Harsh
import com.loomis.mobile.ui.parts.Group
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.endOf
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.line
import com.loomis.mobile.ui.parts.nowMs
import com.loomis.mobile.ui.parts.words
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
import kotlin.math.roundToInt

/** Who is in a call, before going in: a pocket must not join one. */
@Composable
internal fun JoinSheet(channel: String, onClosed: () -> Unit) {
    Watch(Screen.Voice(channel))
    val go = LocalGo.current
    val calling = LocalCalling.current
    val phone = LocalPhone.current
    val haptics = LocalHaptics.current
    val voices by LocalActions.current.loomis.openVoices.collectAsStateWithLifecycle()
    // A sheet that grows while it slides up can stay away.
    val voice = voices[channel] ?: return
    var speak by remember { mutableStateOf(!calling.choices.microphoneOff) }
    Sheet(voice.name, onClosed) { close ->
        val seats = voice.seats
        val full = seats.size >= voice.places
        Form({
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                MainButton(if (full) "This call is full: ${voice.places} of ${voice.places}" else "Join", {
                    haptics.confirm()
                    val join = { calling.join(channel, voice.name, voice.direct, speak && voice.maySpeak) }
                    if (speak && voice.maySpeak) phone.speak(calling, join) else join()
                    close()
                }, enabled = !full)
                WideButton("Open the chat", {
                    go.chat(channel)
                    close()
                }, icon = Icons.Chat)
            }
        }) {
            if (voice.about.isNotEmpty()) Quiet(voice.about, size = 14.5f)
            Column(
                Modifier.fillMaxWidth().background(LoomisTheme.colors.soft, Corners.Card).padding(horizontal = 16.dp, vertical = 20.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterHorizontally,
            ) {
                if (seats.isEmpty()) Icon(Icons.Sound, null, Modifier.size(28.dp), tint = LoomisTheme.colors.quiet) else FlowRow(horizontalArrangement = Arrangement.spacedBy(18.dp, Alignment.CenterHorizontally), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                    seats.forEach { seat ->
                        Column(
                            Modifier.semantics(mergeDescendants = true) { stateDescription = listOfNotNull("muted".takeIf { seat.muted }, "shares a screen".takeIf { seat.shows.screen }).joinToString() },
                            Arrangement.spacedBy(5.dp),
                            Alignment.CenterHorizontally,
                        ) {
                            Avatar(seat.person, size = 48.dp)
                            Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                                Text(seat.person.first, style = type(13f, Medium), maxLines = 1)
                                if (seat.muted) Icon(Icons.MicOff, null, Modifier.size(13.dp), tint = LoomisTheme.colors.quiet)
                                if (seat.shows.screen) Icon(Icons.Screen, null, Modifier.size(14.dp), tint = LoomisTheme.colors.quiet)
                            }
                        }
                    }
                }
                Quiet(if (seats.isEmpty()) "Nobody is in the call yet" else if (seats.size == 1) "1 person is in the call" else "${seats.size} people are in the call")
            }
            Column {
                if (voice.maySpeak) {
                    SheetRow("Microphone", if (speak) "They hear you as soon as you join" else "You join muted", turned = speak) {
                        speak = !speak
                        haptics.toggle(speak)
                    }
                } else {
                    SheetRow("You can only listen here", mark = { RowSign(Icons.MicOff) }, onClick = null)
                }
            }
        }
    }
}

@Composable
private fun RowSign(icon: ImageVector, tint: Color = LoomisTheme.colors.text2, turn: Boolean = false) =
    if (turn) HangUp(Modifier.size(21.dp), tint) else Icon(icon, null, Modifier.size(21.dp), tint = tint)

/** Rings someone into the call. */
@Composable
internal fun InviteSheet(channel: String, onClosed: () -> Unit) {
    val go = LocalGo.current
    val here = LocalHere.current
    val loomis = LocalActions.current.loomis
    val voices by loomis.openVoices.collectAsStateWithLifecycle()
    val calls by loomis.calls.collectAsStateWithLifecycle()
    val rung = calls?.going.orEmpty().filter { it.channel == channel && it.untilMs > nowMs() }.map { it.person.id }
    val people = voices[channel]?.invite.orEmpty().filter { it.person.id !in rung }
    if (people.isEmpty()) {
        return Sheet("Invite to the call", onClosed) { Quiet("Everyone who can be here already is.", Modifier.padding(start = 22.dp, end = 22.dp, bottom = 28.dp), 15f) }
    }
    Picker(
        "Invite to the call",
        people.map { one -> Option(one.person.id, one.person.name, listOfNotNull(one.status.line(here), "Joins the channel".takeIf { one.joins }).joinToString(" · ")) { Avatar(one.person, size = 36.dp) } },
        emptySet(),
        { user -> people.find { it.person.id == user }?.let { go.invite(channel, it) } },
        onClosed,
    )
}

/** Asks once before ringing someone who is away or not to be disturbed. */
@Composable
internal fun DoubtSheet(person: Person, status: Status, onYes: () -> Unit, onClosed: () -> Unit) {
    val rest = if (status.disturbs) "Nothing rings. They find a missed call." else "Their devices ring all the same."
    Confirm("Call ${person.first} now?", "${status.words(LocalHere.current)}. $rest", "Call", onYes, onClosed, no = "Not now", needs = true)
}

/** Where the sound goes, or that there is none. */
@Composable
internal fun OutputsSheet(onClosed: () -> Unit) {
    val calling = LocalCalling.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val outputs by calling.sound.outputs.collectAsStateWithLifecycle()
    val used by calling.sound.output.collectAsStateWithLifecycle()
    val own by calling.own.collectAsStateWithLifecycle()
    Sheet("Sound", onClosed) { close ->
        SheetRows {
            outputs.forEach { output ->
                val (icon, name) = when (output.kind) {
                    OutputKind.Earpiece -> Icons.Phone to "Earpiece"
                    OutputKind.Speaker -> Icons.Sound to "Speaker"
                    OutputKind.Headset -> Icons.Headphones to "Headset"
                    OutputKind.Bluetooth, OutputKind.Other -> Icons.Headphones to output.name
                }
                SheetRow(name, chosen = output.id == used?.id, mark = { RowSign(icon) }) {
                    haptics.tick()
                    calling.sound.choose(output)
                    close()
                }
            }
            val off = own?.soundOff == true
            SheetRow("Sound off", "You hear nobody, and your microphone is off", turned = off, mark = { RowSign(Icons.SoundOff) }) {
                calling.silence(!off)?.let(actions::refuse) ?: haptics.toggle(!off)
            }
        }
    }
}

/** Whose calls ring on every device of this person. */
@Composable
internal fun RingsFromSheet(onClosed: () -> Unit) {
    val actions = LocalActions.current
    val calls by actions.loomis.calls.collectAsStateWithLifecycle()
    Picker("Let calls ring", RingsFrom.entries.map { Option(it, it.said) {} }, setOfNotNull(calls?.ringsFrom), { actions.send(Call.SetRingsFrom(it), "Saved") }, onClosed)
}

internal val RingsFrom.said: String
    get() = when (this) {
        RingsFrom.All -> "Everybody"
        RingsFrom.Shared -> "People in my channels"
        RingsFrom.Nobody -> "Nobody"
    }

/** What the sheet on a person asks next. */
private enum class Deed { Menu, Move, Disconnect, TimeOut, Remove, Ban, Suspend, BanAll }

/** A person: how loud they are here, how to reach them, and what a moderator may do. */
@Composable
internal fun PersonSheet(user: String, channel: String?, onClosed: () -> Unit) {
    Watch(Screen.Someone(user, channel))
    val people by LocalActions.current.loomis.openPeople.collectAsStateWithLifecycle()
    // One of another channel may still be there from before.
    val data = people[user]?.takeIf { it.channel == channel }
    var step by remember { mutableStateOf(Deed.Menu) }
    if (data == null) return Sheet("", onClosed) { }
    val name = data.person.first
    val actions = LocalActions.current
    when (step) {
        Deed.Menu -> PersonMenu(data, { step = it }, onClosed)
        Deed.Move -> MoveSheet(data, onClosed)
        Deed.Disconnect -> Confirm(
            "Take $name out of the call?",
            "They can join it again.",
            "Take out",
            { if (channel != null) actions.send(Call.ModerateCall(channel, user, CallAction.Disconnect), "$name is out of the call") },
            onClosed,
        )
        Deed.Remove -> Confirm(
            "Take $name out of the channel?",
            "They can’t read it any more until someone adds them again.",
            "Take out",
            { if (channel != null) actions.send(Call.SetChannelMember(channel, user, false), "$name is no longer in this channel") },
            onClosed,
        )
        Deed.TimeOut, Deed.Ban, Deed.Suspend, Deed.BanAll -> KeepOutSheet(data, step, onClosed)
    }
}

@Composable
private fun PersonMenu(data: PersonData, onStep: (Deed) -> Unit, onClosed: () -> Unit) {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val here = LocalHere.current
    val colors = LoomisTheme.colors
    val own by calling.own.collectAsStateWithLifecycle()
    val person = data.person
    val name = person.first
    val channel = data.channel
    val seated = data.inCall != null || actions.loomis.openVoices.collectAsStateWithLifecycle().value[own?.channel]?.seats?.any { it.person.id == person.id } == true
    val harsh = listOfNotNull(
        (Deed.Ban to "Ban from this channel…").takeIf { data.mayBan && channel != null },
        (Deed.Suspend to "Suspend…").takeIf { data.maySuspend },
        (Deed.BanAll to "Ban from the workspace…").takeIf { data.mayBanWorkspace },
    )
    Sheet(null, onClosed) { close ->
        SheetRows {
            Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 10.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                Avatar(person, size = 56.dp)
                Column {
                    Text(person.name, Modifier.semantics { heading() }, style = type(20f, Medium, -0.02f))
                    Quiet(listOf(data.role, data.status.line(here)).filter { it.isNotEmpty() }.joinToString(" · "), size = 14f)
                }
            }
            if (data.mayCall || data.mayMessage) {
                Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, top = 6.dp, bottom = 4.dp), Arrangement.spacedBy(10.dp)) {
                    if (data.mayMessage) {
                        WideButton("Message", {
                            openDirect(person.id, go, actions)
                            close()
                        }, Modifier.weight(1f), icon = Icons.Chat)
                    }
                    if (data.mayCall) {
                        WideButton(if (data.callRuns) "Join call" else "Call", {
                            if (data.callRuns) go.open(Over.Join(data.direct)) else go.dial(person, data.status)
                            close()
                        }, Modifier.weight(1f), icon = Icons.Phone)
                    }
                }
            }
            if (seated && !data.me) {
                Part("Only for you")
                Loudness(person)
            }
            val moderate = { action: CallAction ->
                if (channel != null) actions.send(Call.ModerateCall(channel, person.id, action))
                haptics.confirm()
            }
            data.inCall?.let { now ->
                Part("In the call, for everyone")
                InCallRows(now, moderate, onStep)
            }
            if ((channel != null && data.manager != null) || data.mayTimeOut || data.mayRemove || harsh.isNotEmpty()) Part("Moderation")
            if (channel != null && data.manager != null) {
                val manages = data.manager
                SheetRow("Moderates this channel", turned = manages, mark = { RowSign(Icons.People) }) {
                    haptics.toggle(!manages)
                    actions.send(Call.SetManager(channel, person.id, !manages), if (manages) "$name no longer moderates this channel" else "$name moderates this channel now")
                }
            }
            val out = data.timedOutUntil
            if (data.mayTimeOut && out != null) {
                SheetRow("End the time out", "Until ${endOf(out, here)}", mark = { RowSign(Icons.Clock) }) {
                    actions.send(Call.LetIn(person.id, Keep.TimeOut()), "$name can write and speak again")
                    close()
                }
            } else if (data.mayTimeOut) {
                SheetRow("Time out…", mark = { RowSign(Icons.Clock) }) { onStep(Deed.TimeOut) }
            }
            if (data.mayRemove) SheetRow("Take out of the channel", color = colors.bad.text, mark = { RowSign(Icons.Minus, colors.bad.text) }) { onStep(Deed.Remove) }
            harsh.forEach { (step, text) -> SheetRow(text, color = colors.bad.text, mark = { RowSign(Icons.Warning, colors.bad.text) }) { onStep(step) } }
        }
    }
}

/** What the rows below it are about. */
@Composable
private fun Part(name: String) = Text(
    name,
    Modifier.padding(start = 12.dp, end = 12.dp, top = 18.dp, bottom = 4.dp).semantics { heading() },
    LoomisTheme.colors.quiet,
    style = type(13.5f, Medium),
)

/** What a moderator does to someone in the call. */
@Composable
private fun InCallRows(now: InCallNow, moderate: (CallAction) -> Unit, onStep: (Deed) -> Unit) {
    SheetRow("Mute for everyone", turned = now.muted, mark = { RowSign(Icons.MicOff) }) { moderate(CallAction.Mute(!now.muted)) }
    SheetRow("Turn their sound off", turned = now.soundOff, mark = { RowSign(Icons.SoundOff) }) { moderate(CallAction.SoundOff(!now.soundOff)) }
    if (now.moves.isNotEmpty()) SheetRow("Move to…", mark = { RowSign(Icons.Move) }) { onStep(Deed.Move) }
    SheetRow("Take out of the call", mark = { RowSign(Icons.Phone, LoomisTheme.colors.bad.text, turn = true) }, color = LoomisTheme.colors.bad.text) { onStep(Deed.Disconnect) }
}

/** Only on this phone, and kept for the next call. */
@Composable
private fun Loudness(person: Person) {
    val calling = LocalCalling.current
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    val volume = rememberSliderState(calling.choices.percent(person.id).toFloat(), CallChoices.LOUDEST / 5 - 1, 0f..CallChoices.LOUDEST.toFloat())
    var silenced by remember { mutableStateOf(calling.choices.silenced(person.id)) }
    Column(Modifier.padding(horizontal = 12.dp)) {
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
            Text("Volume", style = type(16f, Medium))
            Quiet("${volume.value.roundToInt()} %", size = 15f)
        }
        Slider(
            volume,
            {
                if (it != volume.value) haptics.tick()
                volume.value = it
                calling.setPercent(person.id, it.roundToInt())
            },
            Modifier.semantics { contentDescription = "Volume of ${person.first}" },
            enabled = !silenced,
            colors = SliderDefaults.colors(
                thumbColor = colors.accent,
                activeTrackColor = colors.accent,
                inactiveTrackColor = colors.track,
                activeTickColor = Color.Transparent,
                inactiveTickColor = Color.Transparent,
            ),
        )
    }
    SheetRow("Mute for me", "The others still hear them", turned = silenced, mark = { RowSign(Icons.SoundOff) }) {
        silenced = !silenced
        haptics.toggle(silenced)
        calling.silence(person.id, silenced)
    }
}

@Composable
private fun MoveSheet(data: PersonData, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val name = data.person.first
    val from = data.channel ?: return
    Picker(
        "Move $name to",
        data.inCall?.moves.orEmpty().map { to -> Option(to.channel, to.name, if (to.people == 0) "Nobody is there" else count(to.people, "person").replace("persons", "people")) { RowSign(Icons.Sound) } },
        emptySet(),
        { to -> actions.send(Call.ModerateCall(from, data.person.id, CallAction.Move(to)), "$name was moved") },
        onClosed,
    )
}

/** The lengths a time out can have, in the order the core gives them. */
private fun length(ms: Long): String {
    val minutes = ms / 60_000
    return when {
        minutes < 60 -> count(minutes.toInt(), "minute")
        minutes < 24 * 60 -> count((minutes / 60).toInt(), "hour")
        minutes < 7 * 24 * 60 -> count((minutes / (24 * 60)).toInt(), "day")
        else -> count((minutes / (7 * 24 * 60)).toInt(), "week")
    }
}

/** A time out, a ban or a suspension, with what it means and why it is done. */
@Composable
private fun KeepOutSheet(data: PersonData, step: Deed, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val here = LocalHere.current
    val name = data.person.first
    var length by remember { mutableStateOf(data.timeOutsMs.getOrNull(1) ?: 0L) }
    var wipe by remember { mutableStateOf<Int?>(null) }
    var reason by remember { mutableStateOf("") }
    val channel = data.channel
    val (title, about, verb) = when (step) {
        Deed.TimeOut -> Triple("Time $name out", "They can read, but not write, react or speak in any channel until it ends. Their tasks and their time tracking go on.", "Time out")
        Deed.Ban -> Triple("Ban $name from this channel", "They leave the channel and its call, and can’t read or join it until you lift the ban.", "Ban")
        Deed.Suspend -> Triple(
            "Suspend $name",
            "They are signed out straight away and can’t sign in, and scripts that use their API tokens stop for good. Their tasks and time stay. You can let them back in later.",
            "Suspend",
        )
        else -> Triple(
            "Ban $name from the workspace",
            "They are signed out straight away, and no invitation or link lets their email address in again until you lift the ban. Their tasks and time stay.",
            "Ban",
        )
    }
    Sheet(title, onClosed) { close ->
        Form({
            Harsh(verb, {
                haptics.reject()
                val (what, done) = when (step) {
                    Deed.TimeOut -> Keep.TimeOut(length) to "$name is timed out until ${endOf(nowMs() + length, here)}"
                    Deed.Ban -> Keep.Channel(channel.orEmpty(), wipe) to "$name is banned from this channel"
                    Deed.Suspend -> Keep.Suspend to "$name is suspended"
                    else -> Keep.Workspace(wipe) to "$name is banned"
                }
                actions.send(Call.KeepOut(data.person.id, what, reason.trim()), done)
                close()
            }, close)
        }) {
            Text(about, color = LoomisTheme.colors.text2, style = type(15f, line = 1.5f))
            if (step == Deed.TimeOut) Group("For how long") { data.timeOutsMs.forEach { ms -> ChipButton(length(ms), ms == length, { length = ms }) } }
            if (step == Deed.Ban || step == Deed.BanAll) {
                Group("Their messages") {
                    (listOf(null) + data.wipeDays).forEach { days ->
                        val text = if (days == null) "Keep them" else if (days == 1) "Delete the last day" else "Delete the last $days days"
                        ChipButton(text, days == wipe, { wipe = days })
                    }
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Plain(reason, { reason = it.take(data.reasonMax) }, "Why? (optional)", type(17f))
                Quiet("They see it. Up to ${data.reasonMax} characters.", size = 13f)
            }
        }
    }
}

/** Nothing rings for them now. */
internal val Status.disturbs: Boolean get() = presence == Presence.DoNotDisturb

/** Someone who is asked for first: away, or not to be disturbed. */
internal val Status.doubtful: Boolean get() = disturbs || presence == Presence.Away
