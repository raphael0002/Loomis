package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Event
import com.loomis.mobile.ui.model.HomeData
import com.loomis.mobile.ui.model.Need
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.parts.Figure
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Shelf
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.Square
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.Title
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.elapsedSeconds
import com.loomis.mobile.ui.parts.fills
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.held
import com.loomis.mobile.ui.parts.hm
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.longDay
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.pulses
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.spokenDuration
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.target
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.Tone
import com.loomis.mobile.ui.theme.type

/** The day at a glance: its hours, what waits for you, and what to do next. */
@Composable
internal fun TodayScreen() {
    val session = LocalSession.current
    val here = LocalHere.current
    val go = LocalGo.current
    val data by LocalActions.current.loomis.home.collectAsStateWithLifecycle()
    val update by LocalActions.current.loomis.update.collectAsStateWithLifecycle()
    val own by LocalCalling.current.own.collectAsStateWithLifecycle()
    val home = held(data)
    TabPage(null, loaded = home != null && session.loaded) {
        if (home == null) return@TabPage
        item("hello") {
            Column(Modifier.arrives().padding(start = 20.dp, end = 20.dp, top = 12.dp)) {
                Quiet(longDay(home.today), Modifier.padding(bottom = 4.dp))
                Title("${greeting(here.hour)}, ${session.me.first}")
            }
        }
        // Whoever is in a call, or wants quiet, hears of it later.
        update?.takeIf { own == null && session.me.presence != Presence.DoNotDisturb }?.let { item("update") { NewVersion(it, Modifier.arrives()) } }
        if (home.canTrack) item("day") { Day(home) }
        if (home.needs.isNotEmpty()) {
            item("needs") {
                Heading("Needs you", Modifier.padding(start = 20.dp, end = 20.dp, top = if (home.canTrack) 8.dp else 26.dp, bottom = 10.dp).arrives())
                Shelf(286.dp, Modifier.height(IntrinsicSize.Max), padding = PaddingValues(start = 20.dp, end = 20.dp, bottom = 26.dp)) {
                    home.needs.forEachIndexed { i, need -> NeedCard(need, home.today, Modifier.fillMaxHeight().arrives(60 + i * 60)) }
                }
            }
        }
        if (home.focus.isEmpty()) {
            item("clear") {
                Message(Icons.Check, "Nothing is due soon", "Tasks assigned to you show up here as their day comes near.", Modifier.arrives(), LoomisTheme.colors.ok)
            }
            return@TabPage
        }
        item("next") { Heading("Up next", Modifier.arrives().padding(start = 20.dp, end = 20.dp, top = if (home.needs.isEmpty()) 8.dp else 0.dp, bottom = 4.dp)) }
        items(home.focus, key = { it.id }) { task ->
            TaskRow(task, home.today, { go.task(task.id) }, { go.open(Over.Menu(task)) }, moves())
        }
        item("hint") { SwipeHint() }
    }
}

/** A newer Loomis is out. Its page has the file; Android then asks before it installs. */
@Composable
private fun NewVersion(update: Event.Update, modifier: Modifier) {
    val browser = LocalUriHandler.current
    Row(
        modifier.padding(start = 20.dp, end = 20.dp, top = 22.dp).fillMaxWidth()
            .background(LoomisTheme.colors.track, Corners.Card).padding(start = 16.dp, end = 10.dp, top = 10.dp, bottom = 10.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Text("Loomis ${update.version} is out", Modifier.weight(1f), style = type(15f, Medium))
        SmallButton("Get it", { browser.openUri(update.page) })
    }
}

@Composable
internal fun SwipeHint() =
    Quiet("Swipe a task right to finish it, or left to move it to tomorrow.", Modifier.arrives().padding(start = 20.dp, end = 20.dp, top = 18.dp), 13f)

internal fun greeting(hour: Int): String = when (hour) {
    in 5..11 -> "Good morning"
    in 12..16 -> "Good afternoon"
    else -> "Good evening"
}

/** The first sentence of a message without the name it starts with, and the rest. */
internal fun opening(text: String): Pair<String, String> {
    val said = text.replace('\n', ' ').trim().replace(Regex("""^@\S+\s+"""), "").replaceFirstChar { it.uppercase() }
    val parts = said.split(Regex("""(?<=[.!?])\s+"""), 2)
    return parts[0] to parts.getOrElse(1) { "" }
}

/** Today's hours as one ribbon, a stretch for each project and one for the timer that runs. */
@Composable
private fun Day(home: HomeData) {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val timer = home.timer
    val live = if (timer == null) 0f else (elapsedSeconds(timer.startedMs) / 60f).coerceAtLeast(home.week.dayTarget * 0.03f)
    val logged = home.week.days[home.week.today]
    val total = home.split.sumOf { it.minutes }
    val rest = home.week.dayTarget - total - live
    Column(
        Modifier.fillMaxWidth().arrives().tap({ go.tab(Tab.Time) }, label = "Open Time")
            .semantics(mergeDescendants = true) { contentDescription = "${spokenDuration(logged)} logged today" }
            .padding(start = 20.dp, end = 20.dp, top = 26.dp, bottom = 20.dp),
    ) {
        FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.Bottom) {
            Figure(hm(logged), Modifier.alignByBaseline())
            Quiet("of ${target(home.week.dayTarget)} today", Modifier.weight(1f).alignByBaseline())
            Quiet("${hm(home.week.total)} this week", Modifier.alignByBaseline())
        }
        Row(Modifier.padding(top = 12.dp).fillMaxWidth().height(34.dp).clip(Corners.Small).background(colors.track), Arrangement.spacedBy(3.dp)) {
            home.split.forEachIndexed { i, slice ->
                Box(Modifier.weight(slice.minutes.coerceAtLeast(1).toFloat()).fillMaxHeight().fills(i * 70).background(colors.chosen(slice.project.color)))
            }
            if (timer != null) {
                Box(Modifier.weight(live).fillMaxHeight().fills(240).background(colors.deep(timer.project.color))) {
                    Box(Modifier.fillMaxSize().pulses().background(Color.White.copy(alpha = 0.5f)))
                }
            }
            if (rest > 0) Spacer(Modifier.weight(rest))
        }
        if (home.split.isNotEmpty() || timer != null) {
            FlowRow(Modifier.padding(top = 11.dp), Arrangement.spacedBy(14.dp), Arrangement.spacedBy(4.dp)) {
                home.split.forEach { Legend(it.project.name, colors.chosen(it.project.color)) }
                if (timer != null) Legend("Timer running", colors.deep(timer.project.color))
            }
        }
    }
}

@Composable
private fun Legend(name: String, color: Color) = Row(verticalAlignment = Alignment.CenterVertically) {
    Square(color, Modifier.padding(end = 6.dp))
    Quiet(name, size = 12.5f)
}

/** One thing that waits for this person, and the way to it. */
@Composable
private fun NeedCard(need: Need, today: Int, modifier: Modifier) {
    val actions = LocalActions.current
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    when (need) {
        is Need.Weeks -> Card(
            colors.info,
            "Timesheets",
            if (need.people.size == 1) "1 person is waiting for approval" else "${need.people.size} people are waiting for approval",
            need.people.joinToString { it.first },
            "Review hours",
            modifier,
        ) { go.tab(Tab.Reports) }
        is Need.Word -> {
            val item = need.item
            val message = item.message
            val (first, more) = opening(item.text)
            Card(
                colors.ok,
                item.said,
                first.ifEmpty { item.task?.title.orEmpty() },
                more.ifEmpty { if (message != null) "In ${message.name}" else item.task?.title.orEmpty() },
                if (message != null) "Reply" else "Open task",
                modifier,
            ) { item.open(go, actions) }
        }
        is Need.Late -> {
            val risk = need.risk
            Card(
                colors.warn,
                "${need.project.name}, ${risk.milestone.name}",
                "${if (risk.count == 1) "One task ends" else "${risk.count} tasks end"} after ${risk.milestone.name}",
                "${risk.title} runs to ${shortDay(risk.ends, today)}.",
                "See timeline",
                modifier,
            ) { go.project(need.project.id, TaskView.Timeline) }
        }
        is Need.Budget -> {
            val standing = need.standing
            val used = standing.used ?: 0
            Card(
                colors.bad,
                "Budget",
                standing.project.name + if (used > 100) " went over its budget" else if (used == 100) " used up its budget" else " is close to its budget",
                "It has used $used%" + (standing.budget?.let { ", $it." } ?: "."),
                "See project",
                modifier,
            ) { go.open(Over.Facts(standing.project)) }
        }
    }
}

@Composable
private fun Card(tone: Tone, about: String, title: String, text: String, act: String, modifier: Modifier, onAct: () -> Unit) {
    Column(
        modifier.width(276.dp).heightIn(min = 176.dp).background(tone.fill, Corners.Card).padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 14.dp),
        Arrangement.spacedBy(5.dp),
    ) {
        Text(about, color = tone.text, style = type(13f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Text(title, Modifier.semantics { heading() }, style = type(17f, Strong, -0.015f, 1.25f), maxLines = 3, overflow = TextOverflow.Ellipsis)
        Text(text, color = LoomisTheme.colors.text2, style = type(13.5f), maxLines = 2, overflow = TextOverflow.Ellipsis)
        Spacer(Modifier.weight(1f))
        SmallButton(act, onAct, Modifier.padding(top = 4.dp))
    }
}
