package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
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
import com.loomis.mobile.ui.model.Rated
import com.loomis.mobile.ui.model.Strain
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Notice
import com.loomis.mobile.ui.parts.Number
import com.loomis.mobile.ui.parts.NumberGrid
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.tone
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type

/** What a project may cost and costs, how it bills, and what it paid for. Whoever sets a budget but may not see money finds the hours alone. */
@Composable
internal fun BudgetPage(project: String) {
    Watch(Screen.Budget(project))
    Watch(Screen.Insights(project, WEEKS))
    val open by LocalActions.current.loomis.openBudgets.collectAsStateWithLifecycle()
    val data = open[project]
    val sheets = remember { Sheets<BudgetOver>() }
    var all by rememberSaveable { mutableStateOf(false) }
    val insights by LocalActions.current.loomis.openInsights.collectAsStateWithLifecycle()
    val weeks = insights[project]
    ProjectBody(project, ProjectPage.Budget, data != null) {
        if (data == null) return@ProjectBody
        gauges(data, sheets)
        if (weeks != null && weeks.weeks.isNotEmpty() && weeks.burns.isNotEmpty()) item("weeks") { Burns(weeks.burns, weeks, Modifier.arrives().padding(top = 22.dp)) }
        if (data.money == null) return@ProjectBody
        item("billing") { BillingPart(data) { sheets.show(BudgetOver.Billing) } }
        item("subscriptions") { AgainAndAgain(project) }
        expenses(data, sheets, all) { all = true }
        rates(data, sheets)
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
    val risks = listOfNotNull(data.money, data.hours).mapNotNull { gauge -> gauge.outlook?.takeIf { it.before != null || it.lasts == Lasts.UsedUp } }
    if (risks.isNotEmpty()) item("risk") { RunsOut(data, risks.first()) { sheets.show(BudgetOver.Budget()) } }
    item("gauges") {
        Column(Modifier.arrives(), Arrangement.spacedBy(8.dp)) {
            NumberGrid(numbers(data))
            val ahead = listOfNotNull(data.money, data.hours).mapNotNull { it.outlook }.filter { it !in risks }.map { it.words(data.today) }.distinct()
            ahead.forEach { Quiet(it, Modifier.padding(horizontal = 4.dp), 13f) }
            data.unrated?.let { Quiet("$it has no rate, so its cost is missing.", Modifier.padding(horizontal = 4.dp), 13f, LoomisTheme.colors.warn.text) }
            if (data.canBudget && !none && risks.isEmpty()) WideButton("Change the budget", { sheets.show(BudgetOver.Budget()) }, Modifier.padding(top = 4.dp), icon = Icons.Pencil)
        }
    }
}

/** A budget that does not last, and the way to change it. */
@Composable
private fun RunsOut(data: BudgetData, outlook: Outlook, onChange: () -> Unit) {
    val over = outlook.lasts == Lasts.UsedUp
    Notice(
        Icons.Warning,
        if (over) "The budget is used up" else "The budget ends too early",
        if (over) "Time and expenses from now on go over it." else outlook.words(data.today),
        if (over) LoomisTheme.colors.bad else LoomisTheme.colors.warn,
        Modifier.arrives().padding(bottom = 22.dp),
        if (data.canBudget) ({ SmallButton("Change the budget", onChange) }) else null,
    )
}

/** What went of a budget, and whether that is a worry: "Near the limit, 92% of $32,000". */
internal fun Gauge.words(): String {
    val of = budget?.let { "$percent% of ${it.shown}" } ?: return "No budget"
    return when (strain) {
        Strain.Fine -> of
        Strain.Near -> "Near the limit, $of"
        Strain.Over -> "Over budget, $of"
    }
}

/** How long a budget lasts, in a sentence. */
internal fun Outlook.words(today: Int): String = when (val lasts = lasts) {
    Lasts.UsedUp -> "The budget is used up."
    Lasts.Open -> "No time in the last four weeks, so the budget is not running down."
    is Lasts.Until -> "At $pace a week, as in the last four weeks, it lasts until ${shortDay(lasts.day, today)}" + (before?.let { ", before the target date of ${shortDay(it, today)}." } ?: ".")
}

/** The numbers a project's money and hours come to. Those of money only for who may see it. */
@Composable
private fun numbers(data: BudgetData): List<Number> {
    val colors = LoomisTheme.colors
    fun tone(gauge: Gauge) = when (gauge.strain) {
        Strain.Fine -> null
        Strain.Near -> colors.warn
        Strain.Over -> colors.bad
    }
    val own = colors.chosen(data.project.color)
    fun of(name: String, gauge: Gauge) = Number(name, gauge.used, gauge.words(), tone(gauge)?.text, gauge.budget?.let { gauge.percent / 100f }, tone(gauge)?.mark ?: own)
    val hours = of("Hours", data.hours)
    val money = data.money ?: return listOf(hours)
    val ending = data.ending
    val gain = data.gain
    return listOf(
        of("Used", money),
        if (ending == null) {
            Number("At the end", "–", "No time yet")
        } else {
            Number("At the end", ending.cost, ending.left?.let { "$it ${if (ending.over) "over budget" else "to spare"}" } ?: "If it goes on like this", if (ending.over) colors.bad.text else null)
        },
        hours,
        // Without revenue there is no profit yet, and work for yourselves makes no loss.
        if (gain?.margin == null) {
            Number("Profit", "–", "No revenue yet")
        } else {
            Number("Profit", gain.profit, "${gain.margin}% margin on ${gain.revenue}", if (gain.loss) colors.bad.text else null)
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
    val title = billing?.title ?: "A newer kind of billing"
    Column(Modifier.arrives().padding(top = 24.dp)) {
        Panel("Billing") {
            Row(
                Modifier.fillMaxWidth().then(if (changes) Modifier.tap(onChange, label = "Change") else Modifier).semantics(mergeDescendants = true) { }
                    .heightIn(min = 62.dp).padding(horizontal = 14.dp, vertical = 10.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Tile(Icons.Coins)
                Column(Modifier.weight(1f)) {
                    Text(data.fee?.let { "$title, ${it.shown}" } ?: title, style = type(15f, Medium))
                    Quiet(billing?.about ?: "Update Loomis to see and change it.", size = 13f)
                }
                if (changes) Icon(Icons.Next, null, Modifier.size(15.dp), tint = LoomisTheme.colors.faint)
            }
        }
        data.unbilled?.let { Quiet("$it of billable time has no billed rate, so it earns nothing.", Modifier.padding(start = 4.dp, end = 4.dp, top = 8.dp), 13f, LoomisTheme.colors.warn.text) }
    }
}

/** The way to what the project pays for without anybody writing it down each time. */
@Composable
private fun AgainAndAgain(project: String) {
    val go = LocalGo.current
    Panel(null, Modifier.arrives().padding(top = 12.dp)) {
        SheetRow("Subscriptions", "Domains, hosting and software, and when they renew", mark = { Tile(Icons.Refresh) }) { go.subscriptions(project) }
    }
}

/** The heading of a list, with what adds to it. */
@Composable
private fun Head(title: String, detail: String, add: String?, onAdd: () -> Unit) = Row(Modifier.fillMaxWidth().padding(start = 4.dp, top = 24.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
    Column(Modifier.weight(1f)) {
        Heading(title)
        Quiet(detail, size = 13f)
    }
    if (add != null) TextAction(add, onAdd)
}

private fun LazyListScope.expenses(data: BudgetData, sheets: Sheets<BudgetOver>, all: Boolean, onAll: () -> Unit) {
    item("expenses") {
        val detail = if (data.expenses.isEmpty()) "Software, travel and what else the project pays for" else "${count(data.expenses.size, "expense")}, ${data.spent}"
        Head("Expenses", detail, "Add".takeIf { data.canSpend }) { sheets.show(BudgetOver.Expense(null)) }
    }
    val shown = if (all) data.expenses else data.expenses.take(SHOWN)
    itemsIndexed(shown, key = { _, one -> one.id }) { at, expense ->
        val detail = listOf(shortDay(expense.day, data.today), expense.note, if (expense.billable) "billed on" else "").filter { it.isNotEmpty() }.joinToString(", ")
        PanelRow(at, shown.size, moves().arrives()) { ExpenseRow(expense, detail, if (data.canSpend) ({ sheets.show(BudgetOver.Expense(expense.id)) }) else null) }
    }
    if (shown.size < data.expenses.size) item("all expenses") { TextAction("Show all ${data.expenses.size}", onAll) }
}

@Composable
private fun ExpenseRow(expense: Expense, detail: String, onOpen: (() -> Unit)?) = Row(
    Modifier.fillMaxWidth().then(if (onOpen != null) Modifier.tap(onOpen, label = "Change") else Modifier).semantics(mergeDescendants = true) { }.parted(14.dp).heightIn(min = 60.dp).padding(horizontal = 14.dp, vertical = 9.dp),
    Arrangement.spacedBy(12.dp),
    Alignment.CenterVertically,
) {
    Column(Modifier.weight(1f)) {
        Text(expense.category, style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Quiet(detail, size = 13f)
    }
    Text(expense.amount.shown, style = type(15.5f, Medium, figures = true))
}

private fun LazyListScope.rates(data: BudgetData, sheets: Sheets<BudgetOver>) {
    item("rates") { Head("Rates", "What an hour of each person costs here", null) { } }
    itemsIndexed(data.rates, key = { _, one -> "rate ${one.person.id}" }) { at, rated ->
        PanelRow(at, data.rates.size, Modifier.arrives()) { RatedRow(rated, if (data.canRate) ({ sheets.show(BudgetOver.Rate(rated.person.id)) }) else null) }
    }
    if (data.rates.isEmpty()) item("no rates") { Quiet("Nobody is in this project yet.", Modifier.padding(horizontal = 4.dp), 14.5f) }
}

/** Whose hours cost something here, and how much. */
@Composable
private fun RatedRow(rated: Rated, onChange: (() -> Unit)?) {
    val rate = rated.rate
    Row(
        Modifier.fillMaxWidth().then(if (onChange != null) Modifier.tap(onChange, label = "Change") else Modifier).semantics(mergeDescendants = true) { }.parted(62.dp)
            .heightIn(min = 60.dp).padding(horizontal = 14.dp, vertical = 9.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Avatar(rated.person, size = 36.dp)
        Column(Modifier.weight(1f)) {
            Text(rated.person.name, style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Quiet(rate?.words() ?: "No rate yet, so their time costs nothing here", size = 13f, color = if (rate == null) LoomisTheme.colors.warn.text else LoomisTheme.colors.quiet)
        }
        if (rate?.project != null) Quiet("Only here", size = 13f)
    }
}

/** "$50.00 an hour, billed at $80.00, 38% margin". */
internal fun HourRate.words(): String = listOfNotNull("${cost.shown} an hour", bill?.let { "billed at ${it.shown}" } ?: "not billed", margin?.let { "$it% margin" }).joinToString(", ")

/** How many expenses show before all of them are asked for. */
private const val SHOWN = 6

/** How many weeks the chart goes back. */
private const val WEEKS = 8
