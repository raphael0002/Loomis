package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Extra
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Message
import com.loomis.mobile.ui.model.Unsent
import com.loomis.mobile.ui.model.Waiting
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.DayTile
import com.loomis.mobile.ui.parts.DayTime
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.clockTime
import com.loomis.mobile.ui.parts.dayOf
import com.loomis.mobile.ui.parts.dueDay
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.minuteOf
import com.loomis.mobile.ui.parts.msAt
import com.loomis.mobile.ui.parts.nowMs
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.timeOf
import com.loomis.mobile.ui.parts.underline
import com.loomis.mobile.ui.parts.weekday
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** A day without a time begins with the working day. */
private const val START_OF_WORK = 9 * 60

/** "tomorrow at 9:00 am", within a sentence. */
internal fun atText(ms: Long, here: Here): String = "${dueDay(dayOf(ms, here), here.today).inside} at ${timeOf(ms, here)}"

/** The moments people mean by later, with their names. */
internal fun likelyMoments(now: Long, here: Here): List<Pair<String, Long>> {
    val today = dayOf(now, here)
    val nine = clockTime(START_OF_WORK, here.fullDay)
    return listOf(
        "In 1 hour" to now + HOUR_MS,
        "In 3 hours" to now + 3 * HOUR_MS,
        "Tomorrow at $nine" to msAt(today + 1, START_OF_WORK, here),
        "Monday at $nine" to msAt(today + 7 - weekday(today), START_OF_WORK, here),
    ).distinctBy { it.second }
}

/** A moment in a form, which opens the days and the clock. */
@Composable
internal fun MomentTile(name: String, at: Long?, none: String, onClick: () -> Unit) =
    DayTile(name, at?.let { atText(it, LocalHere.current).replaceFirstChar(Char::uppercase) } ?: none, onClick)

/** The day, or the time on the day that is chosen; nothing takes the moment away. */
@Composable
internal fun MomentSheet(title: String, at: Long?, onPick: (Long?) -> Unit, onClosed: () -> Unit) {
    val here = LocalHere.current
    val minute = at?.let { minuteOf(it, here) }
    DaySheet(
        title,
        at?.let { dayOf(it, here) },
        here.today,
        { day -> onPick(day?.let { msAt(it, minute ?: START_OF_WORK, here) }) },
        onClosed,
        time = DayTime(minute) { day, time -> onPick(msAt(day, time ?: START_OF_WORK, here)) },
    )
}

/** Asks for a moment still to come: a likely one, or any other, which [verb] settles. */
@Composable
internal fun WhenSheet(title: String, verb: String, at: Long?, onPick: (Long) -> Unit, onClosed: () -> Unit) {
    val here = LocalHere.current
    val haptics = LocalHaptics.current
    val actions = LocalActions.current
    val likely = remember { likelyMoments(nowMs(), here) }
    var other by rememberSaveable { mutableStateOf(false) }
    var chosen by rememberSaveable { mutableStateOf(at) }
    var timing by rememberSaveable { mutableStateOf(false) }
    Sheet(title, onClosed) { close ->
        val pick = { ms: Long ->
            if (ms <= nowMs()) {
                actions.refuse("Choose a time that is still to come.")
            } else {
                haptics.tick()
                close()
                onPick(ms)
            }
        }
        if (other) {
            Form({ MainButton(verb, { chosen?.let(pick) }, enabled = chosen != null) }) { MomentTile("When", chosen, "Choose a day") { timing = true } }
        } else {
            SheetRows {
                likely.forEach { (name, ms) -> SheetRow(name) { pick(ms) } }
                SheetRow("Another time", end = chosen?.let { atText(it, here) }) {
                    other = true
                    timing = true
                }
            }
        }
    }
    if (timing) MomentSheet("When?", chosen, { chosen = it }, { timing = false })
}

/** When this person is told of a message again. */
@Composable
internal fun RemindSheet(message: Message, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val here = LocalHere.current
    WhenSheet("Remind me", "Remind me then", message.remindMs, { actions.send(Extra.Remind(message.id, it), "You are reminded ${atText(it, here)}") }, onClosed)
}

/** How many messages of this chat wait, above the field they were written in. */
@Composable
internal fun WaitingLine(waiting: Int, onShow: () -> Unit) = Row(
    Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp),
    Arrangement.SpaceBetween,
    Alignment.CenterVertically,
) {
    Quiet(if (waiting == 1) "1 message is sent later" else "$waiting messages are sent later", Modifier.weight(1f), 13.5f)
    TextAction("Show", onShow)
}

/** Takes a waiting message off the list; [then] gets its words, which are nowhere else from now on. */
internal fun Actions.takeBack(one: Waiting, then: (Unsent) -> Unit) =
    send(Extra.DropLater(one.id), "It is not sent by itself any more.") { reply -> reply.read(Unsent.serializer())?.let(then) }

/** The messages of one chat that wait. [onRewrite] is told of the one whose words are to be changed, once this is closed. */
@Composable
internal fun WaitingSheet(channel: String, thread: String?, onRewrite: (Waiting) -> Unit, onClosed: () -> Unit) {
    Watch(Screen.Saved)
    val all by LocalActions.current.loomis.kept.collectAsStateWithLifecycle()
    val waiting = all[null]?.waiting?.filter { it.place.channel == channel && it.place.thread == thread }
    Sheet("Scheduled", onClosed) { close ->
        // The last one went, or was taken back.
        if (waiting != null && waiting.isEmpty()) LaunchedEffect(Unit) { close() }
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 22.dp)) {
            items(waiting.orEmpty(), key = { it.id }) { one ->
                WaitingRow(one, where = false) {
                    close()
                    onRewrite(one)
                }
            }
        }
    }
}

/** A message that waits for its time. A press shows what can be done with it. */
@Composable
internal fun WaitingRow(one: Waiting, where: Boolean, onRewrite: () -> Unit) {
    val colors = LoomisTheme.colors
    val actions = LocalActions.current
    val here = LocalHere.current
    var open by remember { mutableStateOf<WaitingOver?>(null) }
    Column(Modifier.fillMaxWidth().tap({ open = WaitingOver.Acts }, label = "What you can do").underline().heightIn(min = 56.dp).padding(vertical = 12.dp), Arrangement.spacedBy(2.dp)) {
        val time = if (one.failed) "Could not be sent" else atText(one.atMs, here).replaceFirstChar(Char::uppercase)
        Text(time + if (where) ", ${one.place.name}" else "", color = if (one.failed) colors.bad.text else colors.text, style = type(14f, Strong), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(one.said, color = colors.text2, style = type(14.5f), maxLines = 3, overflow = TextOverflow.Ellipsis)
    }
    when (open) {
        null -> Unit
        WaitingOver.Acts -> {
            var next by remember { mutableStateOf<WaitingOver?>(null) }
            Sheet(one.said.take(TITLE_LETTERS), { open = next }) { close ->
                SheetRows {
                    SheetRow("Send it now") {
                        close()
                        actions.send(Extra.SendWaiting(one.id), "Sent")
                    }
                    SheetRow("Change the time") {
                        next = WaitingOver.Time
                        close()
                    }
                    SheetRow("Change what it says") {
                        close()
                        onRewrite()
                    }
                    SheetRow("Do not send it", color = colors.bad.text) {
                        next = WaitingOver.Drop
                        close()
                    }
                }
            }
        }
        WaitingOver.Time -> WhenSheet("When is it sent?", "Send it then", one.atMs, { actions.send(Extra.MoveLater(one.id, it), "It is sent ${atText(it, here)}") }, { open = null })
        WaitingOver.Drop -> Confirm("Do not send this message?", "It is taken off the list, with what it says.", "Do not send it", { actions.send(Extra.DropLater(one.id), "It will not be sent") }, { open = null })
    }
}

private const val TITLE_LETTERS = 60

private enum class WaitingOver { Acts, Time, Drop }
