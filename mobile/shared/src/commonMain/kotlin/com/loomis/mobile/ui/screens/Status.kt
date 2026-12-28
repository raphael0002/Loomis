package com.loomis.mobile.ui.screens

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.EnterTransition
import androidx.compose.animation.ExitTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.TimePicker
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Session
import com.loomis.mobile.ui.model.Choice
import com.loomis.mobile.ui.model.OwnStatus
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Group
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.PresenceMark
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.atMinute
import com.loomis.mobile.ui.parts.endOf
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.nextTime
import com.loomis.mobile.ui.parts.nowMs
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type

/** The longest text the server keeps. */
private const val TEXT_MAX = 80

/** This person's own status as they read it, with what they wrote. */
internal fun Session.SignedIn.said(here: Here): String {
    val words = when {
        status.choice == Choice.AppearOffline -> "You appear offline"
        me.presence == Presence.DoNotDisturb && status.untilMs != null -> "Do not disturb until ${endOf(status.untilMs, here)}"
        else -> me.presence.label
    }
    return if (status.text.isEmpty()) words else "$words · ${status.text}"
}

/** The texts to take instead of writing one, and for how long each stands: an hour, or today. */
private val quickTexts = listOf("In a meeting" to true, "Lunch" to true, "Travelling" to false, "Off today" to false)

/** Sets the own status. Every choice counts at once; the sheet stays open to show it. */
@Composable
internal fun StatusSheet(onClosed: () -> Unit) {
    val session = LocalSession.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val here = LocalHere.current
    val own = session.status
    val still = LocalReducedMotion.current
    var times by rememberSaveable { mutableStateOf(own.choice == Choice.DoNotDisturb) }
    var clock by rememberSaveable { mutableStateOf(false) }
    fun set(status: OwnStatus) {
        haptics.tick()
        actions.send(Call.SetStatus(status))
    }
    fun quiet(until: Long) = set(own.copy(choice = Choice.DoNotDisturb, untilMs = until))
    if (clock) {
        return ClockSheet({ quiet(nextTime(it, here)) }) { clock = false }
    }
    Sheet("Your status", onClosed) { _ ->
        SheetRows {
            @Composable
            fun Row(choice: Choice, mark: Presence, name: String, detail: String, onClick: () -> Unit = { times = false; set(own.copy(choice = choice, untilMs = null)) }) =
                SheetRow(name, detail, chosen = own.choice == choice, mark = { PresenceMark(mark) }, onClick = onClick)
            Row(Choice.Automatic, Presence.Online, "Automatic", "As your phone and computer say")
            Row(Choice.Away, Presence.Away, "Away", "Until you change it")
            val until = own.untilMs?.takeIf { own.choice == Choice.DoNotDisturb }
            Row(Choice.DoNotDisturb, Presence.DoNotDisturb, "Do not disturb", until?.let { "Until ${endOf(it, here)}" } ?: "No sounds, notifications or calls") { times = !times }
            AnimatedVisibility(
                times,
                enter = if (still) EnterTransition.None else fadeIn(tween(180)) + expandVertically(tween(180)),
                exit = if (still) ExitTransition.None else fadeOut(tween(120)) + shrinkVertically(tween(180)),
            ) {
                Column(Modifier.padding(start = 12.dp, end = 12.dp, top = 4.dp, bottom = 12.dp)) {
                    Group("For how long?") {
                        ChipButton("30 min", false, { quiet(nowMs() + HOUR_MS / 2) })
                        ChipButton("1 hour", false, { quiet(nowMs() + HOUR_MS) })
                        ChipButton("2 hours", false, { quiet(nowMs() + 2 * HOUR_MS) })
                        ChipButton("Until tomorrow", false, { quiet(tomorrowMs(nowMs(), here.local)) })
                        ChipButton("Pick a time", false, { clock = true })
                    }
                }
            }
            Row(Choice.AppearOffline, Presence.Offline, "Appear offline", "Nobody sees you here, or what you change")
            Column(Modifier.padding(start = 12.dp, end = 12.dp, top = 14.dp, bottom = 10.dp), Arrangement.spacedBy(16.dp)) { Words(own, here, ::set) }
            SheetRow("Show when I was last here", "For everyone in your workspaces", turned = !own.hidesLastSeen) { set(own.copy(hidesLastSeen = !own.hidesLastSeen)) }
        }
    }
}

/** What the person writes beside their status, and when it goes away by itself. */
@Composable
private fun Words(own: OwnStatus, here: Here, set: (OwnStatus) -> Unit) {
    // A text taken from the list is written into the field, which holds its own state.
    var written by remember(own.text) { mutableStateOf(own.text) }
    // The same text keeps its end.
    fun save() {
        if (written.trim() != own.text) set(own.copy(text = written.trim(), textUntilMs = null))
    }
    Group("What are you up to?") {
        quickTexts.forEach { (text, hour) ->
            ChipButton(text, own.text == text, { set(own.copy(text = text, textUntilMs = if (hour) nowMs() + HOUR_MS else atMinute(0, 1, here))) })
        }
    }
    key(own.text) {
        Plain(own.text, { written = it.take(TEXT_MAX) }, "Or write it", type(17f, Medium), onDone = ::save)
    }
    if (written.trim() != own.text) SmallButton("Save", ::save)
    if (own.text.isEmpty()) return
    Group(own.textUntilMs?.let { "Clears ${endOf(it, here)}" } ?: "Clear after") {
        ChipButton("Never", own.textUntilMs == null, { set(own.copy(textUntilMs = null)) })
        ChipButton("1 hour", false, { set(own.copy(textUntilMs = nowMs() + HOUR_MS)) })
        ChipButton("4 hours", false, { set(own.copy(textUntilMs = nowMs() + 4 * HOUR_MS)) })
        ChipButton("Today", false, { set(own.copy(textUntilMs = atMinute(0, 1, here))) })
        ChipButton("Clear now", false, { set(own.copy(text = "", textUntilMs = null)) })
    }
}

/** Until when; a time already past is tomorrow's. */
@Composable
private fun ClockSheet(onPick: (minute: Int) -> Unit, onClosed: () -> Unit) {
    val here = LocalHere.current
    val state = rememberTimePickerState((here.hour + 1) % 24, 0, here.fullDay)
    Sheet("Do not disturb until", onClosed) { close ->
        Column(Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, bottom = 22.dp), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally) {
            TimePicker(state)
            MainButton("Set time", {
                onPick(state.hour * 60 + state.minute)
                close()
            })
        }
    }
}
