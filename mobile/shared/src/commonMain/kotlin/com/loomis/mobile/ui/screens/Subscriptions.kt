package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Renews
import com.loomis.mobile.ui.model.Subscription
import com.loomis.mobile.ui.model.SubscriptionCost
import com.loomis.mobile.ui.model.SubscriptionKind
import com.loomis.mobile.ui.model.SubscriptionState
import com.loomis.mobile.ui.model.SubscriptionsData
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Chips
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Number
import com.loomis.mobile.ui.parts.NumberGrid
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.Swipe
import com.loomis.mobile.ui.parts.Swiped
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.Wedge
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.SwipeGreen
import com.loomis.mobile.ui.theme.type

/** What a project pays for again and again: what it comes to, what for, and what renews next. */
@Composable
internal fun SubscriptionsPage(project: String) {
    Watch(Screen.Subscriptions(project))
    val open by LocalActions.current.loomis.openSubscriptions.collectAsStateWithLifecycle()
    val data = open[project]
    val sheets = remember { Sheets<SubscriptionOver>() }
    var chosen by rememberSaveable { mutableStateOf<SubscriptionKind?>(null) }
    var archived by rememberSaveable { mutableStateOf(false) }
    val add = { sheets.show(SubscriptionOver.Edit(null)) }
    ProjectBody(project, ProjectPage.Subscriptions, data != null, New("New subscription", make = add).takeIf { data?.canChange == true && data.subscriptions.isNotEmpty() }) {
        if (data == null) return@ProjectBody
        if (data.subscriptions.isEmpty()) {
            item("none") { None(data.canChange, add) }
            return@ProjectBody
        }
        item("numbers") { NumberGrid(numbers(data, sheets), Modifier.arrives()) }
        data.costs.filter { it.kinds.size > 1 }.forEach { cost ->
            item("kinds ${cost.month}") {
                Column(Modifier.arrives().padding(top = 24.dp), Arrangement.spacedBy(8.dp)) {
                    Heading("What it is for", Modifier.padding(start = 4.dp))
                    RingCard(cost.kinds.map { Wedge(it.kind.name, it.kind.color, it.month, it.shown) }, cost.month, "a month")
                }
            }
        }
        val kinds = SubscriptionKind.entries.filter { kind -> data.subscriptions.any { it.kind == kind } }
        val kind = chosen?.takeIf { it in kinds }
        if (kinds.size > 1) item("filter") { Kinds(kinds, kind) { chosen = it } }
        groups(data, kind, archived, sheets) { archived = !archived }
    }
    if (data != null) SubscriptionSheets(data, sheets)
}

@Composable
private fun None(may: Boolean, onAdd: () -> Unit) = Message(
    Icons.Refresh,
    "No subscriptions yet",
    if (may) "Add the domain, hosting, email or software this project pays for. Loomis adds up the costs and reminds you before each renewal."
    else "Admins and the project lead add what this project pays for, such as its domain.",
    action = "Add the first one".takeIf { may },
    onAction = onAdd,
)

@Composable
private fun numbers(data: SubscriptionsData, sheets: Sheets<SubscriptionOver>): List<Number> {
    val next = data.subscriptions.find { it.state == SubscriptionState.Active && it.next == data.next }
    val cost = data.costs.firstOrNull()
    fun others(of: (SubscriptionCost) -> String) = data.costs.drop(1).joinToString("") { " and ${of(it)}" }.ifEmpty { null }
    return listOf(
        Number("A month", cost?.month ?: "–", others { it.month }?.trim() ?: "${data.active} active"),
        Number("A year", cost?.year ?: "–", others { it.year }?.trim() ?: "At today’s prices"),
        if (next == null) Number("Next renewal", "None", "Nothing is active")
        else Number("Next renewal", shortDay(next.next, data.today), "${next.name}, ${next.dueWords(data.today).first.replaceFirstChar(Char::lowercase)}", if (next.due == Renews.Late) LoomisTheme.colors.bad.text else null) { sheets.show(SubscriptionOver.Look(next.id)) },
        data.subscriptions.count { it.due == Renews.Late }.let { late ->
            if (late > 0) Number("Late", "$late", "Paid? Mark it renewed", LoomisTheme.colors.bad.text)
            else Number("In the next 30 days", "${data.subscriptions.count { it.due == Renews.Soon }}", "to renew, and none is late")
        },
    )
}

/** A choice of one kind, or of all of them. */
@Composable
private fun Kinds(kinds: List<SubscriptionKind>, chosen: SubscriptionKind?, onChoose: (SubscriptionKind?) -> Unit) =
    Chips(Modifier.arrives().padding(top = 20.dp)) {
        ChipButton("All", chosen == null, { onChoose(null) })
        kinds.forEach { ChipButton(it.name, it == chosen, { onChoose(it) }, icon = it.icon) }
    }

private val Renews.title: String
    get() = when (this) {
        Renews.Late -> "Late"
        Renews.Soon -> "In the next 30 days"
        Renews.Later -> "Later"
        Renews.Stopped -> "Paused and cancelled"
        Renews.Archived -> "Archived"
    }

private fun LazyListScope.groups(data: SubscriptionsData, kind: SubscriptionKind?, archived: Boolean, sheets: Sheets<SubscriptionOver>, onArchived: () -> Unit) {
    val shown = data.subscriptions.filter { kind == null || it.kind == kind }.groupBy { it.due }
    Renews.entries.forEach { due ->
        val some = shown[due] ?: return@forEach
        val away = due == Renews.Archived
        item("head $due") {
            Row(Modifier.arrives().fillMaxWidth().padding(start = 4.dp, top = if (away) 12.dp else 22.dp, bottom = if (away) 0.dp else 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Heading(due.title, Modifier.weight(1f), some.size, if (due == Renews.Late) LoomisTheme.colors.bad.text else LoomisTheme.colors.text)
                if (away) TextAction(if (archived) "Hide" else "Show", onArchived)
            }
        }
        if (away && !archived) return@forEach
        itemsIndexed(some, key = { _, one -> one.id }) { at, one ->
            PanelRow(at, some.size, moves().arrives()) { PaidRow(one, data) { sheets.show(SubscriptionOver.Look(one.id)) } }
        }
    }
}

/** One that renews: swiped right it is marked as renewed, as its sheet does too. */
@Composable
private fun PaidRow(paid: Subscription, data: SubscriptionsData, onOpen: () -> Unit) {
    val colors = LoomisTheme.colors
    val actions = LocalActions.current
    val (due, tint) = paid.dueWords(data.today)
    val renew = if (data.canChange && paid.renewable && paid.due != Renews.Later) Swipe("Renewed", SwipeGreen, Icons.Check) { actions.renew(paid) } else null
    Swiped(renew, null) {
        Row(
            Modifier.fillMaxWidth().background(colors.card).tap(onOpen).semantics(mergeDescendants = true) { }.parted().heightIn(min = 62.dp).padding(horizontal = 14.dp, vertical = 9.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Tile(paid.kind.icon)
            Column(Modifier.weight(1f)) {
                Text(paid.name, style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Quiet(paid.about, size = 13f)
            }
            Column(horizontalAlignment = Alignment.End) {
                Text(paid.price.shown, style = type(15.5f, Medium, figures = true))
                Quiet(due, size = 13f, color = tint)
            }
        }
    }
}

internal fun Actions.renew(paid: Subscription) = send(Call.RenewSubscription(paid.id, paid.next), "${paid.name} marked renewed")

/** "Namecheap, yearly". */
internal val Subscription.about: String
    get() = if (provider.isEmpty()) rhythm else "$provider, ${rhythm.replaceFirstChar(Char::lowercase)}"

/** When one renews, and the colour that takes: "In 3 days", "2 days late". */
@Composable
internal fun Subscription.dueWords(today: Int): Pair<String, Color> {
    val colors = LoomisTheme.colors
    return renewsIn(today) to when (due) {
        Renews.Late -> colors.bad.text
        Renews.Soon -> colors.warn.text
        else -> colors.quiet
    }
}

internal fun Subscription.renewsIn(today: Int): String {
    val left = next - today
    return when {
        due == Renews.Stopped || due == Renews.Archived -> state.name
        left < -1 -> "${-left} days late"
        left == -1 -> "1 day late"
        left == 0 -> "Today"
        left == 1 -> "Tomorrow"
        left <= 30 -> "In $left days"
        else -> shortDay(next, today)
    }
}

internal val SubscriptionKind.icon: ImageVector
    get() = when (this) {
        SubscriptionKind.Domain -> Icons.Globe
        SubscriptionKind.Hosting -> Icons.Cloud
        SubscriptionKind.Media -> Icons.Camera
        SubscriptionKind.Email -> Icons.At
        SubscriptionKind.Software -> Icons.Code
        SubscriptionKind.Other -> Icons.Tag
    }

private val SubscriptionKind.color: Color
    @Composable get() = LoomisTheme.colors.chosen(projectColors[listOf(0, 1, 2, 3, 5, 4)[ordinal]].first)
