package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardOptions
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
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.CadenceUnit
import com.loomis.mobile.ui.model.Renews
import com.loomis.mobile.ui.model.Subscription
import com.loomis.mobile.ui.model.SubscriptionDraft
import com.loomis.mobile.ui.model.SubscriptionKind
import com.loomis.mobile.ui.model.SubscriptionState
import com.loomis.mobile.ui.model.SubscriptionsData
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.DayTile
import com.loomis.mobile.ui.parts.FactRow
import com.loomis.mobile.ui.parts.FactSign
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.jsonSaver
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.peopleOptions
import com.loomis.mobile.ui.parts.planDay
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.soft
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type

/** The sheets of what a project pays for again and again. */
internal sealed interface SubscriptionOver {
    /** One of them, and what can be done with it. */
    class Look(val id: String) : SubscriptionOver

    /** A new one when [id] is null. */
    class Edit(val id: String?) : SubscriptionOver
}

@Composable
internal fun SubscriptionSheets(data: SubscriptionsData, sheets: Sheets<SubscriptionOver>) {
    when (val over = sheets.open) {
        null -> Unit
        is SubscriptionOver.Look -> {
            val paid = data.subscriptions.find { it.id == over.id }
            if (paid == null) LaunchedEffect(Unit) { sheets.closed() } else LookSheet(paid, data, sheets)
        }
        is SubscriptionOver.Edit -> {
            // Someone else may archive it while it is open here; what is typed stays then.
            val was = remember { data.subscriptions.find { it.id == over.id } }
            if (was == null && over.id != null) LaunchedEffect(Unit) { sheets.closed() } else EditSheet(data, was, sheets::closed)
        }
    }
}

@Composable
private fun LookSheet(paid: Subscription, data: SubscriptionsData, sheets: Sheets<SubscriptionOver>) {
    val actions = LocalActions.current
    val browser = LocalUriHandler.current
    Sheet(paid.name, sheets::closed) { close ->
        fun turn(state: SubscriptionState, done: String) {
            close()
            actions.send(Call.TurnSubscription(paid.id, state), "${paid.name} $done")
        }
        SheetRows {
            Column(Modifier.padding(horizontal = 6.dp), Arrangement.spacedBy(14.dp)) {
                Facts(paid, data.today)
                if (paid.note.isNotEmpty()) Quiet(paid.note, Modifier.padding(horizontal = 4.dp), 14.5f, LoomisTheme.colors.text2)
                if (data.canChange && paid.renewable) {
                    MainButton("Mark renewed", {
                        close()
                        actions.renew(paid)
                    })
                    Quiet("${paid.price.shown} becomes an expense of today, and the next renewal moves on.", Modifier.padding(horizontal = 4.dp), 13f)
                }
            }
            Column(Modifier.padding(top = 10.dp)) {
                if (paid.url.isNotEmpty()) SheetRow("Open its web page", paid.url.substringAfter("://").trimEnd('/'), mark = { Tile(Icons.Out) }) { openLink(paid.url, browser, actions) }
                if (!data.canChange) return@Column
                if (paid.due != Renews.Archived) {
                    SheetRow("Edit", mark = { Tile(Icons.Pencil) }) {
                        sheets.show(SubscriptionOver.Edit(paid.id))
                        close()
                    }
                    if (paid.state == SubscriptionState.Active) SheetRow("Pause", "It counts for nothing until it goes on", mark = { Tile(Icons.Pause) }) { turn(SubscriptionState.Paused, "paused") }
                    else SheetRow(if (paid.state == SubscriptionState.Paused) "Resume" else "Start again", mark = { Tile(Icons.Play) }) { turn(SubscriptionState.Active, "is active again") }
                    if (paid.state != SubscriptionState.Cancelled) SheetRow("Cancel", "It ended, and no longer renews", mark = { Tile(Icons.Close) }) { turn(SubscriptionState.Cancelled, "cancelled") }
                }
                val away = paid.due == Renews.Archived
                SheetRow(if (away) "Restore" else "Archive", mark = { Tile(if (away) Icons.Refresh else Icons.Archive) }) {
                    close()
                    actions.send(Call.ArchiveSubscription(paid.id, !away), "${paid.name} ${if (away) "restored" else "archived"}")
                }
            }
        }
    }
}

@Composable
private fun Facts(paid: Subscription, today: Int) = Panel(null) {
    val colors = LoomisTheme.colors
    val stopped = paid.due == Renews.Stopped || paid.due == Renews.Archived
    FactRow("Price", "${paid.price.shown}, ${paid.rhythm.replaceFirstChar(Char::lowercase)}", null) { FactSign(Icons.Money) }
    if (paid.month != paid.price.shown && paid.month.isNotEmpty()) FactRow("In a month", paid.month, null) { FactSign(Icons.Coins) }
    if (stopped) FactRow("Now", if (paid.due == Renews.Archived) "Archived" else paid.state.name, null) { FactSign(Icons.Status) }
    else FactRow("Next renewal", planDay(paid.next, today), null, if (paid.due == Renews.Late) colors.bad.text else colors.text) { FactSign(Icons.Calendar, if (paid.due == Renews.Late) colors.bad.mark else colors.quiet) }
    FactRow("Renews", if (paid.auto) "By itself" else "When it is paid", null) { FactSign(Icons.Refresh) }
    FactRow("Kind", paid.kind.name, null) { FactSign(paid.kind.icon) }
    if (paid.provider.isNotEmpty()) FactRow("From", paid.provider, null) { FactSign(Icons.Building) }
    if (paid.started != null) FactRow("Started", shortDay(paid.started, today), null) { FactSign(Icons.History) }
    FactRow("Looked after by", paid.person?.name ?: "Nobody", null) { Avatar(paid.person, size = 24.dp) }
}

/** What a field of a [EditSheet] opens over it. */
private enum class Asks { Next, Started, Person }

/** A new one, or [was] to change. */
@Composable
private fun EditSheet(data: SubscriptionsData, was: Subscription?, onClosed: () -> Unit) {
    val sending = rememberOnce()
    val haptics = LocalHaptics.current
    val saver = remember { jsonSaver(SubscriptionDraft.serializer()) }
    val before = rememberSaveable(saver = saver) { was?.draft() ?: fresh(data.today) }
    var draft by rememberSaveable(stateSaver = saver) { mutableStateOf(before) }
    var asks by rememberSaveable { mutableStateOf<Asks?>(null) }
    var done by remember { mutableStateOf(false) }
    Written({ !done && draft != before }, onClosed) { closed ->
        Sheet(if (was == null) "New subscription" else was.name, closed) { close ->
            fun save() {
                if (was != null && draft == before) return close()
                sending.send(Call.SaveSubscription(data.project.id, was?.id, draft, before.takeIf { was != null }), if (was == null) "Subscription added" else "Subscription saved") {
                    haptics.confirm()
                    done = true
                    close()
                }
            }
            Form({ MainButton(if (was == null) "Add subscription" else "Save", ::save, enabled = !sending.busy) }) {
                Typed("Name", draft.name, { draft = draft.copy(name = it) }, "Like example.com", keyboard = KeyboardOptions.Default)
                Fields(data, was, draft, { draft = it }) { asks = it }
            }
        }
        when (asks) {
            null -> Unit
            Asks.Next -> DaySheet("When does it renew next?", draft.next, data.today, { if (it != null) draft = draft.copy(next = it) }, { asks = null }, needed = true)
            Asks.Started -> DaySheet("When did it start?", draft.started, data.today, { draft = draft.copy(started = it) }, { asks = null })
            Asks.Person -> Picker("Who looks after it?", peopleOptions(data.people + listOfNotNull(was?.person).filter { it !in data.people }), setOf(draft.person), { draft = draft.copy(person = it) }, { asks = null })
        }
    }
}

private fun fresh(today: Int) = SubscriptionDraft(name = "", kind = SubscriptionKind.Domain, amount = "", every = 1, unit = CadenceUnit.Year, next = today + 365, auto = true)

@Composable
private fun Fields(data: SubscriptionsData, was: Subscription?, draft: SubscriptionDraft, onChange: (SubscriptionDraft) -> Unit, onAsk: (Asks) -> Unit) {
    val haptics = LocalHaptics.current
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        SubscriptionKind.entries.forEach { kind -> ChipButton(kind.name, kind == draft.kind, { onChange(draft.copy(kind = kind)) }, icon = kind.icon) }
    }
    // One priced before the workspace changed its currency needs a new price.
    val moved = was?.price?.typed?.isEmpty() == true
    Typed("Price", draft.amount, { onChange(draft.copy(amount = it)) }, "Like 12.99", if (moved) "It was ${was.price.shown}. Type what it costs in ${data.currency} now." else "Each time it renews, in ${data.currency}.")
    if (draft.unit == CadenceUnit.Unknown) Quiet("Renews: ${was?.rhythm.orEmpty()}. A newer Loomis can change how often.", Modifier.padding(start = 2.dp))
    else Column(verticalArrangement = Arrangement.spacedBy(7.dp)) {
        Text("Renews every", Modifier.clearAndSetSemantics { }.padding(start = 2.dp), style = type(14.5f, Medium))
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Plain(
                if (draft.every == 0) "" else "${draft.every}",
                { typed -> onChange(draft.copy(every = typed.filter(Char::isDigit).take(3).toIntOrNull() ?: 0)) },
                "1",
                type(17f, Medium, figures = true),
                Modifier.width(72.dp).soft(),
                KeyboardOptions(keyboardType = KeyboardType.Number),
                { },
                "Renews every how many",
            )
            Segments(CadenceUnit.offered.map { it to if (draft.every == 1) it.name else "${it.name}s" }, draft.unit, { onChange(draft.copy(unit = it)) }, Modifier.weight(1f))
        }
    }
    DayTile("Next renewal", planDay(draft.next, data.today)) { onAsk(Asks.Next) }
    Column(Modifier.layoutOut(12.dp)) {
        SheetRow("Renews by itself", "Off, it has to be paid by hand each time.", turned = draft.auto) {
            haptics.toggle(!draft.auto)
            onChange(draft.copy(auto = !draft.auto))
        }
        // Whoever looks after it may not open the project any more.
        val person = (data.people + listOfNotNull(was?.person)).find { it.id == draft.person }
        SheetRow("Looked after by", end = person?.name ?: "Nobody", mark = { Avatar(person, size = 28.dp) }) { onAsk(Asks.Person) }
        SheetRow("Started", end = draft.started?.let { shortDay(it, data.today) } ?: "Not known", mark = { Tile(Icons.History) }) { onAsk(Asks.Started) }
    }
    Typed("From", draft.provider, { onChange(draft.copy(provider = it)) }, "Like Namecheap", keyboard = KeyboardOptions(KeyboardCapitalization.Words))
    Typed("Web page", draft.url, { onChange(draft.copy(url = it)) }, "Where it is paid", keyboard = KeyboardOptions(keyboardType = KeyboardType.Uri))
    Typed("Note", draft.note, { onChange(draft.copy(note = it)) }, "Optional", keyboard = KeyboardOptions(KeyboardCapitalization.Sentences))
}
