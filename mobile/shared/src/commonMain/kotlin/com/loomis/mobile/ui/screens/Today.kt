package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Event
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.HomeData
import com.loomis.mobile.ui.model.Need
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPanel
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Number
import com.loomis.mobile.ui.parts.NumberGrid
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.TaskRow
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.card
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.held
import com.loomis.mobile.ui.parts.hm
import com.loomis.mobile.ui.parts.longDay
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.panel
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.target
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type

/** The day at a glance: how it stands in four numbers, what waits for you, and what to do next. */
@Composable
internal fun HomeScreen(place: Place) {
    val session = LocalSession.current
    val here = LocalHere.current
    val go = LocalGo.current
    val data by LocalActions.current.loomis.home.collectAsStateWithLifecycle()
    val update by LocalActions.current.loomis.update.collectAsStateWithLifecycle()
    val own by LocalCalling.current.own.collectAsStateWithLifecycle()
    val home = held(data)
    val tasks = {
        place.mine = true
        go.tab(Tab.Tasks)
    }
    TabPage("${greeting(here.hour)}, ${session.me.first}", loaded = home != null && session.loaded, over = longDay(here.today)) {
        if (home == null) return@TabPage
        // Whoever is in a call, or wants quiet, hears of it later.
        update?.takeIf { own == null && session.me.presence != Presence.DoNotDisturb }?.let { item("update") { NewVersion(it, Modifier.arrives()) } }
        item("numbers") { NumberGrid(numbers(home, tasks), Modifier.arrives().padding(start = 16.dp, end = 16.dp, bottom = 24.dp)) }
        if (home.needs.isNotEmpty()) {
            item("needs") {
                Column(Modifier.arrives().padding(start = 16.dp, end = 16.dp, bottom = 24.dp)) {
                    Heading("Waiting on you", Modifier.padding(start = 4.dp, bottom = 10.dp), home.needs.size)
                    Column(Modifier.panel()) { CompositionLocalProvider(LocalPanel provides true) { home.needs.forEach { NeedRow(it, home.today) } } }
                }
            }
        }
        item("next") {
            Row(Modifier.arrives().padding(start = 20.dp, end = 8.dp, bottom = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                Heading("Up next", Modifier.weight(1f))
                TextAction("Add", { go.open(Over.Make(time = false)) })
                TextAction("All", tasks)
            }
        }
        if (home.focus.isEmpty()) {
            item("clear") {
                Message(Icons.Approve, "Nothing is due soon", "Tasks assigned to you show up here as their day comes near.", Modifier.arrives(), LoomisTheme.colors.ok)
            }
            return@TabPage
        }
        itemsIndexed(home.focus, key = { _, it -> it.id }) { at, task ->
            PanelRow(at, home.focus.size, moves().arrives().padding(horizontal = 16.dp)) { TaskRow(task, home.today, { go.task(task.id) }, { go.open(Over.Menu(task)) }) }
        }
        item("hint") { SwipeHint() }
    }
}

/** What is late and what is near, and the hours of the day and the week for those who log them. */
@Composable
private fun numbers(home: HomeData, tasks: () -> Unit): List<Number> {
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    val timer = home.timer
    val oldest = home.focus.filter { it.dueGroup == DueGroup.Overdue }.minByOrNull { it.due ?: Int.MAX_VALUE }
    val logged = home.week.days[home.week.today]
    val day = home.week.dayTarget.coerceAtLeast(1)
    val time = { go.tab(Tab.Time) }
    return listOfNotNull(
        Number("Overdue", "${home.overdue}", if (home.overdue == 0) "Nothing is late" else oldest?.let { "${it.key} is the oldest" } ?: "Past their day", if (home.overdue == 0) colors.ok.text else colors.bad.text, act = tasks),
        Number("Due in 3 days", "${home.soon}", "of ${count(home.open, "open task")}", act = tasks),
        if (home.canTrack) Number("Logged today", hm(logged), "of ${target(home.week.dayTarget)}" + if (timer == null) "" else ", timer on", if (timer == null) null else colors.ok.text, logged.toFloat() / day, colors.ok.mark, time) else null,
        if (home.canTrack) Number("This week", hm(home.week.total), if (home.week.billable > 0) "${hm(home.week.billable)} billable" else "Nothing billable yet", null, home.week.total / (day * 5f), act = time) else null,
    )
}

/** A newer Loomis is out. Its page has the file; Android then asks before it installs. */
@Composable
private fun NewVersion(update: Event.Update, modifier: Modifier) {
    val go = LocalGo.current
    Row(
        modifier.padding(start = 16.dp, end = 16.dp, bottom = 14.dp).fillMaxWidth().card().padding(start = 14.dp, end = 10.dp, top = 10.dp, bottom = 10.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Tile(Icons.Refresh, LoomisTheme.colors.info)
        Text("Loomis ${update.version} is out", Modifier.weight(1f), style = type(15f, Medium))
        SmallButton("Update", { go.open(Over.Update(update)) })
    }
}

@Composable
internal fun SwipeHint() =
    Quiet("Swipe a task right to finish it, or left to move it to tomorrow.", Modifier.arrives().padding(start = 16.dp, end = 16.dp, top = 18.dp), 13f)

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

/** One thing that waits for this person, and the way to it. */
@Composable
private fun NeedRow(need: Need, today: Int) {
    val actions = LocalActions.current
    val go = LocalGo.current
    val colors = LoomisTheme.colors
    when (need) {
        is Need.Weeks -> LinkRow("Approve ${count(need.people.size, "timesheet")}", need.people.joinToString { it.first }, go::reports) { Tile(Icons.Approve, colors.info) }
        is Need.Word -> {
            val item = need.item
            val (first, _) = opening(item.text)
            LinkRow(item.said, first.ifEmpty { item.task?.title ?: item.message?.let { "In ${it.name}" } }, { item.open(go, actions) }) {
                if (item.actor != null) Avatar(item.actor, size = 28.dp) else Tile(Icons.Comment, colors.ok)
            }
        }
        is Need.Late -> {
            val risk = need.risk
            LinkRow("${risk.milestone.name} is at risk", "${need.project.name}: ${count(risk.count, "task")} ${if (risk.count == 1) "ends" else "end"} after it. ${risk.title} runs to ${shortDay(risk.ends, today)}", { go.timeline(need.project.id) }) { Tile(Icons.Warning, colors.warn) }
        }
        is Need.Budget -> {
            val standing = need.standing
            val used = standing.used ?: 0
            LinkRow(
                standing.project.name + if (used > 100) " went over its budget" else if (used == 100) " used up its budget" else " is close to its budget",
                "It has used $used%" + (standing.budget?.let { ", $it" } ?: ""),
                { go.project(standing.project.id, TaskView.Overview) },
            ) { Tile(Icons.Money, colors.bad) }
        }
    }
}
