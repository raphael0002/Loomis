package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Billing
import com.loomis.mobile.ui.model.BudgetData
import com.loomis.mobile.ui.model.Expense
import com.loomis.mobile.ui.model.Gauge
import com.loomis.mobile.ui.model.HourRate
import com.loomis.mobile.ui.model.Lasts
import com.loomis.mobile.ui.model.Outlook
import com.loomis.mobile.ui.model.Strain
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Figure
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.soft
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

/** What a project may cost and costs, how it bills, and what it paid for. Whoever sets a budget but may not see money finds the hours alone. */
@Composable
internal fun BudgetPage(project: String) {
    Watch(Screen.Budget(project))
    val open by LocalActions.current.loomis.openBudgets.collectAsStateWithLifecycle()
    val data = open[project]
    val sheets = remember { Sheets<BudgetOver>() }
    var all by rememberSaveable { mutableStateOf(false) }
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead {
            if (data == null) return@PageHead
            Row(Modifier.weight(1f).padding(start = 4.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
                ProjectMark(data.project)
                Text(data.project.name, color = LoomisTheme.colors.text2, style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        OfflineBanner()
        if (data == null) return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 4.dp, bottom = under + 28.dp)) {
                item("head") {
                    Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 18.dp)) {
                        Text("Budget", Modifier.semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f))
                        Quiet(if (data.money != null) "Amounts are in ${data.currency}." else "The hours this project may use.")
                    }
                }
                gauges(data, sheets)
                if (data.money == null) return@LazyColumn
                item("figures") { Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 24.dp)) { Tiles(figures(data)) } }
                item("billing") { BillingPart(data) { sheets.show(BudgetOver.Billing) } }
                expenses(data, sheets, all) { all = true }
                rates(data, sheets)
            }
        }
    }
    if (data != null) BudgetSheets(data, sheets)
}

private fun LazyListScope.gauges(data: BudgetData, sheets: Sheets<BudgetOver>) {
    val none = data.money?.budget == null && data.hours.budget == null
    if (none) {
        item("none") {
            Message(
                Icons.Coins,
                "No budget yet",
                "Set the hours ${if (data.money != null) "or the money " else ""}this project may use. You then see here what is left and how long it lasts.",
                action = "Set a budget".takeIf { data.canBudget },
            ) { sheets.show(BudgetOver.Budget()) }
        }
    }
    item("gauges") {
        Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 8.dp), Arrangement.spacedBy(8.dp)) {
            data.money?.let { GaugeCard("Money", "spent", it, data) }
            GaugeCard("Hours", "logged", data.hours, data)
            data.unrated?.let { Quiet("$it has no rate, so its cost is missing.", size = 14f, color = LoomisTheme.colors.warn.text) }
            if (data.canBudget && !none) WideButton("Change the budget", { sheets.show(BudgetOver.Budget()) }, icon = Icons.Pencil)
        }
    }
}

/** How long a budget lasts, in a sentence. */
internal fun Outlook.words(today: Int): String = when (val lasts = lasts) {
    Lasts.UsedUp -> "The budget is used up."
    Lasts.Open -> "No time in the last four weeks, so the budget is not running down."
    is Lasts.Until -> "At $pace a week, as in the last four weeks, it lasts until ${shortDay(lasts.day, today)}" + (before?.let { ", before the target date of ${shortDay(it, today)}." } ?: ".")
}

@Composable
private fun GaugeCard(name: String, verb: String, gauge: Gauge, data: BudgetData) {
    val colors = LoomisTheme.colors
    val tone = when (gauge.strain) {
        Strain.Fine -> null
        Strain.Near -> colors.warn
        Strain.Over -> colors.bad
    }
    Column(
        Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.background(colors.soft, Corners.Card).padding(16.dp),
        Arrangement.spacedBy(9.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Quiet(name, Modifier.weight(1f))
            if (tone != null) Text(if (gauge.strain == Strain.Over) "Over budget" else "Near the limit", color = tone.text, style = type(13.5f, Medium))
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(7.dp), itemVerticalAlignment = Alignment.Bottom) {
            Figure(gauge.used)
            Quiet(gauge.budget?.let { "of ${it.shown}" } ?: "$verb, no budget", Modifier.padding(bottom = 4.dp), 15f)
        }
        if (gauge.budget != null) {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Meter(gauge.percent / 100f, tone?.mark ?: colors.chosen(data.project.color), Modifier.weight(1f))
                Quiet("${gauge.percent}%", size = 13.5f)
            }
        }
        gauge.outlook?.let { Quiet(it.words(data.today), size = 13.5f, color = if (it.before != null) colors.warn.text else colors.quiet) }
    }
}

/** A number with its name above and what to know about it below. */
internal class Tile(val name: String, val value: String, val detail: String, val color: Color? = null)

/** Two beside each other, or one with large letters. */
@Composable
internal fun Tiles(tiles: List<Tile>) = Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
    val colors = LoomisTheme.colors
    tiles.chunked(if (LocalDensity.current.fontScale > 1.3f) 1 else 2).forEach { row ->
        Row(Modifier.height(IntrinsicSize.Min), Arrangement.spacedBy(8.dp)) {
            row.forEach { tile ->
                Column(Modifier.weight(1f).fillMaxHeight().semantics(mergeDescendants = true) { }.background(colors.soft, Corners.Control).padding(horizontal = 14.dp, vertical = 12.dp)) {
                    Quiet(tile.name, size = 13f)
                    Text(tile.value, color = tile.color ?: colors.text, style = type(17.5f, Strong, -0.02f, figures = true), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Quiet(tile.detail, size = 13f)
                }
            }
        }
    }
}

@Composable
private fun figures(data: BudgetData): List<Tile> {
    val bad = LoomisTheme.colors.bad.text
    val ending = data.ending
    val gain = data.gain
    return listOf(
        if (ending == null) {
            Tile("At the end", "–", "No time yet")
        } else {
            Tile("At the end", ending.cost, ending.left?.let { "$it ${if (ending.over) "over budget" else "to spare"}" } ?: "If it goes on like this", bad.takeIf { ending.over })
        },
        // Without revenue there is no profit yet, and work for yourselves makes no loss.
        if (gain?.margin == null) {
            Tile("Profit", "–", "No revenue yet")
        } else {
            Tile("Profit", gain.profit, "${gain.margin}% margin on ${gain.revenue}", bad.takeIf { gain.loss })
        },
    )
}

internal val Billing.title: String
    get() = when (this) {
        Billing.NonBillable -> "Not billed"
        Billing.TimeMaterials -> "Time and materials"
        Billing.FixedFee -> "Fixed fee"
    }

internal val Billing.about: String
    get() = when (this) {
        Billing.NonBillable -> "Nobody pays for the hours: work for yourselves."
        Billing.TimeMaterials -> "The client pays for every billable hour, at each person’s billed rate."
        Billing.FixedFee -> "The client pays one price, whatever the hours."
    }

@Composable
private fun BillingPart(data: BudgetData, onChange: () -> Unit) {
    val billing = data.billing
    val changes = data.canSpend && billing != null
    Column(Modifier.padding(bottom = 22.dp)) {
        Heading("Billing", Modifier.padding(start = 20.dp, end = 20.dp, bottom = 6.dp))
        val title = billing?.title ?: "A newer kind of billing"
        Row(
            Modifier.fillMaxWidth().then(if (changes) Modifier.tap(onChange) else Modifier).semantics(mergeDescendants = true) { }
                .heightIn(min = 62.dp).padding(horizontal = 20.dp, vertical = 9.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(data.fee?.let { "$title, ${it.shown}" } ?: title, style = type(16f, Medium))
                Quiet(billing?.about ?: "Update Loomis to see and change it.", size = 13.5f)
            }
            if (changes) Icon(Icons.Next, null, Modifier.size(18.dp), tint = LoomisTheme.colors.quiet)
        }
        data.unbilled?.let { Quiet("$it of billable time has no billed rate, so it earns nothing.", Modifier.padding(horizontal = 20.dp), color = LoomisTheme.colors.warn.text) }
    }
}

/** The heading of a list, with what adds to it. */
@Composable
private fun Head(title: String, detail: String, add: String?, onAdd: () -> Unit) = Row(Modifier.fillMaxWidth().padding(start = 20.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
    Column(Modifier.weight(1f)) {
        Heading(title)
        Quiet(detail, size = 13.5f)
    }
    if (add != null) TextAction(add, onAdd, size = 15f)
}

private fun LazyListScope.expenses(data: BudgetData, sheets: Sheets<BudgetOver>, all: Boolean, onAll: () -> Unit) {
    item("expenses") {
        val detail = if (data.expenses.isEmpty()) "Software, travel and what else the project pays for" else "${count(data.expenses.size, "expense")}, ${data.spent}"
        Head("Expenses", detail, "Add".takeIf { data.canSpend }) { sheets.show(BudgetOver.Expense(null)) }
    }
    val shown = if (all) data.expenses else data.expenses.take(SHOWN)
    items(shown, key = { it.id }) { expense ->
        val day = shortDay(expense.day, data.today)
        ExpenseRow(expense, listOf(day, expense.note, if (expense.billable) "billed on" else "").filter { it.isNotEmpty() }.joinToString(", "), moves(), if (data.canSpend) ({ sheets.show(BudgetOver.Expense(expense.id)) }) else null)
    }
    if (shown.size < data.expenses.size) item("all expenses") { TextAction("Show all ${data.expenses.size}", onAll, Modifier.padding(start = 8.dp), size = 15f) }
    item("expenses end") { Spacer(Modifier.height(20.dp)) }
}

@Composable
private fun ExpenseRow(expense: Expense, detail: String, modifier: Modifier, onOpen: (() -> Unit)?) = Row(
    modifier.fillMaxWidth().then(if (onOpen != null) Modifier.tap(onOpen) else Modifier).semantics(mergeDescendants = true) { }.heightIn(min = 60.dp).padding(horizontal = 20.dp, vertical = 9.dp),
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f)) {
        Text(expense.category, style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Quiet(detail, size = 13f)
    }
    Text(expense.amount.shown, style = type(15.5f, Medium, figures = true))
}

private fun LazyListScope.rates(data: BudgetData, sheets: Sheets<BudgetOver>) {
    item("rates") { Head("Rates", "What an hour of each person costs here", null) { } }
    items(data.rates, key = { "rate ${it.person.id}" }) { rated ->
        val rate = rated.rate
        Row(
            Modifier.fillMaxWidth().then(if (data.canRate) Modifier.tap({ sheets.show(BudgetOver.Rate(rated.person.id)) }) else Modifier).semantics(mergeDescendants = true) { }
                .heightIn(min = 62.dp).padding(horizontal = 20.dp, vertical = 9.dp),
            Arrangement.spacedBy(14.dp),
            Alignment.CenterVertically,
        ) {
            Avatar(rated.person, size = 36.dp)
            Column(Modifier.weight(1f)) {
                Text(rated.person.name, style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Quiet(rate?.words() ?: "No rate yet, so their time costs nothing here", size = 13f, color = if (rate == null) LoomisTheme.colors.warn.text else LoomisTheme.colors.quiet)
            }
            if (rate?.project != null) Quiet("Only here", size = 13f)
        }
    }
    if (data.rates.isEmpty()) item("no rates") { Quiet("Nobody is in this project yet.", Modifier.padding(horizontal = 20.dp, vertical = 8.dp), 15f) }
}

/** "$50.00 an hour, billed at $80.00, 38% margin". */
internal fun HourRate.words(): String = listOfNotNull("${cost.shown} an hour", bill?.let { "billed at ${it.shown}" } ?: "not billed", margin?.let { "$it% margin" }).joinToString(", ")

/** How many expenses show before all of them are asked for. */
private const val SHOWN = 6
